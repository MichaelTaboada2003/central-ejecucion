use crate::domain::{CommandRecord, CommandSpec, LogEntry, ProcessInfo, Project, ProjectStatus};
use crate::probe::ManagedRoot;
use crate::storage::Storage;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

/// Evento de logs. La carga útil es un lote (`Vec<LogEntry>`): un servidor de
/// desarrollo puede escupir cientos de líneas por segundo y emitir un evento
/// IPC por línea saturaba el hilo del webview y forzaba un render por línea.
pub const LOG_EVENT: &str = "project://log";
pub const STATUS_EVENT: &str = "project://status";
/// Un proceso administrado terminó con error sin que nadie lo detuviera.
pub const CRASH_EVENT: &str = "project://crashed";

/// Cadencia máxima de emisión de lotes de log.
const LOG_FLUSH_INTERVAL: Duration = Duration::from_millis(120);
/// Tamaño a partir del cual se emite el lote sin esperar al temporizador.
const LOG_BATCH_SIZE: usize = 200;
/// Gracia concedida al grupo de procesos tras `SIGTERM` antes de forzar el cierre.
const STOP_GRACE_PERIOD: Duration = Duration::from_millis(2_500);

#[derive(Clone, Default)]
pub struct ProcessManager {
    processes: Arc<Mutex<HashMap<String, ManagedProcess>>>,
    /// Proyectos a medio lanzar. Sin esto, dos arranques casi simultáneos (la
    /// ventana y la barra de menús) pasaban los dos la comprobación y el primer
    /// proceso quedaba huérfano al ocupar el segundo su sitio en el registro.
    starting: Arc<Mutex<HashSet<String>>>,
}

/// Libera la reserva de arranque pase lo que pase.
struct StartGuard<'a> {
    starting: &'a Mutex<HashSet<String>>,
    project_id: String,
}

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        self.starting.lock().unwrap_or_else(|error| error.into_inner()).remove(&self.project_id);
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CrashReport<'a> {
    project_id: &'a str,
    project_name: &'a str,
    action: &'a str,
    exit_code: Option<i32>,
}

/// Qué hay que poner en marcha.
#[derive(Debug, Clone)]
pub struct Launch {
    pub action: String,
    pub script: Option<String>,
    /// Puerto en el que se espera el servidor, si se conoce.
    pub port: Option<u16>,
    pub spec: CommandSpec,
}

/// Lo justo de un proceso administrado para volver a lanzarlo igual.
#[derive(Debug, Clone)]
pub struct Relaunch {
    pub action: String,
    pub script: Option<String>,
}

struct ManagedProcess {
    child: Child,
    action: String,
    script: Option<String>,
    expected_port: Option<u16>,
    project_name: String,
    info: ProcessInfo,
    command_record_id: String,
}

