//! Sondeo de puertos: saber qué proyecto está de verdad en ejecución.
//!
//! El estado guardado en SQLite sobrevive a un cierre abrupto, así que la única
//! fuente fiable es quién escucha el puerto y desde qué directorio.
use crate::domain::{Project, ProjectKind, ProjectStatus};
use crate::native::{self, ProcessNode};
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
pub fn port_radar(projects: &[Project], managed: &[ManagedRoot]) -> Vec<ListeningPort> {
    let ports_map = listening_ports();
    let table = if managed.is_empty() { Vec::new() } else { native::process_table() };
    // Solo los procesos del panel: el mismo proyecto puede tener además un
    // servidor arrancado desde una terminal, y «Detener» no le afecta.
    let managed_pids: Vec<u32> = managed.iter().flat_map(|root| native::process_tree(root.pid, &table)).collect();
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
            let owner = cwd.as_deref().and_then(|cwd| owner_of(projects, Path::new(cwd)));
            let managed = owner.is_some() && managed_pids.contains(pid);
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

    fn project(id: &str, path: &str, port: Option<u16>) -> Project {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "path": path, "canonicalPath": path, "projectType": "x", "frameworks": [],
            "packageManager": null, "devCommand": null, "buildCommand": null, "testCommand": null,
            "localUrl": port.map(|port| format!("http://localhost:{port}")), "port": port, "status": "stopped",
            "lastUsedAt": null, "diskSizeBytes": 0, "tags": [], "createdAt": "", "lastError": null, "kind": "service"
        }))
        .expect("project")
    }

    fn resolve(projects: &[Project], managed: &[ManagedRoot], open: &[(u16, u32, &str, &str)], table: &[ProcessNode]) -> HashMap<String, LiveServer> {
        let mut ports = PortMap::new();
        let mut cwds = HashMap::new();
        for (port, pid, command, cwd) in open {
            ports.entry(*port).or_default().push((*pid, (*command).to_string()));
            cwds.insert(*pid, (*cwd).to_string());
        }
        resolve_live_servers(projects, managed, &ports, table, &cwds)
    }

    const RADAR: &str = "/Users/ana/code/radar";

    /// El servidor no está donde se supuso: vale el puerto en el que escucha.
    #[test]
    fn the_port_is_the_one_the_process_tree_listens_on() {
        let node = |pid, parent| ProcessNode { pid, parent, group: 10 };
        let managed = [ManagedRoot { project_id: "radar".into(), pid: 10, expected_port: Some(3000) }];
        let table = [node(10, 1), node(11, 10)];
        let projects = [project("radar", RADAR, Some(3000))];
        let live = resolve(&projects, &managed, &[(3001, 11, "node", RADAR), (9229, 11, "node", RADAR), (60_000, 11, "node", RADAR)], &table);
        assert_eq!(live["radar"], LiveServer { pid: 10, port: Some(3001), listener: Some(11), managed: true, external: vec![] });
        // Con el esperado abierto, gana aunque haya otros más bajos.
        let live = resolve(&projects, &managed, &[(3000, 11, "node", RADAR), (2999, 11, "node", RADAR)], &table);
        assert_eq!(live["radar"].port, Some(3000));
    }

    /// `uvicorn --reload` sobrevive a un módulo que no se puede importar.
    #[test]
    fn a_live_process_without_a_socket_has_no_address() {
        let managed = [ManagedRoot { project_id: "radar".into(), pid: 10, expected_port: Some(8001) }];
        let mut radar = project("radar", RADAR, Some(8001));
        let live = resolve(std::slice::from_ref(&radar), &managed, &[], &[]);
        apply_live_state(&mut radar, live.get("radar"));
        assert_eq!((radar.status, radar.port, radar.local_url), (ProjectStatus::Running, None, None));
    }

    #[test]
    fn finds_a_server_started_by_hand_on_another_port() {
        let projects = [project("radar", RADAR, Some(8000))];
        let live = resolve(&projects, &[], &[(8600, 7, "python3.12", RADAR), (54_000, 8, "node", RADAR), (7437, 9, "engram", RADAR)], &[]);
        assert_eq!(live["radar"], LiveServer {
            pid: 7,
            port: Some(8600),
            listener: Some(7),
            managed: false,
            external: vec![ExternalServer { port: 8600, pid: 7, command: "python3.12".into() }],
        });
        assert!(resolve(&projects, &[], &[(7437, 9, "engram", RADAR)], &[]).is_empty());
    }

    /// Dos servidores con el mismo número, uno en IPv4 y otro en IPv6: con
    /// `localhost` el navegador puede abrir el que no es.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_number_shared_by_two_servers_names_its_address() {
        let v6 = std::net::TcpListener::bind("[::1]:0").expect("bind");
        let port = v6.local_addr().expect("addr").port();
        let mut other = Command::new("python3")
            .args(["-c", &format!("import socket,time; s=socket.create_server(('127.0.0.1',{port})); print('ok',flush=True); time.sleep(20)")])
            .current_dir("/")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("python3");
        let mut ready = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(other.stdout.take().expect("stdout")), &mut ready).expect("ready");
        invalidate_probe_cache();
        let urls = (local_url(std::process::id(), port), local_url(other.id(), port));
        let _ = other.kill();
        let _ = other.wait();
        assert_eq!(urls, (format!("http://[::1]:{port}"), format!("http://127.0.0.1:{port}")));
    }

    /// Se cierra `pnpm run dev` entero, pero no la terminal ni el agente de donde
    /// salió, aunque estén en la misma carpeta y corran sobre Node.
    #[test]
    fn closing_climbs_to_the_launcher_but_not_to_who_opened_it() {
        let node = |pid, parent, group| ProcessNode { pid, parent, group };
        // agente(5) → zsh(9) → pnpm(10) → node(11);  agente(5) → python(20)
        let table = [node(5, 1, 5), node(9, 5, 9), node(10, 9, 9), node(11, 10, 9), node(20, 5, 20)];
        let name = |pid| match pid { 9 => "zsh", 10 => "pnpm", 20 => "Python", _ => "node" }.to_string();
        let root = |pid| job_root(pid, Path::new(RADAR), &table, |_| Some(RADAR.into()), name);
        assert_eq!((root(11), root(20)), (10, 20));
        // Un lanzador de otra carpeta mantiene más cosas que este proyecto.
        let elsewhere = job_root(11, Path::new(RADAR), &table, |pid| Some(if pid == 10 { "/Users/ana/code" } else { RADAR }.into()), name);
        assert_eq!(elsewhere, 11);
    }

    #[test]
    fn a_nested_project_owns_its_server() {
        let projects = [project("mono", "/Users/ana/code/mono", Some(3000)), project("web", "/Users/ana/code/mono/apps/web", Some(3000))];
        let live = resolve(&projects, &[], &[(3000, 7, "node", "/Users/ana/code/mono/apps/web")], &[]);
        assert_eq!(live.keys().collect::<Vec<_>>(), ["web"]);
    }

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

