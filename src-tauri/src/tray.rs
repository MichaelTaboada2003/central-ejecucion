//! Icono en la barra de menús: ver, abrir, arrancar y detener sin la ventana.
use crate::commands::run;
use crate::domain::{Project, ProjectKind, ProjectStatus, RunProjectRequest};
use crate::AppState;
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};

const TRAY_ID: &str = "main";
/// Cuántos proyectos parados se ofrecen: los primeros de la lista, que ya viene
/// ordenada por fijados y uso reciente.
const STARTABLE_LIMIT: usize = 8;

/// Huella del último menú pintado, para no reconstruirlo si nada cambió.
#[derive(Default)]
pub struct TrayState(Mutex<String>);

/// Trazo de «prompt» (`>_`) dibujado a mano: una plantilla monocroma que macOS
/// tiñe según el tema y el fondo de la barra.
fn icon() -> Image<'static> {
    const SIZE: usize = 36;
    const HALF_STROKE: f32 = 2.2;
    let strokes = [((7.0, 9.0), (16.0, 18.0)), ((16.0, 18.0), (7.0, 27.0)), ((19.0, 27.0), (30.0, 27.0))];
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let distance = strokes
                .iter()
                .map(|&((ax, ay), (bx, by)): &((f32, f32), (f32, f32))| {
                    let (dx, dy) = (bx - ax, by - ay);
                    let along = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    (px - ax - along * dx).hypot(py - ay - along * dy)
                })
                .fold(f32::MAX, f32::min);
            let alpha = (HALF_STROKE + 0.5 - distance).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[0, 0, 0, (alpha * 255.0) as u8]);
        }
    }
    Image::new_owned(rgba, SIZE as u32, SIZE as u32)
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_menu(app: &AppHandle, projects: &[Project]) -> tauri::Result<Menu<Wry>> {
    let state = app.state::<AppState>();
    let mut menu = MenuBuilder::new(app);
    let running: Vec<&Project> = projects.iter().filter(|project| project.status == ProjectStatus::Running).collect();
    if running.is_empty() {
        menu = menu.item(&MenuItemBuilder::new("Nada en marcha").enabled(false).build(app)?);
    }
    for project in &running {
        let label = match project.port {
            Some(port) => format!("● {}  :{port}", project.name),
            None => format!("● {}", project.name),
        };
        let mut submenu = SubmenuBuilder::new(app, label);
        if project.local_url.is_some() {
            submenu = submenu.text(format!("url:{}", project.id), "Abrir en el navegador");
        }
        submenu = submenu.text(format!("open:{}", project.id), "Ver en el panel");
        // Lo que no lanzó el panel se confirma en la ventana.
        submenu = submenu.separator();
        submenu = match state.processes.get(&project.id) {
            Some(_) => submenu.text(format!("stop:{}", project.id), "Detener"),
            None => submenu.text(format!("confirm-stop:{}", project.id), "Detener…"),
        };
        menu = menu.item(&submenu.build()?);
    }
    let startable: Vec<&Project> = projects.iter().filter(|project| can_start(project)).take(STARTABLE_LIMIT).collect();
    if !startable.is_empty() {
        let mut submenu = SubmenuBuilder::new(app, "Iniciar");
        for project in startable {
            submenu = submenu.text(format!("run:{}", project.id), &project.name);
        }
        menu = menu.separator().item(&submenu.build()?);
    }
    menu.separator()
        .text("show", "Mostrar Dev Command Center")
        .text("quit", "Salir y detener todo")
        .build()
}

fn can_start(project: &Project) -> bool {
    project.dev_command.is_some()
        && project.kind == ProjectKind::Service
        && !project.is_archived
        && project.status == ProjectStatus::Stopped
}

fn signature(app: &AppHandle, projects: &[Project]) -> String {
    let state = app.state::<AppState>();
    projects
        .iter()
        .filter(|project| project.status == ProjectStatus::Running || can_start(project))
        .map(|project| {
            format!("{}|{}|{:?}|{}|{}\n", project.id, project.name, project.port, project.status.as_str(), state.processes.get(&project.id).is_some())
        })
        .collect()
}

/// Pone el menú al día. Los menús de AppKit solo se tocan en el hilo principal.
pub fn refresh(app: &AppHandle, projects: &[Project]) {
    let next = signature(app, projects);
    {
        let state = app.state::<TrayState>();
        let mut current = state.0.lock().unwrap_or_else(|error| error.into_inner());
        if *current == next {
            return;
        }
        *current = next;
    }
    let projects = projects.to_vec();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(tray) = handle.tray_by_id(TRAY_ID) else { return };
        if let Ok(menu) = build_menu(&handle, &projects) {
            let _ = tray.set_menu(Some(menu));
        }
        let running = projects.iter().filter(|project| project.status == ProjectStatus::Running).count();
        let _ = tray.set_title((running > 0).then(|| running.to_string()));
    });
}

fn handle(app: &AppHandle, id: &str) {
    match id {
        "show" => return show_window(app),
        "quit" => return app.exit(0),
        _ => {}
    }
    let Some((verb, project_id)) = id.split_once(':') else { return };
    let (verb, project_id, app) = (verb.to_string(), project_id.to_string(), app.clone());
    // Fuera del hilo principal: arrancar escanea el proyecto y detener espera
    // hasta dos segundos y medio a que el servidor cierre.
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let outcome = match verb.as_str() {
            "url" => run::open_live_url(&project_id, &state),
            "open" => {
                show_window(&app);
                app.emit("tray://open-project", &project_id).map_err(|error| error.to_string())
            }
            "stop" => run::stop_project(project_id, None, app.clone(), app.state()),
            "confirm-stop" => {
                show_window(&app);
                app.emit("tray://confirm-stop", &project_id).map_err(|error| error.to_string())
            }
            "run" => run::run_project(RunProjectRequest { project_id, action: "dev".into(), script: None }, app.clone(), app.state()).map(|_| ()),
            _ => Ok(()),
        };
        if let Err(message) = outcome {
            // Sin ventana no hay dónde explicar el fallo: se muestra y se avisa.
            show_window(&app);
            let _ = app.emit("tray://error", message);
        }
    });
}

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    app.manage(TrayState::default());
    let menu = build_menu(app, &[])?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon())
        .icon_as_template(true)
        .tooltip("Dev Command Center")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| handle(app, event.id().as_ref()))
        .build(app)?;
    Ok(())
}