impl ProcessManager {
    pub fn start(
        &self,
        app: AppHandle,
        storage: Arc<Mutex<Storage>>,
        project: Project,
        launch: Launch,
    ) -> Result<ProcessInfo, String> {
        let Launch { action, script, port: expected_port, spec } = launch;
        let reserved = self.starting.lock().unwrap_or_else(|error| error.into_inner()).insert(project.id.clone());
        if !reserved {
            return Err("Este proyecto ya se está iniciando.".into());
        }
        let _guard = StartGuard { starting: &self.starting, project_id: project.id.clone() };
        if self.get(&project.id).is_some() {
            return Err("Este proyecto ya tiene un proceso administrado en ejecución.".into());
        }
        let project_dir = Path::new(&project.canonical_path);
        if !command_available(&spec.program, project_dir) {
            return Err(format!("No se encontró «{}» en PATH ni en el proyecto. Instálalo o ajusta tu entorno antes de ejecutar el comando.", spec.program));
        }
        let started_at = Utc::now().to_rfc3339();
        let command_record_id = Uuid::new_v4().to_string();
        let record = CommandRecord {
            id: command_record_id.clone(), project_id: project.id.clone(), action: action.clone(), command: spec.display.clone(), started_at: started_at.clone(), ended_at: None, exit_code: None, status: "running".into(), error_message: None,
        };
        storage.lock().map_err(|_| "El almacenamiento local está ocupado.".to_string())?.command_started(&record)?;
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            // Python guarda su salida en un búfer cuando no escribe en una
            // terminal: el servidor arrancaba y la consola seguía vacía.
            .env("PYTHONUNBUFFERED", "1")
            // La consola interpreta los colores; el progreso de la instalación,
            // en cambio, se lee del texto plano.
            .envs((action != "install").then_some(("FORCE_COLOR", "1")))
            // Lo que defina el usuario va después y tiene prioridad.
            .envs(&spec.env)
            .env("PATH", enhanced_path())
            .current_dir(&project.canonical_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // El hijo lidera su propio grupo de procesos. Un `npm run dev` lanza a su
        // vez el servidor real: matar solo al hijo directo dejaba al nieto vivo
        // reteniendo el puerto. Con un grupo propio se puede terminar el árbol
        // completo sin tocar procesos ajenos al panel.
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|error| {
                let message = format!("No se pudo iniciar «{}»: {error}", spec.display);
                let _ = storage.lock().ok().and_then(|database| database.command_finished(&command_record_id, "error", None, Some(&message)).ok());
                message
            })?;
        let info = ProcessInfo { project_id: project.id.clone(), pid: child.id(), started_at, command: spec.display };
        if let Some(stdout) = child.stdout.take() { emit_reader(app.clone(), project.id.clone(), "stdout", stdout); }
        if let Some(stderr) = child.stderr.take() { emit_reader(app.clone(), project.id.clone(), "stderr", stderr); }
        self.processes.lock().map_err(|_| "El administrador de procesos está ocupado.".to_string())?.insert(project.id.clone(), ManagedProcess { child, action, script, expected_port, project_name: project.name.clone(), info: info.clone(), command_record_id });
        storage.lock().map_err(|_| "El almacenamiento local está ocupado.".to_string())?.update_status(&project.id, ProjectStatus::Running, None)?;
        let _ = app.emit(STATUS_EVENT, &info);
        self.monitor(app, storage, project.id);
        Ok(info)
    }

    pub fn stop(&self, app: &AppHandle, storage: &Arc<Mutex<Storage>>, project_id: &str) -> Result<(), String> {
        let (managed, status) = self.stop_managed(project_id)?;
        let code = status.code();
        storage.lock().map_err(|_| "El almacenamiento local está ocupado.".to_string())?.update_status(project_id, ProjectStatus::Stopped, None)?;
        storage.lock().map_err(|_| "El almacenamiento local está ocupado.".to_string())?.command_finished(&managed.command_record_id, "stopped", code, None)?;
        let _ = app.emit(STATUS_EVENT, project_id);
        Ok(())
    }

    fn stop_managed(&self, project_id: &str) -> Result<(ManagedProcess, std::process::ExitStatus), String> {
        let mut managed = self.processes.lock().map_err(|_| "El administrador de procesos está ocupado.".to_string())?
            .remove(project_id)
            .ok_or_else(|| "No hay un proceso administrado activo para este proyecto. No se terminarán procesos externos.".to_string())?;
        let group = managed.child.id();
        // `SIGTERM` va al grupo completo, no solo al hijo directo: un `npm run dev`
        // delega el servidor real a un nieto que es quien retiene el puerto. Los
        // servidores de desarrollo habituales cierran su socket ante `SIGTERM`.
        signal_group(group, Signal::Terminate);
        if !wait_for_exit(&mut managed.child, STOP_GRACE_PERIOD) {
            // El líder sigue vivo, así que el grupo sigue siendo nuestro y se puede
            // forzar sin riesgo de que el identificador se haya reciclado.
            signal_group(group, Signal::Kill);
            let _ = managed.child.kill();
        }
        let status = managed.child.wait().map_err(|error| format!("No se pudo esperar el proceso terminado: {error}"))?;
        // Que termine el líder no implica que haya cerrado el servidor: con
        // `pnpm run dev` el puerto lo tiene un nieto que puede tardar más, y
        // reiniciar en ese hueco abría una segunda copia en otro puerto.
        finish_group(group, STOP_GRACE_PERIOD);
        Ok((managed, status))
    }

