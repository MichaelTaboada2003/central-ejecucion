//! Ejecución de comandos del proyecto y apertura de herramientas externas.
use crate::domain::{PortInfo, ProcessInfo, ProjectStatus, RunProjectRequest};
use crate::probe::{external_processes, invalidate_probe_cache, ExternalServer, LiveServer};
use crate::process::{self, Launch, STATUS_EVENT};
use crate::{monitor, scanner};
use tauri::Emitter;
use crate::{ide, scanner::scan_project, trusted_project_root, AppState};

#[tauri::command(async)]
pub fn run_project(request: RunProjectRequest, app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<ProcessInfo, String> {
    if state.processes.get(&request.project_id).is_some() {
        return Err("Este proyecto ya tiene un proceso en marcha. Deténlo o reinícialo.".into());
    }
    if request.action == "dev" {
        if let (project, Some(server)) = monitor::live_project(&state, &request.project_id)? {
            return Err(started_elsewhere(&project.name, &server));
        }
    }
    launch(request, None, app, &state)
}

/// Lanza el comando. `preferred_port` es el que tenía antes de reiniciar.
fn launch(request: RunProjectRequest, preferred_port: Option<u16>, app: tauri::AppHandle, state: &AppState) -> Result<ProcessInfo, String> {
    let mut project = state.with_storage(|db| db.get_project(&request.project_id))?;
    let root = trusted_project_root(&project)?;
    let scan = scan_project(&root)?;
    // El proyecto pudo cambiar desde el último escaneo: lo que se guarda es lo
    // que declara hoy, nunca el puerto alternativo de este arranque.
    project.adopt_scan(&scan);
    let _ = state.with_storage(|db| db.refresh_project_metadata(&project));

    // El puerto se resuelve una sola vez y se pasa explícitamente al constructor
    // del comando, para que ambos no puedan discrepar.
    let mut port = None;
    if request.action == "dev" {
        if !scan.installed_dependencies && scan.declared_dependencies > 0 {
            return Err("Primero debes instalar las dependencias del proyecto antes de iniciar el servidor de desarrollo.".into());
        }
        port = preferred_port.filter(|port| scan.port.is_some() && !scanner::is_port_in_use(*port)).or_else(|| scanner::resolve_dev_port(&scan));
    }

    let mut spec = scanner::command_for_action_on_port(&root, &scan, &request.action, request.script.as_deref(), port)?;
    // Las variables de la bóveda se inyectan DEBAJO de las que calcula el
    // detector, no encima: el puerto se resuelve al primero libre, y un
    // `PORT=3000` guardado en la bóveda haría que el servidor intentase abrir el
    // que está ocupado.
    let vault = state.with_storage(|db| db.list_env_vars_for_project(&request.project_id))?;
    if !vault.is_empty() {
        let mut merged = crate::env_vars::merge_for_process(&vault);
        merged.extend(std::mem::take(&mut spec.env));
        spec.env = merged;
    }
    let launch = Launch { action: request.action, script: request.script, port, spec };
    match state.processes.start(app, state.storage.clone(), project.clone(), launch) {
        Ok(process) => {
            invalidate_probe_cache();
            Ok(process)
        }
        Err(error) => {
            let _ = state.with_storage(|db| db.update_status(&project.id, ProjectStatus::Error, Some(&error)));
            Err(error)
        }
    }
}

fn started_elsewhere(name: &str, server: &LiveServer) -> String {
    let place = server.port.map(|port| format!(" en el puerto {port}")).unwrap_or_default();
    format!("«{name}» ya está en marcha{place}, pero lo arrancó otro programa (PID {}). Deténlo o reinícialo para manejarlo desde aquí.", server.pid)
}

#[tauri::command(async)]
pub fn stop_project(project_id: String, include_external: Option<bool>, app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let result = if state.processes.get(&project_id).is_some() {
        state.processes.stop(&app, &state.storage, &project_id)
    } else {
        stop_external(&project_id, include_external.unwrap_or(false), &state)
    };
    invalidate_probe_cache();
    let _ = app.emit(STATUS_EVENT, &project_id);
    result
}

/// Cierra lo que arrancó otro programa. Solo con el visto bueno del usuario.
fn stop_external(project_id: &str, confirmed: bool, state: &AppState) -> Result<(), String> {
    let (project, server) = monitor::live_project(state, project_id)?;
    let server = server.ok_or("Este proyecto ya no está en marcha.")?;
    if !confirmed {
        return Err(started_elsewhere(&project.name, &server));
    }
    process::terminate(&external_processes(&project, &server))?;
    state.with_storage(|db| db.update_status(project_id, ProjectStatus::Stopped, None))
}

/// Servidores del proyecto que no lanzó el panel, para enseñarlos antes de cerrarlos.
#[tauri::command(async)]
pub fn list_external_servers(project_id: String, state: tauri::State<'_, AppState>) -> Result<Vec<ExternalServer>, String> {
    Ok(monitor::live_project(&state, &project_id)?.1.map(|server| server.external).unwrap_or_default())
}

#[tauri::command(async)]
pub fn restart_project(project_id: String, include_external: Option<bool>, app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<ProcessInfo, String> {
    let (project, server) = monitor::live_project(&state, &project_id)?;
    let port = server.as_ref().and_then(|server| server.port);
    let Some(previous) = state.processes.relaunch(&project_id) else {
        if server.is_some() {
            // Antes de cerrar nada, que haya con qué volver a arrancarlo.
            let root = trusted_project_root(&project)?;
            scanner::command_for_action_on_port(&root, &scan_project(&root)?, "dev", None, port)?;
            stop_external(&project_id, include_external.unwrap_or(false), &state)?;
            invalidate_probe_cache();
        }
        return launch(RunProjectRequest { project_id, action: "dev".into(), script: None }, port, app, &state);
    };
    state.processes.stop(&app, &state.storage, &project_id)?;
    invalidate_probe_cache();
    launch(RunProjectRequest { project_id, action: previous.action, script: previous.script }, port, app, &state)
}

#[tauri::command(async)]
pub fn inspect_project_port(project_id: String, state: tauri::State<'_, AppState>) -> Result<Option<PortInfo>, String> {
    let (project, server) = monitor::live_project(&state, &project_id)?;
    Ok(project.port.map(|port| PortInfo { port, pid: server.as_ref().map(|server| server.pid), listening: server.is_some() }))
}

#[tauri::command(async)]
pub fn open_project_url(project_id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    open_live_url(&project_id, &state)
}

/// Abre la dirección en la que el proyecto responde ahora, no la que se supuso.
pub(crate) fn open_live_url(project_id: &str, state: &AppState) -> Result<(), String> {
    let (project, server) = monitor::live_project(state, project_id)?;
    if server.is_none() {
        return Err("El proyecto no está en ejecución. Inicia el proyecto antes de abrir su URL.".into());
    }
    let url = project.local_url.ok_or("El proceso está en marcha, pero todavía no escucha en ningún puerto. Revisa su salida en «Procesos y logs».")?;
    ide::open_url(&url)
}

#[tauri::command(async)]
pub fn launch_project_tool(project_id: String, tool_id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let project = state.with_storage(|db| db.get_project(&project_id))?;
    let root = trusted_project_root(&project)?;
    let settings = state.with_storage(|db| db.ide_settings())?;
    ide::launch_tool(&settings, &tool_id, &root)
}

#[tauri::command(async)]
pub fn open_external_url(url: String) -> Result<(), String> {
    ide::open_url(&url)
}

/// Todos los puertos TCP en escucha de la máquina, con el proyecto dueño de
/// cada uno y los proyectos a los que un proceso ajeno les ocupa el puerto.
#[tauri::command(async)]
pub fn list_listening_ports(state: tauri::State<'_, AppState>) -> Result<Vec<crate::probe::ListeningPort>, String> {
    let projects = state.with_storage(|db| db.list_projects())?;
    Ok(crate::probe::port_radar(&projects, &state.processes.roots()))
}

/// Servidores que estaban en marcha la última vez que se cerró la app.
#[tauri::command(async)]
pub fn get_last_session(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    let saved = state.with_storage(|db| db.get_setting(crate::LAST_SESSION_KEY))?;
    Ok(saved.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
}

#[tauri::command(async)]
pub fn clear_last_session(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.with_storage(|db| db.set_setting(crate::LAST_SESSION_KEY, "[]"))
}