/// Un proceso que lanzó el panel, tal como lo ve el sondeo.
#[derive(Debug, Clone)]
pub struct ManagedRoot {
    pub project_id: String,
    pub pid: u32,
    /// Puerto que se le pidió al arrancar.
    pub expected_port: Option<u16>,
}

/// Lo que un proyecto tiene de verdad en marcha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveServer {
    pub pid: u32,
    /// Puerto en el que escucha ahora. `None` si el proceso vive pero no atiende
    /// ninguno: aún está arrancando, o el recargador sobrevivió a un fallo.
    pub port: Option<u16>,
    /// Proceso que tiene abierto ese puerto; con `pnpm run dev` es un nieto de `pid`.
    pub listener: Option<u32>,
    /// Lo lanzó el panel; lo demás solo se cierra si el usuario lo confirma.
    pub managed: bool,
    /// Todos los servidores ajenos del proyecto: puede haber uno por carpeta.
    pub external: Vec<ExternalServer>,
}

/// Un servidor del proyecto que el panel no lanzó.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalServer {
    pub port: u16,
    pub pid: u32,
    pub command: String,
}

/// Puertos efímeros: canales internos de herramientas, no servidores que abrir.
const FIRST_EPHEMERAL_PORT: u16 = 49_152;
/// Depurador de Node.
const INSPECTOR_PORT: u16 = 9_229;
/// Programas con los que se ejecuta un servidor de desarrollo. Un proceso ajeno
/// cualquiera con el proyecto como carpeta de trabajo no lo pone «en marcha».
const DEV_RUNTIMES: &[&str] = &["node", "python", "bun", "deno", "ruby", "php", "java", "next-server", "uvicorn", "gunicorn", "hugo"];

