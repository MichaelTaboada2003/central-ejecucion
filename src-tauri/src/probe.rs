//! Sondeo de puertos: saber qué proyecto está de verdad en ejecución.
//!
//! El estado guardado en SQLite sobrevive a un cierre abrupto, así que la única
//! fuente fiable es quién escucha el puerto y desde qué directorio.
use crate::domain::{Project, ProjectStatus};
use crate::native;
use crate::process::ProcessManager;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Ventana durante la cual se reutiliza el resultado de `lsof` en lugar de
/// volver a lanzar el subproceso. El sondeo de la interfaz ocurre cada 6 s y
/// varias rutas (foco de ventana, eventos de estado, detalle) pueden coincidir
/// en el mismo instante: la caché evita multiplicar procesos externos.
const PROBE_TTL: Duration = Duration::from_millis(2_500);

/// `lsof` vive en /usr/sbin, que no siempre está en el PATH de una app lanzada
/// desde Finder.
pub(crate) fn lsof_path() -> &'static str {
    if cfg!(target_os = "macos") && Path::new("/usr/sbin/lsof").exists() { "/usr/sbin/lsof" } else { "lsof" }
}

pub type PortMap = HashMap<u16, Vec<(u32, String)>>;

pub fn detect_all_listening_ports() -> PortMap {
    let mut map: PortMap = HashMap::new();
    if let Some(listeners) = native::listeners() {
        for listener in listeners {
            map.entry(listener.port).or_default().push((listener.pid, listener.command));
        }
        return map;
    }
    let Ok(output) = Command::new(lsof_path()).args(["-iTCP", "-sTCP:LISTEN", "-n", "-P", "-F", "pcn"]).output() else {
        return map;
    };
    let Ok(stdout) = String::from_utf8(output.stdout) else {
        return map;
    };

    let mut current_pid: Option<u32> = None;
    let mut current_cmd = String::new();

    for line in stdout.lines() {
        if let Some(pid_str) = line.strip_prefix('p') {
            current_pid = pid_str.trim().parse::<u32>().ok();
        } else if let Some(cmd) = line.strip_prefix('c') {
            current_cmd = cmd.trim().to_string();
        } else if let Some(name) = line.strip_prefix('n') {
            if let Some(port_str) = name.rsplit(':').next() {
                if let Ok(port) = port_str.trim().parse::<u16>() {
                    if let Some(pid) = current_pid {
                        map.entry(port).or_default().push((pid, current_cmd.clone()));
                    }
                }
            }
        }
    }
    map
}