    /// Proyectos con un proceso administrado y la acción que lo lanzó.
    pub fn running(&self) -> Vec<(ProcessInfo, String)> {
        let processes = self.processes.lock().unwrap_or_else(|error| error.into_inner());
        processes.values().map(|process| (process.info.clone(), process.action.clone())).collect()
    }

    /// Raíces de los árboles de procesos del panel, para cruzarlas con los puertos.
    pub fn roots(&self) -> Vec<ManagedRoot> {
        let processes = self.processes.lock().unwrap_or_else(|error| error.into_inner());
        processes
            .iter()
            .map(|(id, process)| ManagedRoot { project_id: id.clone(), pid: process.info.pid, expected_port: process.expected_port })
            .collect()
    }

    pub fn relaunch(&self, project_id: &str) -> Option<Relaunch> {
        let processes = self.processes.lock().ok()?;
        processes.get(project_id).map(|process| Relaunch { action: process.action.clone(), script: process.script.clone() })
    }

    /// Detiene todo lo que lanzó el panel. Se usa al salir: cada servidor vive en
    /// su propio grupo, así que sin esto sobrevivían a la app reteniendo el puerto
    /// y ya nadie podía detenerlos desde ella.
    pub fn stop_all(&self, storage: &Mutex<Storage>) {
        let mut managed: Vec<(String, ManagedProcess)> =
            self.processes.lock().unwrap_or_else(|error| error.into_inner()).drain().collect();
        // La señal va a todos antes de esperar a ninguno: la gracia es común.
        for (_, process) in &managed {
            signal_group(process.child.id(), Signal::Terminate);
        }
        let deadline = Instant::now() + STOP_GRACE_PERIOD;
        for (project_id, process) in &mut managed {
            if !wait_for_exit(&mut process.child, deadline.saturating_duration_since(Instant::now())) {
                signal_group(process.child.id(), Signal::Kill);
                let _ = process.child.kill();
            }
            let code = process.child.wait().ok().and_then(|status| status.code());
            finish_group(process.child.id(), deadline.saturating_duration_since(Instant::now()));
            if let Ok(database) = storage.lock() {
                let _ = database.update_status(project_id, ProjectStatus::Stopped, None);
                let _ = database.command_finished(&process.command_record_id, "stopped", code, None);
            }
        }
    }

    pub fn get(&self, project_id: &str) -> Option<ProcessInfo> {
        self.processes.lock().ok()?.get(project_id).map(|process| process.info.clone())
    }

    fn monitor(&self, app: AppHandle, storage: Arc<Mutex<Storage>>, project_id: String) {
        let registry = self.processes.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(750));
            let completed = {
                let mut processes = match registry.lock() { Ok(value) => value, Err(_) => return };
                let Some(process) = processes.get_mut(&project_id) else { return };
                match process.child.try_wait() {
                    Ok(Some(status)) => processes.remove(&project_id).map(|process| (process, status)),
                    Ok(None) => None,
                    Err(_) => None
                }
            };
            if let Some((process, status)) = completed {
                let success = status.success();
                let code = status.code();
                let database_result = storage.lock().map_err(|_| "El almacenamiento local está ocupado.".to_string()).and_then(|database| {
                    database.update_status(&project_id, if success { ProjectStatus::Stopped } else { ProjectStatus::Error }, if success { None } else { Some("El último proceso terminó con error.") })?;
                    database.command_finished(&process.command_record_id, if success { "completed" } else { "error" }, code, if success { None } else { Some("El proceso terminó con código distinto de cero.") })
                });
                if !success {
                    let _ = app.emit(CRASH_EVENT, CrashReport {
                        project_id: &project_id,
                        project_name: &process.project_name,
                        action: &process.action,
                        exit_code: code,
                    });
                }
                if database_result.is_err() { return; }
                let _ = app.emit(STATUS_EVENT, &project_id);
                return;
            }
        });
    }
}