fn preferred_port(ports: &[u16], expected: Option<u16>) -> Option<u16> {
    expected.filter(|port| ports.contains(port)).or_else(|| {
        ports.iter().copied().filter(|port| *port != INSPECTOR_PORT).min_by_key(|port| (*port >= FIRST_EPHEMERAL_PORT, *port))
    })
}

/// Qué está en marcha y dónde escucha. El puerto declarado es solo una pista: el
/// servidor puede haber elegido otro, o el proyecto haberse arrancado a mano.
pub fn live_servers(projects: &[Project], managed: &[ManagedRoot]) -> HashMap<String, LiveServer> {
    let ports = listening_ports();
    let table = if managed.is_empty() { Vec::new() } else { native::process_table() };
    let mut pids: Vec<u32> = ports.values().flatten().map(|(pid, _)| *pid).collect();
    pids.sort_unstable();
    pids.dedup();
    resolve_live_servers(projects, managed, &ports, &table, &process_cwds(&pids))
}

fn resolve_live_servers(
    projects: &[Project],
    managed: &[ManagedRoot],
    ports: &PortMap,
    table: &[ProcessNode],
    cwds: &HashMap<u32, String>,
) -> HashMap<String, LiveServer> {
    let mut live = HashMap::new();
    let mut managed_pids = Vec::new();
    for root in managed {
        let tree = native::process_tree(root.pid, table);
        let open: Vec<u16> = ports.iter().filter(|(_, owners)| owners.iter().any(|(pid, _)| tree.contains(pid))).map(|(port, _)| *port).collect();
        let port = preferred_port(&open, root.expected_port);
        let listener = port.and_then(|port| ports[&port].iter().map(|(pid, _)| *pid).find(|pid| tree.contains(pid)));
        live.insert(root.project_id.clone(), LiveServer { pid: root.pid, port, listener, managed: true, external: Vec::new() });
        managed_pids.extend(tree);
    }

    let mut external: HashMap<&str, Vec<ExternalServer>> = HashMap::new();
    for (&port, owners) in ports {
        for (pid, command) in owners {
            if managed_pids.contains(pid) {
                continue;
            }
            let Some(cwd) = cwds.get(pid) else { continue };
            let Some(project) = owner_of(projects, Path::new(cwd)) else { continue };
            let is_dev_server = port < FIRST_EPHEMERAL_PORT
                && port != INSPECTOR_PORT
                && matches!(project.kind, ProjectKind::Service | ProjectKind::Notebook)
                && Path::new(cwd).starts_with(&project.canonical_path)
                && DEV_RUNTIMES.iter().any(|runtime| command.to_lowercase().starts_with(runtime));
            if project.port == Some(port) || is_dev_server {
                external.entry(&project.id).or_default().push(ExternalServer { port, pid: *pid, command: command.clone() });
            }
        }
    }
    for project in projects {
        if live.contains_key(&project.id) {
            continue;
        }
        let Some(mut found) = external.remove(project.id.as_str()) else { continue };
        found.sort_unstable_by_key(|server| (server.port, server.pid));
        let open: Vec<u16> = found.iter().map(|server| server.port).collect();
        let Some(port) = preferred_port(&open, project.port) else { continue };
        let Some(pid) = found.iter().find(|server| server.port == port).map(|server| server.pid) else { continue };
        live.insert(project.id.clone(), LiveServer { pid, port: Some(port), listener: Some(pid), managed: false, external: found });
    }
    live
}