pub(crate) fn port_cache() -> &'static Mutex<Option<(Instant, Arc<PortMap>)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Arc<PortMap>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub(crate) fn cwd_cache() -> &'static Mutex<HashMap<u32, (Instant, Option<String>)>> {
    static CACHE: OnceLock<Mutex<HashMap<u32, (Instant, Option<String>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Escaneo de puertos con TTL corto. El bloqueo se mantiene durante la consulta
/// para que dos llamadas simultáneas compartan un único `lsof` en vez de
/// lanzar uno cada una.
pub(crate) fn listening_ports() -> Arc<PortMap> {
    let mut guard = port_cache().lock().unwrap_or_else(|error| error.into_inner());
    if let Some((captured_at, map)) = guard.as_ref() {
        if captured_at.elapsed() < PROBE_TTL {
            return Arc::clone(map);
        }
    }
    let map = Arc::new(detect_all_listening_ports());
    *guard = Some((Instant::now(), Arc::clone(&map)));
    map
}

/// Invalida las cachés de sondeo tras arrancar o detener un proceso, para que
/// el siguiente refresco de la interfaz refleje el cambio de inmediato.
pub(crate) fn invalidate_probe_cache() {
    if let Ok(mut guard) = port_cache().lock() {
        *guard = None;
    }
    if let Ok(mut guard) = cwd_cache().lock() {
        guard.clear();
    }
}

/// Resuelve el directorio de trabajo de varios PID con una sola invocación de
/// `lsof`, en lugar de un subproceso por PID.
pub(crate) fn process_cwds(pids: &[u32]) -> HashMap<u32, String> {
    let mut resolved = HashMap::new();
    if pids.is_empty() {
        return resolved;
    }
    if cfg!(target_os = "macos") {
        // Una llamada al núcleo por PID: más barata que consultar la caché.
        resolved.extend(pids.iter().filter_map(|&pid| Some((pid, native::cwd(pid)?))));
        return resolved;
    }

    let mut missing = Vec::new();
    {
        let mut cache = cwd_cache().lock().unwrap_or_else(|error| error.into_inner());
        cache.retain(|_, (captured_at, _)| captured_at.elapsed() < PROBE_TTL);
        for pid in pids {
            match cache.get(pid) {
                Some((_, Some(path))) => {
                    resolved.insert(*pid, path.clone());
                }
                Some((_, None)) => {}
                None => missing.push(*pid),
            }
        }
    }

    if missing.is_empty() {
        return resolved;
    }

    let joined = missing.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let queried = Command::new(lsof_path())
        .args(["-p", &joined, "-a", "-d", "cwd", "-Fpn"])
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|stdout| {
            let mut found: HashMap<u32, String> = HashMap::new();
            let mut current_pid: Option<u32> = None;
            for line in stdout.lines() {
                if let Some(pid_str) = line.strip_prefix('p') {
                    current_pid = pid_str.trim().parse::<u32>().ok();
                } else if let Some(path) = line.strip_prefix('n') {
                    if let Some(pid) = current_pid {
                        found.entry(pid).or_insert_with(|| path.to_string());
                    }
                }
            }
            found
        })
        .unwrap_or_default();

    let mut cache = cwd_cache().lock().unwrap_or_else(|error| error.into_inner());
    let now = Instant::now();
    for pid in missing {
        let value = queried.get(&pid).cloned();
        if let Some(path) = value.clone() {
            resolved.insert(pid, path);
        }
        cache.insert(pid, (now, value));
    }
    resolved
}

/// ¿El proceso con directorio de trabajo `cwd` pertenece al proyecto?
///
/// Lo normal es que el proceso viva dentro de la carpeta del proyecto. El caso
/// inverso —el proyecto dentro del `cwd`— cubre monorepos lanzados desde su
/// raíz, pero solo si ese `cwd` es una carpeta de trabajo de verdad: un demonio
/// del sistema corre con `cwd` `/` y «contenía» a todos los proyectos, así que
/// el receptor de AirPlay de macOS (puerto 5000) hacía aparecer como «en
/// ejecución» cualquier proyecto Flask detenido.
pub(crate) fn paths_overlap(cwd: &Path, project: &Path) -> bool {
    if cwd.starts_with(project) {
        return true;
    }
    // `/`, `/Users` y `/Users/alguien` no son la raíz de ningún monorepo.
    project.starts_with(cwd) && cwd.components().count() >= 4
}

/// Hora de arranque de un proceso cualquiera, deducida de lo que lleva vivo.
pub(crate) fn process_started_at(pid: u32) -> Option<String> {
    if let Some(seconds) = native::started_at(pid) {
        return chrono::DateTime::from_timestamp(seconds, 0).map(|moment| moment.to_rfc3339());
    }
    let output = Command::new("/bin/ps").args(["-o", "etime=", "-p", &pid.to_string()]).output().ok()?;
    let seconds = parse_etime(String::from_utf8(output.stdout).ok()?.trim())?;
    Some((chrono::Utc::now() - chrono::Duration::seconds(seconds)).to_rfc3339())
}

/// `ps -o etime` escribe `[[dd-]hh:]mm:ss`.
fn parse_etime(text: &str) -> Option<i64> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<i64>().ok()?, clock),
        None => (0, text),
    };
    let mut seconds = 0i64;
    for part in clock.split(':') {
        seconds = seconds * 60 + part.trim().parse::<i64>().ok()?;
    }
    Some(days * 86_400 + seconds)
}

/// Un puerto TCP en escucha y a quién pertenece.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningPort {
    pub port: u16,
    pub pid: u32,
    pub command: String,
    pub cwd: Option<String>,
    /// Proyecto registrado desde cuya carpeta corre el proceso.
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    /// El proceso lo lanzó el panel (se puede detener desde aquí).
    pub managed: bool,
    /// Proyectos que declaran este puerto pero no son quienes lo ocupan.
    pub blocked_projects: Vec<String>,
}

