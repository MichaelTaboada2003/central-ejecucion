//! Latido del panel: un hilo que vigila qué está en marcha y cuánto consume.
//!
//! Sustituye al sondeo de la interfaz, que pedía la lista entera cada 6 s por si
//! algo había cambiado. Aquí solo se emite un evento cuando cambia de verdad.
use crate::domain::{Project, ProjectStatus};
use crate::native::{self, ProcessNode, Usage};
use crate::probe::{is_project_running, update_projects_status_batch};
use crate::process::STATUS_EVENT;
use crate::{storage, tray, AppState};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const METRICS_EVENT: &str = "project://metrics";

/// Cadencia con la ventana a la vista.
const ACTIVE_TICK: Duration = Duration::from_secs(2);
/// Con la ventana oculta solo hay que mantener al día la barra de menús.
const IDLE_TICK: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMetrics {
    pub project_id: String,
    /// Porcentaje de un núcleo: 200 son dos núcleos completos.
    pub cpu: f64,
    pub memory_bytes: u64,
    pub processes: usize,
    pub started_at: Option<i64>,
}

/// Convierte tiempos de CPU acumulados en porcentajes entre dos muestras.
#[derive(Default)]
struct Sampler {
    previous: HashMap<u32, (u64, Instant)>,
}

impl Sampler {
    fn sample(&mut self, roots: &[(String, u32)], table: &[ProcessNode], now: Instant, usage: impl Fn(u32) -> Option<Usage>) -> Vec<ProjectMetrics> {
        let mut current = HashMap::new();
        let metrics = roots
            .iter()
            .map(|(project_id, root)| {
                let mut cpu = 0.0;
                let mut memory_bytes = 0;
                let mut processes = 0;
                for pid in native::process_tree(*root, table) {
                    let Some(used) = usage(pid) else { continue };
                    processes += 1;
                    memory_bytes += used.memory_bytes;
                    if let Some((before, at)) = self.previous.get(&pid) {
                        let elapsed = now.duration_since(*at).as_nanos() as f64;
                        if elapsed > 0.0 {
                            cpu += used.cpu_ns.saturating_sub(*before) as f64 / elapsed * 100.0;
                        }
                    }
                    current.insert(pid, (used.cpu_ns, now));
                }
                ProjectMetrics { project_id: project_id.clone(), cpu, memory_bytes, processes, started_at: native::started_at(*root) }
            })
            .collect();
        self.previous = current;
        metrics
    }
}

/// Lista de proyectos con su estado real, tal como la ve la interfaz.
pub fn live_projects(state: &AppState) -> Result<Vec<Project>, String> {
    let mut projects = state.with_storage(|db| db.list_projects())?;
    storage::mark_unavailable_projects(&mut projects);
    update_projects_status_batch(&mut projects, &state.processes);
    Ok(projects)
}

fn window_in_view(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|window| {
        window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
    })
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let mut sampler = Sampler::default();
        let mut last_status: Vec<(String, &'static str)> = Vec::new();
        let mut had_metrics = false;
        loop {
            let in_view = window_in_view(&app);
            let state = app.state::<AppState>();
            if let Ok(projects) = live_projects(&state) {
                let mut status: Vec<(String, &'static str)> =
                    projects.iter().map(|project| (project.id.clone(), project.status.as_str())).collect();
                status.sort_unstable();
                if status != last_status {
                    // La primera vuelta solo toma nota: la interfaz ya carga la lista.
                    if !last_status.is_empty() {
                        let _ = app.emit(STATUS_EVENT, "sync");
                    }
                    last_status = status;
                }
                tray::refresh(&app, &projects);

                if in_view {
                    let roots: Vec<(String, u32)> = projects
                        .iter()
                        .filter(|project| project.status == ProjectStatus::Running)
                        .filter_map(|project| {
                            let pid = state.processes.get(&project.id).map(|info| info.pid).or_else(|| is_project_running(project))?;
                            Some((project.id.clone(), pid))
                        })
                        .collect();
                    if !roots.is_empty() || had_metrics {
                        had_metrics = !roots.is_empty();
                        let table = if had_metrics { native::process_table() } else { Vec::new() };
                        let _ = app.emit(METRICS_EVENT, sampler.sample(&roots, &table, Instant::now(), native::usage));
                    }
                }
            }
            std::thread::sleep(if in_view { ACTIVE_TICK } else { IDLE_TICK });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_is_the_sum_of_the_tree_between_two_samples() {
        let node = |pid, parent| ProcessNode { pid, parent, group: 10 };
        let table = [node(10, 1), node(11, 10)];
        let roots = [("p".to_string(), 10)];
        let start = Instant::now();
        let mut sampler = Sampler::default();
        let first = sampler.sample(&roots, &table, start, |_| Some(Usage { cpu_ns: 1_000, memory_bytes: 50 }));
        assert_eq!((first[0].cpu, first[0].memory_bytes, first[0].processes), (0.0, 100, 2));
        // Cada proceso gasta medio segundo de CPU en un segundo: 50 % + 50 %.
        let second = sampler.sample(&roots, &table, start + Duration::from_secs(1), |_| {
            Some(Usage { cpu_ns: 1_000 + 500_000_000, memory_bytes: 50 })
        });
        assert!((second[0].cpu - 100.0).abs() < 0.01, "{}", second[0].cpu);
    }
}