/// Programas que lanzan al servidor y se quedan esperándolo.
const LAUNCHERS: &[&str] = &["npm", "pnpm", "yarn", "npx", "uv", "poetry", "pipenv", "turbo", "make"];

/// Desde dónde hay que cerrar un servidor ajeno: el `pnpm run dev` o el
/// recargador que lo mantiene, no solo quien tiene el puerto. Se sube mientras
/// sea el mismo trabajo (mismo grupo), corra en el proyecto y sea una herramienta
/// de desarrollo; así nunca se alcanza la terminal ni el agente que lo inició.
fn job_root(pid: u32, project: &Path, table: &[ProcessNode], cwd: impl Fn(u32) -> Option<String>, name: impl Fn(u32) -> String) -> u32 {
    let node = |pid: u32| table.iter().find(|node| node.pid == pid);
    let mut root = pid;
    while let Some(parent) = node(root).and_then(|current| node(current.parent).filter(|parent| parent.pid > 1 && parent.group == current.group)) {
        let command = name(parent.pid).to_lowercase();
        let is_tool = DEV_RUNTIMES.iter().chain(LAUNCHERS).any(|tool| command.starts_with(tool));
        if !is_tool || !cwd(parent.pid).is_some_and(|cwd| Path::new(&cwd).starts_with(project)) {
            break;
        }
        root = parent.pid;
    }
    root
}

/// Procesos que hay que terminar para cerrar los servidores ajenos de un proyecto.
pub fn external_processes(project: &Project, server: &LiveServer) -> Vec<u32> {
    let table = native::process_table();
    let mut pids = Vec::new();
    for external in &server.external {
        let root = job_root(external.pid, Path::new(&project.canonical_path), &table, native::cwd, native::command_name);
        pids.extend(native::process_tree(root, &table));
    }
    pids.sort_unstable();
    pids.dedup();
    pids.retain(|pid| *pid > 1 && *pid != std::process::id());
    pids
}

/// Gana la carpeta más profunda: en un monorepo registrado junto a una de sus
/// apps, el servidor es de la app, no de la raíz.
fn owner_of<'a>(projects: &'a [Project], cwd: &Path) -> Option<&'a Project> {
    projects.iter().filter(|project| paths_overlap(cwd, Path::new(&project.canonical_path))).max_by_key(|project| project.canonical_path.len())
}

/// Dirección en la que responde de verdad el servidor. `localhost` vale salvo que
/// otro programa tenga el mismo número de puerto en la otra versión de IP: ahí el
/// navegador podría acabar abriendo el proyecto equivocado.
fn local_url(listener: u32, port: u16) -> String {
    let shared = listening_ports().get(&port).is_some_and(|owners| {
        let folder = |pid: u32| process_cwds(&[pid]).remove(&pid);
        owners.len() > 1 && owners.iter().any(|(pid, _)| *pid != listener && folder(*pid) != folder(listener))
    });
    let host = match shared {
        false => "localhost",
        true if native::listens_only_on_ipv6(listener, port) => "[::1]",
        true => "127.0.0.1",
    };
    format!("http://{host}:{port}")
}

/// Refleja en el proyecto lo que de verdad está en marcha: estado, puerto y URL.
/// Solo para enseñarlo; en la base se conserva lo declarado.
pub fn apply_live_state(project: &mut Project, server: Option<&LiveServer>) {
    match server {
        Some(server) => {
            project.status = ProjectStatus::Running;
            project.external = !server.managed;
            project.port = server.port;
            project.local_url = server.listener.zip(server.port).map(|(listener, port)| local_url(listener, port));
        }
        // El estado guardado en SQLite sobrevive a un cierre abrupto.
        None if matches!(project.status, ProjectStatus::Running | ProjectStatus::Starting) => project.status = ProjectStatus::Stopped,
        None => {}
    }
}