/// Mapa completo de puertos en escucha cruzado con el registro de proyectos.
pub fn port_radar(projects: &[Project], process_manager: &ProcessManager) -> Vec<ListeningPort> {
    let ports_map = listening_ports();
    let mut pids: Vec<u32> = ports_map.values().flatten().map(|(pid, _)| *pid).collect();
    pids.sort_unstable();
    pids.dedup();
    let cwds = process_cwds(&pids);

    let mut rows = Vec::new();
    for (&port, listeners) in ports_map.iter() {
        let mut seen: Vec<u32> = Vec::new();
        for (pid, command) in listeners {
            // IPv4 e IPv6 aparecen como dos escuchas del mismo proceso.
            if seen.contains(pid) {
                continue;
            }
            seen.push(*pid);
            let cwd = cwds.get(pid).cloned();
            // Gana la carpeta más profunda: en un monorepo registrado junto a
            // una de sus apps, el servidor es de la app, no de la raíz.
            let owner = cwd.as_deref().and_then(|cwd| {
                projects
                    .iter()
                    .filter(|project| paths_overlap(Path::new(cwd), Path::new(&project.canonical_path)))
                    .max_by_key(|project| project.canonical_path.len())
            });
            let managed = owner.is_some_and(|project| process_manager.get(&project.id).is_some());
            let blocked_projects = projects
                .iter()
                .filter(|project| project.port == Some(port) && !project.is_archived)
                .filter(|project| owner.is_none_or(|owner| owner.id != project.id))
                .map(|project| project.name.clone())
                .collect();
            rows.push(ListeningPort {
                port,
                pid: *pid,
                command: command.clone(),
                cwd,
                project_id: owner.map(|project| project.id.clone()),
                project_name: owner.map(|project| project.name.clone()),
                managed,
                blocked_projects,
            });
        }
    }
    rows.sort_by(|a, b| a.port.cmp(&b.port).then(a.pid.cmp(&b.pid)));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_inside_the_project_belongs_to_it() {
        assert!(paths_overlap(Path::new("/Users/ana/code/app"), Path::new("/Users/ana/code/app")));
        assert!(paths_overlap(Path::new("/Users/ana/code/app/server"), Path::new("/Users/ana/code/app")));
    }

    #[test]
    fn parses_ps_elapsed_time() {
        assert_eq!(parse_etime("00:42"), Some(42));
        assert_eq!(parse_etime("01:02:03"), Some(3_723));
        assert_eq!(parse_etime("2-00:00:01"), Some(172_801));
        assert_eq!(parse_etime(""), None);
    }

    #[test]
    fn a_monorepo_root_can_own_a_nested_project() {
        assert!(paths_overlap(Path::new("/Users/ana/code/mono"), Path::new("/Users/ana/code/mono/apps/web")));
    }

    #[test]
    fn system_daemons_do_not_own_every_project() {
        let project = Path::new("/Users/ana/code/flask-api");
        assert!(!paths_overlap(Path::new("/"), project));
        assert!(!paths_overlap(Path::new("/Users"), project));
        assert!(!paths_overlap(Path::new("/Users/ana"), project));
        assert!(!paths_overlap(Path::new("/Users/ana/code/otro"), project));
    }
}

pub fn update_projects_status_batch(
    projects: &mut [Project],
    process_manager: &ProcessManager,
) {
    let mut pending = Vec::new();
    for (index, project) in projects.iter_mut().enumerate() {
        if process_manager.get(&project.id).is_some() {
            project.status = ProjectStatus::Running;
            continue;
        }
        // El estado «en ejecución» guardado en SQLite sobrevive a un cierre
        // abrupto de la app o del servidor. Si aquí no hay proceso administrado,
        // se parte de «detenido» y solo se vuelve a marcar en ejecución cuando el
        // sondeo de puertos confirma un servidor propio del proyecto.
        if matches!(project.status, ProjectStatus::Running | ProjectStatus::Starting) {
            project.status = ProjectStatus::Stopped;
        }
        if project.port.is_some() {
            pending.push(index);
        }
    }
    if pending.is_empty() {
        return;
    }

    let ports_map = listening_ports();
    let mut candidate_pids: Vec<u32> = Vec::new();
    for &index in &pending {
        let Some(port) = projects[index].port else { continue };
        let Some(listeners) = ports_map.get(&port) else { continue };
        for &(pid, _) in listeners {
            if !candidate_pids.contains(&pid) {
                candidate_pids.push(pid);
            }
        }
    }
    if candidate_pids.is_empty() {
        return;
    }

    let cwds = process_cwds(&candidate_pids);
    for index in pending {
        let Some(port) = projects[index].port else { continue };
        let Some(listeners) = ports_map.get(&port) else { continue };
        let canonical = Path::new(&projects[index].canonical_path);
        let is_match = listeners.iter().any(|(pid, _)| {
            cwds.get(pid).is_some_and(|cwd| paths_overlap(Path::new(cwd), canonical))
        });
        if is_match {
            projects[index].status = ProjectStatus::Running;
        }
    }
}

pub(crate) fn is_project_running(project: &Project) -> Option<u32> {
    let port = project.port?;
    let ports_map = listening_ports();
    let listeners = ports_map.get(&port)?;
    let pids = listeners.iter().map(|(pid, _)| *pid).collect::<Vec<_>>();
    let cwds = process_cwds(&pids);
    let canonical = Path::new(&project.canonical_path);
    pids.into_iter()
        .find(|pid| cwds.get(pid).is_some_and(|cwd| paths_overlap(Path::new(cwd), canonical)))
}