fn emit_reader<R: Read + Send + 'static>(app: AppHandle, project_id: String, stream: &'static str, reader: R) {
    let (sender, receiver) = mpsc::channel::<LogEntry>();

    thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            let entry = LogEntry { project_id: project_id.clone(), stream: stream.into(), line, timestamp: Utc::now().to_rfc3339() };
            if sender.send(entry).is_err() {
                return;
            }
        }
    });

    thread::spawn(move || {
        let mut batch: Vec<LogEntry> = Vec::with_capacity(LOG_BATCH_SIZE);
        let mut last_flush = Instant::now();
        loop {
            match receiver.recv_timeout(LOG_FLUSH_INTERVAL) {
                Ok(entry) => {
                    batch.push(entry);
                    if batch.len() >= LOG_BATCH_SIZE || last_flush.elapsed() >= LOG_FLUSH_INTERVAL {
                        let _ = app.emit(LOG_EVENT, &batch);
                        batch.clear();
                        last_flush = Instant::now();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if !batch.is_empty() {
                        let _ = app.emit(LOG_EVENT, &batch);
                        batch.clear();
                    }
                    last_flush = Instant::now();
                }
                Err(RecvTimeoutError::Disconnected) => {
                    if !batch.is_empty() {
                        let _ = app.emit(LOG_EVENT, &batch);
                    }
                    return;
                }
            }
        }
    });
}

pub fn enhanced_path() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut paths = Vec::new();
    // macOS GUI apps inherit path_helper PATH, which lists /usr/local/bin
    // (pkg Node) before nvm. Prepend the nvm default so `pnpm` and `node`
    // resolve to the same toolchain (`nvm alias default`). Scanning every
    // installed version would pick Node 18 vs 24 based on readdir order.
    if let Some(nvm_bin) = nvm_default_bin(&home) {
        paths.push(nvm_bin);
    }
    let extras = [
        format!("{home}/.volta/bin"),
        format!("{home}/.asdf/shims"),
        format!("{home}/.local/share/mise/shims"),
        format!("{home}/.cargo/bin"),
        format!("{home}/.local/bin"),
        "/opt/homebrew/bin".into(),
        "/opt/homebrew/sbin".into(),
        "/usr/local/bin".into(),
        "/usr/local/sbin".into(),
        "/usr/bin".into(),
        "/bin".into(),
        "/usr/sbin".into(),
        "/sbin".into(),
    ];
    for extra in extras {
        if !paths.contains(&extra) && Path::new(&extra).is_dir() {
            paths.push(extra);
        }
    }
    if let Ok(inherited) = std::env::var("PATH") {
        for dir in std::env::split_paths(&inherited) {
            let dir = dir.to_string_lossy().to_string();
            if !paths.contains(&dir) {
                paths.push(dir);
            }
        }
    }
    paths.join(":")
}

fn nvm_default_bin(home: &str) -> Option<String> {
    let alias = std::fs::read_to_string(Path::new(home).join(".nvm/alias/default")).ok()?;
    let wanted = alias.trim().trim_start_matches('v');
    if wanted.is_empty() {
        return None;
    }
    let versions = Path::new(home).join(".nvm/versions/node");
    let mut matches: Vec<(Vec<u32>, String)> = Vec::new();
    for entry in std::fs::read_dir(&versions).ok()? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let ver = name.to_string_lossy();
        let ver = ver.trim_start_matches('v');
        if ver != wanted && !ver.starts_with(&format!("{wanted}.")) {
            continue;
        }
        let bin = entry.path().join("bin");
        if bin.is_dir() {
            let key = ver.split('.').filter_map(|part| part.parse().ok()).collect();
            matches.push((key, bin.to_string_lossy().into_owned()));
        }
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0));
    matches.pop().map(|(_, path)| path)
}

/// Envía una señal a todo el grupo del proceso administrado. Solo alcanza a los
/// procesos que el panel lanzó, porque el hijo se creó como líder de su grupo.
#[cfg(unix)]
fn signal_group(group: u32, signal: Signal) {
    // `killpg(0)` y `killpg(1)` alcanzarían al propio panel o a medio sistema.
    let Ok(group) = libc::pid_t::try_from(group) else { return };
    if group <= 1 {
        return;
    }
    let signal = match signal {
        Signal::Terminate => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
    };
    // SAFETY: llamada al sistema sin punteros; si el grupo ya no existe, falla.
    unsafe { libc::killpg(group, signal) };
}

