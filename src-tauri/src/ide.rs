use crate::domain::{IdeConfig, IdeSettings};
use crate::storage::{command_available, validate_ide_command};
use std::path::Path;
use std::process::Command;

pub fn launch_tool(settings: &IdeSettings, tool_id: &str, project_path: &Path) -> Result<(), String> {
    match tool_id {
        "finder" => launch_finder(project_path),
        "terminal" => launch_terminal(project_path),
        "antigravity" => launch_antigravity(settings, project_path),
        "codex" => launch_codex(settings, project_path),
        "claude" => launch_claude(settings, project_path),
        _ => launch_ide(settings, tool_id, project_path),
    }
}

fn launch_antigravity(settings: &IdeSettings, project_path: &Path) -> Result<(), String> {
    if let Some(tool) = settings.tools.iter().find(|tool| tool.id == "antigravity") {
        if let Some(command) = &tool.command {
            let trimmed = command.trim();
            if !trimmed.is_empty() && command_available(trimmed) {
                return spawn(trimmed, &[project_path.to_string_lossy().as_ref()], project_path);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Antigravity IDE.app").exists() {
            return spawn("open", &["-a", "Antigravity IDE", project_path.to_string_lossy().as_ref()], project_path);
        }
        if Path::new("/Applications/Dev/Antigravity.app").exists() {
            return spawn("open", &["-a", "/Applications/Dev/Antigravity.app", project_path.to_string_lossy().as_ref()], project_path);
        }
        return spawn("open", &["-a", "Antigravity", project_path.to_string_lossy().as_ref()], project_path);
    }
    #[cfg(not(target_os = "macos"))]
    Err("Abrir Antigravity no está configurado para este sistema operativo.".into())
}

fn launch_codex(settings: &IdeSettings, project_path: &Path) -> Result<(), String> {
    if let Some(tool) = settings.tools.iter().find(|tool| tool.id == "codex") {
        if let Some(command) = &tool.command {
            let trimmed = command.trim();
            if !trimmed.is_empty() && (command_available(trimmed) || Path::new(trimmed).is_file()) {
                return spawn(trimmed, &[project_path.to_string_lossy().as_ref()], project_path);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Codex.app").exists() {
            return spawn("open", &["-a", "Codex", project_path.to_string_lossy().as_ref()], project_path);
        }
        if Path::new("/opt/homebrew/bin/codex").exists() {
            return spawn("/opt/homebrew/bin/codex", &[project_path.to_string_lossy().as_ref()], project_path);
        }
        if command_available("codex") {
            return spawn("codex", &[project_path.to_string_lossy().as_ref()], project_path);
        }
    }
    launch_ide(settings, "codex", project_path)
}

/// Claude Code es una CLI interactiva: necesita una terminal, así que se abre
/// una ventana nueva en la carpeta del proyecto y se ejecuta `claude` en ella.
fn launch_claude(settings: &IdeSettings, project_path: &Path) -> Result<(), String> {
    let configured = settings.tools.iter().find(|tool| tool.id == "claude")
        .and_then(|tool| tool.command.as_deref())
        .map(str::trim)
        .filter(|command| !command.is_empty())
        .unwrap_or("claude");
    validate_ide_command(configured)?;
    let program = resolve_command(configured)
        .ok_or_else(|| format!("No se encontró «{configured}» en PATH. Instala Claude Code o configura su ruta en Ajustes."))?;

    #[cfg(target_os = "macos")]
    {
        let shell_line = format!("cd {} && {}", shell_quote(&project_path.to_string_lossy()), shell_quote(&program));
        let applescript = shell_line.replace('\\', "\\\\").replace('"', "\\\"");
        return spawn("osascript", &[
            "-e", &format!("tell application \"Terminal\" to do script \"{applescript}\""),
            "-e", "tell application \"Terminal\" to activate",
        ], project_path);
    }
    #[cfg(target_os = "linux")]
    return spawn("x-terminal-emulator", &["--working-directory", project_path.to_string_lossy().as_ref(), "-e", &program], project_path);
    #[cfg(target_os = "windows")]
    return spawn("wt", &["-d", project_path.to_string_lossy().as_ref(), &program], project_path);
    #[allow(unreachable_code)]
    Err("Abrir Claude no está configurado para este sistema operativo.".into())
}

fn resolve_command(command: &str) -> Option<String> {
    let candidate = Path::new(command);
    if candidate.components().count() > 1 { return candidate.is_file().then(|| command.to_string()); }
    std::env::split_paths(&crate::process::enhanced_path())
        .map(|dir| dir.join(command))
        .find(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
}

#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String { format!("'{}'", value.replace('\'', "'\\''")) }

fn launch_finder(project_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return spawn("open", &[project_path.to_string_lossy().as_ref()], project_path);
    #[cfg(target_os = "windows")]
    return spawn("explorer", &[project_path.to_string_lossy().as_ref()], project_path);
    #[cfg(target_os = "linux")]
    return spawn("xdg-open", &[project_path.to_string_lossy().as_ref()], project_path);
    #[allow(unreachable_code)]
    Err("Abrir el explorador no está configurado para este sistema operativo.".into())
}

fn launch_terminal(project_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return spawn("open", &["-a", "Terminal", project_path.to_string_lossy().as_ref()], project_path);
    #[cfg(target_os = "linux")]
    return spawn("x-terminal-emulator", &["--working-directory", project_path.to_string_lossy().as_ref()], project_path);
    #[cfg(target_os = "windows")]
    return spawn("wt", &["-d", project_path.to_string_lossy().as_ref()], project_path);
    #[allow(unreachable_code)]
    Err("Abrir la terminal no está configurado para este sistema operativo.".into())
}

fn launch_ide(settings: &IdeSettings, tool_id: &str, project_path: &Path) -> Result<(), String> {
    let tool: &IdeConfig = settings.tools.iter().find(|tool| tool.id == tool_id)
        .ok_or_else(|| "La herramienta solicitada no existe en Ajustes.".to_string())?;
    let command = tool.command.as_deref().ok_or_else(|| format!("Configura el comando para {} en Ajustes.", tool.label))?;
    validate_ide_command(command)?;
    if !command_available(command) { return Err(format!("No se encontró «{command}» en PATH. Configúralo en Ajustes o instala la herramienta.")); }
    spawn(command, &[project_path.to_string_lossy().as_ref()], project_path)
}

fn spawn(program: &str, args: &[&str], working_directory: &Path) -> Result<(), String> {
    Command::new(program).args(args).current_dir(working_directory).spawn()
        .map(|_| ())
        .map_err(|error| format!("No se pudo abrir la herramienta: {error}"))
}

pub fn open_url(url: &str) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) { return Err("Solo se pueden abrir URLs HTTP(S) locales o explícitamente registradas.".into()); }
    // Una app empaquetada hereda un PATH mínimo: en macOS se usa la ruta absoluta
    // y se espera el resultado para no tragarse un fallo de `open`.
    #[cfg(target_os = "macos")]
    return run_opener("/usr/bin/open", &[url]);
    #[cfg(target_os = "linux")]
    return run_opener("xdg-open", &[url]);
    #[cfg(target_os = "windows")]
    return run_opener("explorer", &[url]);
    #[allow(unreachable_code)]
    Err("Abrir URLs no está configurado para este sistema operativo.".into())
}

#[allow(dead_code)]
fn run_opener(program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program).args(args).output()
        .map_err(|error| format!("No se pudo abrir el navegador: {error}"))?;
    // `explorer` devuelve 1 incluso cuando abre la URL correctamente.
    if output.status.success() || cfg!(target_os = "windows") { return Ok(()); }
    let detail = String::from_utf8_lossy(&output.stderr);
    Err(format!("No se pudo abrir el navegador: {}", detail.trim()))
}
