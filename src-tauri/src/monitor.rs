//! Latido del panel: un hilo que vigila qué está en marcha y cuánto consume.
//!
//! Sustituye al sondeo de la interfaz, que pedía la lista entera cada 6 s por si
//! algo había cambiado. Aquí solo se emite un evento cuando cambia de verdad.
use crate::domain::Project;
use crate::native::{self, ProcessNode, Usage};
use crate::probe::{apply_live_state, live_servers, LiveServer};
use crate::process::STATUS_EVENT;
use crate::scanner::scan_project;
use crate::{storage, tray, trusted_project_root, AppState};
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
    Ok(live_state(state)?.0)
}

type LiveServers = HashMap<String, LiveServer>;

fn live_state(state: &AppState) -> Result<(Vec<Project>, LiveServers), String> {
    let mut projects = state.with_storage(|db| db.list_projects())?;
    storage::mark_unavailable_projects(&mut projects);
    let servers = live_servers(&projects, &state.processes.roots());
    for project in &mut projects {
        apply_live_state(project, servers.get(&project.id));
    }
    Ok((projects, servers))
}

/// Un proyecto con su estado real. Se miran todos porque de quién es un servidor
/// depende de los demás: en un monorepo es de la carpeta más profunda.
pub fn live_project(state: &AppState, project_id: &str) -> Result<(Project, Option<LiveServer>), String> {
    let projects = state.with_storage(|db| db.list_projects())?;
    let mut servers = live_servers(&projects, &state.processes.roots());
    let mut project = state.with_storage(|db| db.get_project(project_id))?;
    let server = servers.remove(project_id);
    apply_live_state(&mut project, server.as_ref());
    Ok((project, server))
}

/// Pone al día lo que se guardó de cada proyecto con un escaneo de hoy. Comando,
/// puerto y URL se quedaban como estaban el día del registro hasta que alguien
/// pulsaba «Actualizar».
fn refresh_stored_scans(state: &AppState) {
    let Ok(projects) = state.with_storage(|db| db.list_projects()) else { return };
    for mut project in projects {
        let Ok(root) = trusted_project_root(&project) else { continue };
        let Ok(scan) = scan_project(&root) else { continue };
        let stored = (project.dev_command.clone(), project.port, project.local_url.clone(), project.kind);
        project.adopt_scan(&scan);
        if stored != (project.dev_command.clone(), project.port, project.local_url.clone(), project.kind) {
            let _ = state.with_storage(|db| db.refresh_project_metadata(&project));
        }
    }
}

fn window_in_view(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|window| {
        window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
    })
}

pub fn spawn(app: AppHandle) {
    // En su propio hilo: tras una actualización macOS vuelve a pedir permiso para
    // leer el Escritorio y la lectura se queda esperando a que alguien conteste.
    let scanner = app.clone();
    std::thread::spawn(move || {
        refresh_stored_scans(&scanner.state::<AppState>());
        let _ = scanner.emit(STATUS_EVENT, "sync");
    });
    std::thread::spawn(move || {
        let mut sampler = Sampler::default();
        // Estado y puerto: el servidor tarda en abrir el suyo, y la interfaz tiene
        // que enterarse de cuál es cuando lo haga.
        let mut last_status: Vec<(String, &'static str, Option<u16>)> = Vec::new();
        let mut had_metrics = false;
        loop {
            let in_view = window_in_view(&app);
            let state = app.state::<AppState>();
            if let Ok((projects, servers)) = live_state(&state) {
                let mut status: Vec<_> =
                    projects.iter().map(|project| (project.id.clone(), project.status.as_str(), project.port)).collect();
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
                    let roots: Vec<(String, u32)> = servers.iter().map(|(id, server)| (id.clone(), server.pid)).collect();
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