#[cfg(not(unix))]
fn signal_group(_group: u32, _signal: Signal) {}

/// Cierra procesos que no lanzó el panel, uno a uno: su grupo puede incluir la
/// terminal desde la que se iniciaron. La hora de arranque identifica a cada uno,
/// por si su número se recicla mientras se espera.
#[cfg(unix)]
pub fn terminate(pids: &[u32]) -> Result<(), String> {
    let started: Vec<(u32, i64)> = pids.iter().filter_map(|pid| Some((*pid, crate::native::started_at(*pid)?))).collect();
    let alive = || started.iter().filter(|(pid, since)| crate::native::started_at(*pid) == Some(*since)).map(|(pid, _)| *pid).collect::<Vec<_>>();
    let wait = |grace: Duration| {
        let deadline = Instant::now() + grace;
        while !alive().is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
        }
        alive()
    };
    for (signal, grace) in [(libc::SIGTERM, STOP_GRACE_PERIOD), (libc::SIGKILL, Duration::from_secs(1))] {
        for pid in alive() {
            let Ok(pid) = libc::pid_t::try_from(pid) else { continue };
            if pid > 1 {
                // SAFETY: llamada al sistema sin punteros; si ya no existe, falla.
                unsafe { libc::kill(pid, signal) };
            }
        }
        if wait(grace).is_empty() {
            return Ok(());
        }
    }
    let left = alive().iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    Err(format!("No se pudo cerrar el proceso {left}. Puede ser de otro usuario."))
}

#[cfg(not(unix))]
pub fn terminate(_pids: &[u32]) -> Result<(), String> {
    Err("Cerrar servidores ajenos no está disponible en este sistema.".into())
}

/// Espera a que no quede nadie en el grupo y cierra por la fuerza a quien siga.
/// Mientras tenga miembros, el sistema no reutiliza su identificador.
fn finish_group(group: u32, grace: Duration) {
    let deadline = Instant::now() + grace;
    while group_alive(group) {
        if Instant::now() >= deadline {
            signal_group(group, Signal::Kill);
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(unix)]
fn group_alive(group: u32) -> bool {
    let Ok(group) = libc::pid_t::try_from(group) else { return false };
    // SAFETY: la señal 0 no se entrega, solo comprueba que haya destinatario.
    group > 1 && unsafe { libc::killpg(group, 0) } == 0
}

#[cfg(not(unix))]
fn group_alive(_group: u32) -> bool { false }

#[derive(Clone, Copy)]
enum Signal {
    Terminate,
    Kill,
}

/// Espera a que el hijo termine dentro del plazo. Devuelve `true` si terminó.
fn wait_for_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(_) => return false,
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn command_available(program: &str, cwd: &Path) -> bool {
    let candidate = std::path::Path::new(program);
    if candidate.is_file() || cwd.join(candidate).is_file() {
        return true;
    }
    if candidate.components().count() > 1 {
        return false;
    }
    let paths = enhanced_path();
    std::env::split_paths(&paths).any(|dir| dir.join(program).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn register_fixture(manager: &ProcessManager, id: &str, child: Child) {
        let pid = child.id();
        manager.processes.lock().expect("registry").insert(id.into(), ManagedProcess {
            child,
            action: "dev".into(),
            script: None,
            expected_port: None,
            project_name: id.into(),
            info: ProcessInfo { project_id: id.into(), pid, started_at: "now".into(), command: "fixture".into() },
            command_record_id: format!("record-{id}"),
        });
    }

    fn is_alive(pid: u32) -> bool {
        Command::new("/bin/kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    #[test]
    fn stops_only_a_child_owned_by_the_manager() {
        let manager = ProcessManager::default();
        let mut command = Command::new("/bin/sleep");
        command.arg("30");
        #[cfg(unix)]
        command.process_group(0);
        register_fixture(&manager, "project-a", command.spawn().expect("start fixture child"));
        let (_, status) = manager.stop_managed("project-a").expect("stop owned child");
        assert!(!status.success());
        assert!(manager.get("project-a").is_none());
        assert!(manager.stop_managed("external-project").is_err());
    }

    /// El caso real: `npm run dev` delega el servidor a un nieto. Terminar solo al
    /// hijo directo dejaba ese nieto vivo reteniendo el puerto del proyecto.
    #[cfg(unix)]
    #[test]
    fn stops_the_whole_process_tree_not_just_the_direct_child() {
        let manager = ProcessManager::default();
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg("/bin/sleep 30 & echo $!; wait")
            .stdout(Stdio::piped())
            .process_group(0);
        let mut child = command.spawn().expect("start fixture shell");
        let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
        let mut line = String::new();
        reader.read_line(&mut line).expect("grandchild pid");
        let grandchild: u32 = line.trim().parse().expect("parse grandchild pid");
        assert!(is_alive(grandchild), "el nieto debería estar vivo antes de detener");

        register_fixture(&manager, "project-tree", child);
        manager.stop_managed("project-tree").expect("stop process tree");

        // El nieto recibió la señal a través del grupo, no solo el hijo directo.
        assert!(!is_alive(grandchild), "el nieto siguió vivo tras detener el proyecto");
    }

    /// Reiniciar depende de esto: al volver de detener, el puerto ya está libre
    /// aunque el servidor sea un nieto que tarda en cerrarse.
    #[cfg(unix)]
    #[test]
    fn stopping_waits_for_a_grandchild_that_outlives_its_leader() {
        let manager = ProcessManager::default();
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg("/bin/sh -c 'trap \"/bin/sleep 0.6; exit 0\" TERM; echo $$; while :; do /bin/sleep 0.1; done' & wait")
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("start fixture shell");
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("stdout")).read_line(&mut line).expect("pid");
        let grandchild: u32 = line.trim().parse().expect("parse pid");
        register_fixture(&manager, "lento", child);
        manager.stop_managed("lento").expect("stop");
        assert!(!is_alive(grandchild), "el nieto seguía vivo al volver de detener");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn terminates_a_foreign_process_even_if_it_ignores_the_request() {
        let mut child = Command::new("/bin/sh").arg("-c").arg("trap '' TERM; echo ya; while :; do /bin/sleep 0.1; done").stdout(Stdio::piped()).spawn().expect("sh");
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("stdout")).read_line(&mut line).expect("ready");
        let pid = child.id();
        // Alguien tiene que recogerlo al morir, como haría su terminal.
        let reaper = thread::spawn(move || child.wait());
        terminate(&[pid]).expect("terminate");
        assert!(!reaper.join().expect("join").expect("wait").success());
    }

    /// Al salir de la app no puede quedar ningún servidor suelto.
    #[cfg(unix)]
    #[test]
    fn quitting_stops_every_managed_process() {
        let directory = tempfile::tempdir().expect("tempdir");
        let storage = Mutex::new(Storage::open(&directory.path().join("db.sqlite3")).expect("storage"));
        let manager = ProcessManager::default();
        let mut pids = Vec::new();
        for id in ["uno", "dos", "tres"] {
            let child = Command::new("/bin/sleep").arg("30").process_group(0).spawn().expect("sleep");
            pids.push(child.id());
            register_fixture(&manager, id, child);
        }
        assert_eq!(manager.running().len(), 3);
        let start = Instant::now();
        manager.stop_all(&storage);
        assert!(start.elapsed() < STOP_GRACE_PERIOD, "debe pararlos a la vez, no uno tras otro");
        assert!(manager.running().is_empty());
        assert!(pids.into_iter().all(|pid| !is_alive(pid)));
    }

    #[test]
    fn nvm_default_bin_uses_alias_not_the_oldest_installed_version() {
        let dir = tempfile::tempdir().expect("temp home");
        let home = dir.path();
        std::fs::create_dir_all(home.join(".nvm/alias")).unwrap();
        std::fs::create_dir_all(home.join(".nvm/versions/node/v18.20.8/bin")).unwrap();
        std::fs::create_dir_all(home.join(".nvm/versions/node/v24.8.0/bin")).unwrap();
        std::fs::write(home.join(".nvm/alias/default"), "24\n").unwrap();
        let got = nvm_default_bin(&home.to_string_lossy()).expect("default bin");
        assert!(got.ends_with("v24.8.0/bin"), "got {got}");
    }
}
