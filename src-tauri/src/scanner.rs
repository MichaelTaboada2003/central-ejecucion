use crate::domain::{CommandSpec, DeclaredDependency, DetectedScript, ProjectScan, ProjectKind};
use crate::python_server::{self, Launcher};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn canonical_project_path(raw: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(raw);
    if !candidate.exists() {
        return Err(format!("La ruta no existe: {raw}"));
    }
    let canonical = fs::canonicalize(candidate)
        .map_err(|error| format!("No se pudo resolver la ruta: {error}"))?;
    if !canonical.is_dir() {
        return Err("La ruta debe apuntar a una carpeta de proyecto.".into());
    }
    Ok(canonical)
}

/// Orden en el que se busca el script que arranca el entorno de desarrollo.
///
/// `start:dev` va antes que `start` por NestJS: `start` es `nest start` (sin
/// recarga) y `start:dev` es `nest start --watch`, que es lo que se espera de un
/// servidor de desarrollo. `start` queda como ultimo recurso genérico (Create
/// React App y similares solo tienen ese).
pub const DEV_SCRIPT_PREFERENCE: &[&str] = &["dev", "start:dev", "develop", "web", "start", "serve"];

pub fn scan_project(path: &Path) -> Result<ProjectScan, String> {
    let mut scan = ProjectScan::default();
    let mut types = Vec::new();
    let mut frameworks = BTreeSet::new();
    let mut manifests = Vec::new();
    let mut lockfile = None;

    // Check for monorepo / workspace files
    if path.join("pnpm-workspace.yaml").is_file() {
        manifests.push("pnpm-workspace.yaml".to_string());
        frameworks.insert("pnpm Workspace".to_string());
        frameworks.insert("Monorepo".to_string());
        if scan.package_manager.is_none() { scan.package_manager = Some("pnpm".into()); }
    }
    if path.join("moon.yml").is_file() {
        manifests.push("moon.yml".to_string());
        frameworks.insert("Moonrepo".to_string());
        frameworks.insert("Monorepo".to_string());
        scan.scripts.push(DetectedScript { name: "dev".into(), command: "moon dev".into(), source: "moon.yml".into() });
        scan.scripts.push(DetectedScript { name: "build".into(), command: "moon run :build".into(), source: "moon.yml".into() });
        scan.scripts.push(DetectedScript { name: "test".into(), command: "moon run :test".into(), source: "moon.yml".into() });
        scan.dev_command = Some("moon dev".into());
    }
    if path.join("turbo.json").is_file() {
        manifests.push("turbo.json".to_string());
        frameworks.insert("Turborepo".to_string());
        frameworks.insert("Monorepo".to_string());
    }
    if path.join("nx.json").is_file() {
        manifests.push("nx.json".to_string());
        frameworks.insert("Nx".to_string());
        frameworks.insert("Monorepo".to_string());
    }
    if path.join("src-tauri").join("tauri.conf.json").is_file() || path.join("tauri.conf.json").is_file() {
        manifests.push("tauri.conf.json".to_string());
        frameworks.insert("Tauri".to_string());
    }
    if path.join("render.yaml").is_file() {
        manifests.push("render.yaml".to_string());
    }
    if path.join("vercel.json").is_file() {
        manifests.push("vercel.json".to_string());
    }

    // 1. Root Node.js scan
    let package_path = path.join("package.json");
    if package_path.is_file() {
        if !types.contains(&"Node.js".to_string()) { types.push("Node.js".to_string()); }
        manifests.push("package.json".to_string());
        if let Ok(package_json) = read_json(&package_path) {
            let manager = detect_node_manager(path);
            lockfile = manager.as_ref().and_then(|value| lockfile_name(value)).filter(|name| path.join(name).is_file()).map(str::to_string);
            if scan.package_manager.is_none() { scan.package_manager = manager.clone(); }
            if let Some(scripts) = package_json.get("scripts").and_then(|s| s.as_object()) {
                for (name, _) in scripts {
                    if let Some((sname, cmd)) = command_for_node_script(manager.as_deref(), name) {
                        scan.scripts.push(DetectedScript { name: sname, command: cmd, source: "package.json".into() });
                    }
                }
            }

            if let Some(deps) = package_json.get("dependencies").and_then(|value| value.as_object()) {
                for (name, val) in deps {
                    scan.dependencies.push(DeclaredDependency {
                        name: name.clone(),
                        version: val.as_str().map(str::to_string),
                        is_dev: false,
                        source: "package.json".into(),
                    });
                }
            }
            if let Some(dev_deps) = package_json.get("devDependencies").and_then(|value| value.as_object()) {
                for (name, val) in dev_deps {
                    scan.dependencies.push(DeclaredDependency {
                        name: name.clone(),
                        version: val.as_str().map(str::to_string),
                        is_dev: true,
                        source: "package.json".into(),
                    });
                }
            }

            let dependency_names = package_json
                .get("dependencies")
                .and_then(|value| value.as_object())
                .into_iter()
                .flat_map(|value| value.keys())
                .chain(
                    package_json
                        .get("devDependencies")
                        .and_then(|value| value.as_object())
                        .into_iter()
                        .flat_map(|value| value.keys()),
                )
                .cloned()
                .collect::<Vec<_>>();
            add_node_frameworks(&dependency_names, &mut frameworks);
            if scan.dev_command.is_none() { scan.dev_command = script_command(&scan.scripts, DEV_SCRIPT_PREFERENCE); }
            if scan.build_command.is_none() { scan.build_command = script_command(&scan.scripts, &["build"]); }
            if scan.test_command.is_none() { scan.test_command = script_command(&scan.scripts, &["test"]); }
            // El puerto se lee SOLO del script de desarrollo elegido. Mirar el
            // texto de todos los scripts hacia que un `storybook dev -p 6006`
            // le robara el puerto a un `next dev` que no declara ninguno, y la
            // app abria la URL equivocada y arrancaba el servidor en el puerto
            // de Storybook.
            if scan.port.is_none() {
                scan.port = package_json
                    .get("scripts")
                    .and_then(|value| value.as_object())
                    .and_then(|scripts| {
                        DEV_SCRIPT_PREFERENCE
                            .iter()
                            .find_map(|name| scripts.get(*name).and_then(|value| value.as_str()))
                    })
                    .and_then(detect_port);
            }
        }
    }

    // 2. Root Python scan
    let pyproject = path.join("pyproject.toml");
    let requirements = path.join("requirements.txt");
    let poetry_lock = path.join("poetry.lock");
    let uv_lock = path.join("uv.lock");
    // Un proyecto Python puede no declarar ningún manifiesto (scripts sueltos,
    // notebooks, trabajos de clase). Antes esos casos quedaban como «Desconocido»
    // aunque tuvieran `__pycache__`, `.pytest_cache` o un entorno virtual dentro.
    let python_manifests = [
        "manage.py", "setup.py", "setup.cfg", "Pipfile", "environment.yml", "environment.yaml", ".python-version",
    ];
    let has_python_manifest = pyproject.is_file()
        || requirements.is_file()
        || python_manifests.iter().any(|name| path.join(name).is_file());
    let has_python_environment = path.join("__pycache__").is_dir()
        || path.join(".pytest_cache").is_dir()
        || has_virtualenv(path);
    if has_python_manifest || has_python_environment {
        if !types.contains(&"Python".to_string()) { types.push("Python".to_string()); }
        for name in python_manifests {
            if path.join(name).is_file() && !manifests.contains(&name.to_string()) {
                manifests.push(name.to_string());
            }
        }
        if pyproject.is_file() {
            manifests.push("pyproject.toml".to_string());
            if let Some(content) = read_manifest(&pyproject) {
                parse_pyproject_dependencies(&content, &mut scan.dependencies, "pyproject.toml");
            }
        }
        if requirements.is_file() {
            manifests.push("requirements.txt".to_string());
            if let Some(req_content) = read_manifest(&requirements) {
                for line in req_content.lines() {
                    let trimmed = line.trim();
                    // `-r otro.txt`, `-e .` o `--index-url ...` son opciones de
                    // pip, no paquetes: contarlas inventaba dependencias.
                    if !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with('-') {
                        let (name, ver) = parse_python_requirement(trimmed);
                        scan.dependencies.push(DeclaredDependency {
                            name,
                            version: ver,
                            is_dev: false,
                            source: "requirements.txt".into(),
                        });
                    }
                }
            }
        }
        let python_text = [pyproject.as_path(), requirements.as_path()]
            .iter()
            .filter(|file| file.is_file())
            .filter_map(|file| read_manifest(file))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        for (needle, framework) in [("streamlit", "Streamlit"), ("fastapi", "FastAPI"), ("django", "Django"), ("flask", "Flask")]
        {
            if python_text.contains(needle) { frameworks.insert(framework.to_string()); }
        }
        if uv_lock.is_file() {
            if scan.package_manager.is_none() { scan.package_manager = Some("uv".into()); }
            if lockfile.is_none() { lockfile = Some("uv.lock".into()); }
        } else if poetry_lock.is_file() {
            if scan.package_manager.is_none() { scan.package_manager = Some("poetry".into()); }
            if lockfile.is_none() { lockfile = Some("poetry.lock".into()); }
        } else if path.join("Pipfile.lock").is_file() || path.join("Pipfile").is_file() {
            if scan.package_manager.is_none() { scan.package_manager = Some("pipenv".into()); }
            if lockfile.is_none() && path.join("Pipfile.lock").is_file() { lockfile = Some("Pipfile.lock".into()); }
        } else if requirements.is_file() && scan.package_manager.is_none() {
            scan.package_manager = Some("pip".into());
        }

        if path.join("manage.py").is_file() {
            frameworks.insert("Django".into());
            scan.scripts.push(DetectedScript { name: "dev".into(), command: "python manage.py runserver".into(), source: "manage.py".into() });
            scan.scripts.push(DetectedScript { name: "test".into(), command: "python manage.py test".into(), source: "manage.py".into() });
            scan.scripts.push(DetectedScript { name: "migrate".into(), command: "python manage.py migrate".into(), source: "manage.py".into() });
            if scan.dev_command.is_none() { scan.dev_command = Some("python manage.py runserver".into()); }
            if scan.test_command.is_none() { scan.test_command = Some("python manage.py test".into()); }
            if scan.port.is_none() { scan.port = Some(8000); }
        } else if let Some(server) = python_server::detect(path, &frameworks) {
            let command = server.display(uv_lock.is_file());
            scan.scripts.push(DetectedScript { name: "dev".into(), command: command.clone(), source: server.source.clone() });
            if scan.dev_command.is_none() { scan.dev_command = Some(command); }
            if scan.port.is_none() { scan.port = Some(server.port); }
        } else if let Some(entrypoint) = python_entrypoint(path) {
            // Un script suelto tambien es un proyecto ejecutable, pero NO es un
            // servidor: se registra como tarea con su propio nombre, no como
            // `dev`. Asi el panel no le ofrece «arrancar el servidor de
            // desarrollo» ni le inventa un puerto.
            let command = format!("python {entrypoint}");
            scan.scripts.push(DetectedScript { name: entrypoint.clone(), command: command.clone(), source: entrypoint.clone() });
            if scan.dev_command.is_none() { scan.dev_command = Some(command); }
        }
    }

    // 3. Root Rust scan
    if path.join("Cargo.toml").is_file() {
        if !types.contains(&"Rust".to_string()) { types.push("Rust".to_string()); }
        manifests.push("Cargo.toml".to_string());
        if path.join("Cargo.lock").is_file() && lockfile.is_none() { lockfile = Some("Cargo.lock".into()); }
        frameworks.insert("Rust".to_string());
        if let Some(cargo_text) = read_manifest(&path.join("Cargo.toml")) {
            parse_cargo_dependencies(&cargo_text, &mut scan.dependencies, "Cargo.toml");
        }
    }

    // 4. Root Docker scan
    if path.join("Dockerfile").is_file() {
        manifests.push("Dockerfile".to_string());
        frameworks.insert("Docker".to_string());
    }
    if path.join("docker-compose.yml").is_file() || path.join("compose.yml").is_file() || path.join("docker-compose.yaml").is_file() {
        let dc_name = if path.join("docker-compose.yml").is_file() {
            "docker-compose.yml"
        } else if path.join("docker-compose.yaml").is_file() {
            "docker-compose.yaml"
        } else {
            "compose.yml"
        };
        manifests.push(dc_name.into());
        frameworks.insert("Docker Compose".to_string());
    }

    // 5. Root PHP scan
    if path.join("composer.json").is_file() {
        if !types.contains(&"PHP".to_string()) { types.push("PHP".to_string()); }
        manifests.push("composer.json".to_string());
        if path.join("artisan").is_file() { frameworks.insert("Laravel".to_string()); }
    }

    // 6. Subproject & Workspace discovery (apps/*, packages/*, services/*, frontend/, backend/, etc.)
    let subprojects = discover_subprojects(path);
    for (rel_dir, sub_path) in &subprojects {
        let sub_pkg = sub_path.join("package.json");
        if sub_pkg.is_file() {
            if !types.contains(&"Node.js".to_string()) { types.push("Node.js".to_string()); }
            let manifest_label = format!("{rel_dir}/package.json");
            if !manifests.contains(&manifest_label) { manifests.push(manifest_label.clone()); }
            if let Ok(package_json) = read_json(&sub_pkg) {
                if let Some(deps) = package_json.get("dependencies").and_then(|value| value.as_object()) {
                    for (name, val) in deps {
                        scan.dependencies.push(DeclaredDependency {
                            name: name.clone(),
                            version: val.as_str().map(str::to_string),
                            is_dev: false,
                            source: manifest_label.clone(),
                        });
                    }
                }
                if let Some(dev_deps) = package_json.get("devDependencies").and_then(|value| value.as_object()) {
                    for (name, val) in dev_deps {
                        scan.dependencies.push(DeclaredDependency {
                            name: name.clone(),
                            version: val.as_str().map(str::to_string),
                            is_dev: true,
                            source: manifest_label.clone(),
                        });
                    }
                }
                let dep_names = package_json
                    .get("dependencies")
                    .and_then(|v| v.as_object())
                    .into_iter()
                    .flat_map(|v| v.keys())
                    .chain(
                        package_json
                            .get("devDependencies")
                            .and_then(|v| v.as_object())
                            .into_iter()
                            .flat_map(|v| v.keys()),
                    )
                    .cloned()
                    .collect::<Vec<_>>();
                add_node_frameworks(&dep_names, &mut frameworks);
                if sub_path.join("nuxt.config.ts").is_file() || sub_path.join("nuxt.config.js").is_file() {
                    frameworks.insert("Nuxt".to_string());
                }
            }
        }

        let sub_pyproject = sub_path.join("pyproject.toml");
        if sub_pyproject.is_file() {
            if !types.contains(&"Python".to_string()) { types.push("Python".to_string()); }
            let manifest_label = format!("{rel_dir}/pyproject.toml");
            if !manifests.contains(&manifest_label) { manifests.push(manifest_label.clone()); }
            if let Ok(content) = fs::read_to_string(&sub_pyproject) {
                parse_pyproject_dependencies(&content, &mut scan.dependencies, &manifest_label);
                let content_lower = content.to_lowercase();
                for (needle, framework) in [("streamlit", "Streamlit"), ("fastapi", "FastAPI"), ("django", "Django"), ("flask", "Flask")] {
                    if content_lower.contains(needle) { frameworks.insert(framework.to_string()); }
                }
            }
        }

        let sub_req = sub_path.join("requirements.txt");
        if sub_req.is_file() {
            if !types.contains(&"Python".to_string()) { types.push("Python".to_string()); }
            let manifest_label = format!("{rel_dir}/requirements.txt");
            if !manifests.contains(&manifest_label) { manifests.push(manifest_label.clone()); }
            if let Ok(req_content) = fs::read_to_string(&sub_req) {
                for line in req_content.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('#') {
                        let (name, ver) = parse_python_requirement(trimmed);
                        scan.dependencies.push(DeclaredDependency {
                            name,
                            version: ver,
                            is_dev: false,
                            source: manifest_label.clone(),
                        });
                    }
                }
            }
        }

        let sub_cargo = sub_path.join("Cargo.toml");
        if sub_cargo.is_file() {
            if !types.contains(&"Rust".to_string()) { types.push("Rust".to_string()); }
            let manifest_label = format!("{rel_dir}/Cargo.toml");
            if !manifests.contains(&manifest_label) { manifests.push(manifest_label.clone()); }
            if let Ok(cargo_text) = fs::read_to_string(&sub_cargo) {
                parse_cargo_dependencies(&cargo_text, &mut scan.dependencies, &manifest_label);
            }
        }
    }

    // Deduplicate and sort dependencies
    scan.dependencies.sort_by(|left, right| {
        if left.is_dev == right.is_dev {
            left.name.to_lowercase().cmp(&right.name.to_lowercase())
        } else if !left.is_dev {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
    scan.dependencies.dedup_by(|a, b| a.name == b.name && a.source == b.source && a.is_dev == b.is_dev);

    scan.scripts.sort_by(|left, right| left.name.cmp(&right.name));
    scan.scripts.dedup_by(|a, b| a.name == b.name && a.command == b.command);

    scan.declared_dependencies = scan.dependencies.len();

    // Dónde están (o deberían estar) las dependencias instaladas. Se devuelve la
    // evidencia, no solo un sí/no: la interfaz necesita nombrar el directorio
    // que corresponde a ESTE proyecto, no una lista fija.
    let entorno = detect_dependency_environment(path, &types, &subprojects, scan.declared_dependencies);
    scan.installed_dependencies = entorno.instalado;
    scan.environment_dir = entorno.encontrado;
    scan.missing_environment = entorno.faltan;

    if types.is_empty() && has_loose_python_sources(path) {
        types.push("Python".to_string());
    }
    if has_notebook(path) {
        frameworks.insert("Jupyter".to_string());
    }
    let is_static_web = has_static_web_entrypoint(path);
    if is_static_web {
        frameworks.insert("HTML5".to_string());
        if has_file_with_extension(path, "js") {
            frameworks.insert("JavaScript".to_string());
        }
        if has_file_with_extension(path, "css") {
            frameworks.insert("CSS3".to_string());
        }
        if types.is_empty() {
            types.push("Web".to_string());
        }
    }

    scan.project_type = describe_project_type(&types, &frameworks);
    scan.frameworks = frameworks.into_iter().collect();
    scan.manifests = manifests;
    scan.lockfile = lockfile;

    // Un puerto fijado en la configuracion manda sobre el valor por omision del
    // framework: en un proyecto Tauri, por ejemplo, `vite.config.ts` fija el
    // puerto y suponer 5173 dejaba la ventana apuntando a un servidor que no
    // existe.
    if scan.port.is_none() { scan.port = detect_config_port(path); }

    if scan.port.is_none() {
        if scan.frameworks.iter().any(|f| f == "Next.js" || f == "Nuxt" || f == "Remix") {
            scan.port = Some(3000);
        } else if scan.frameworks.iter().any(|f| f == "Vite" || f == "Svelte" || f == "SvelteKit") {
            scan.port = Some(5173);
        } else if scan.frameworks.iter().any(|f| f == "Astro") {
            scan.port = Some(4321);
        } else if scan.frameworks.iter().any(|f| f == "Expo" || f == "React Native") {
            scan.port = Some(8081);
        } else if scan.frameworks.iter().any(|f| f == "Angular") {
            scan.port = Some(4200);
        } else if scan.frameworks.iter().any(|f| f == "Streamlit") {
            scan.port = Some(8501);
        } else if scan.frameworks.iter().any(|f| f == "Django" || f == "FastAPI" || f == "Uvicorn") {
            scan.port = Some(8000);
        } else if scan.frameworks.iter().any(|f| f == "Flask") {
            scan.port = Some(5000);
        } else if scan.frameworks.iter().any(|f| f == "HTML5") {
            scan.port = Some(5500);
        } else if scan.frameworks.iter().any(|f| f == "NestJS" || f == "Express" || f == "Fastify") {
            // Un backend Node declara su puerto en `.env`, no en el script. Sin
            // puerto la app no puede abrir su URL y, sobre todo, nunca lo ve
            // «en ejecución»: el estado real se deduce de quién escucha el
            // puerto. Solo se lee la clave del puerto de ese fichero.
            scan.port = env_file_port(path).or(Some(3000));
        }
    }

    scan.kind = derive_project_kind(path, &scan);

    // Un cuaderno se abre con Jupyter, y Jupyter si es un servidor: se registra
    // su tarea y su puerto solo cuando el proyecto es de esa naturaleza.
    if scan.kind == ProjectKind::Notebook {
        scan.scripts.push(DetectedScript { name: "notebook".into(), command: "jupyter lab".into(), source: "Jupyter".into() });
        if scan.dev_command.is_none() { scan.dev_command = Some("jupyter lab".into()); }
        if scan.port.is_none() { scan.port = Some(8888); }
    }

    // Una app web estática con index.html se sirve con el servidor HTTP de Python estándar
    if scan.kind == ProjectKind::Service && scan.dev_command.is_none() && is_static_web {
        let static_port = scan.port.unwrap_or(5500);
        let cmd = format!("python3 -m http.server {static_port}");
        scan.scripts.push(DetectedScript {
            name: "dev".into(),
            command: cmd.clone(),
            source: "Static Web".into(),
        });
        scan.dev_command = Some(cmd);
        scan.port = Some(static_port);
    }

    // Un script de una pasada no tiene URL local aunque el detector le haya
    // adivinado un puerto por el camino.
    if scan.kind == ProjectKind::Script || scan.kind == ProjectKind::Inert {
        scan.port = None;
    }

    if let Some(port) = scan.port { scan.local_url = Some(format!("http://localhost:{port}")); }
    Ok(scan)
}

/// Marcos que implican un servidor de larga duracion.
const SERVER_FRAMEWORKS: &[&str] = &[
    "Next.js", "Nuxt", "Remix", "Astro", "Vite", "Svelte", "SvelteKit", "Angular", "Expo",
    "React Native", "Django", "FastAPI", "Flask", "Streamlit", "NestJS", "Express", "Fastify",
    "Laravel", "Tauri", "HTML5",
];

/// Deduce como debe tratarse el proyecto. Es una derivacion de lo ya detectado,
/// no una deteccion nueva; el usuario puede corregirla y su eleccion manda.
pub fn derive_project_kind(path: &Path, scan: &ProjectScan) -> ProjectKind {
    let has_framework = |name: &str| scan.frameworks.iter().any(|framework| framework == name);
    let has_script = |name: &str| scan.scripts.iter().any(|script| script.name == name);

    // Un servidor se reconoce por su marco o por tener un script de arranque
    // propio: eso es lo que hace que «en ejecucion» y la URL signifiquen algo.
    if SERVER_FRAMEWORKS.iter().any(|framework| has_framework(framework))
        || DEV_SCRIPT_PREFERENCE.iter().any(|name| has_script(name))
    {
        return ProjectKind::Service;
    }

    // Los cuadernos van antes que el script suelto: un repo de analisis puede
    // tener ademas un `.py` de utilidades y lo que se quiere abrir es Jupyter.
    if has_framework("Jupyter") {
        return ProjectKind::Notebook;
    }

    if python_entrypoint(path).is_some() {
        return ProjectKind::Script;
    }

    // Queda lo que no se puede ejecutar desde la raiz: repos de documentacion y
    // monorepos cuyas apps viven en subcarpetas.
    ProjectKind::Inert
}

pub fn is_port_in_use(port: u16) -> bool {
    use std::net::{Ipv6Addr, SocketAddr, TcpListener};
    // Vite y Astro escuchan solo en `[::1]`: mirando únicamente IPv4 su puerto
    // parecía libre y el siguiente servidor acababa en otro sin que el panel lo
    // supiera. Un equipo sin IPv6 da otro error, que no cuenta como ocupado.
    if TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))).is_err_and(|error| error.kind() == std::io::ErrorKind::AddrInUse) {
        return true;
    }
    if TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).is_err() {
        return true;
    }
    if TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).is_err() {
        return true;
    }
    false
}

pub fn find_next_available_port(start_port: u16) -> u16 {
    for candidate in start_port..(start_port.saturating_add(100)) {
        if !is_port_in_use(candidate) {
            return candidate;
        }
    }
    start_port
}

/// Cómo pedirle otro puerto a un comando ya construido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortRequest {
    /// `--port N` (o la opción que toque) al final.
    Flag(&'static str),
    /// El número suelto al final, como en `manage.py runserver 8001`.
    Positional,
    /// El último argumento ya es el puerto: se sustituye.
    ReplaceLast,
    /// Solo las variables de entorno.
    Environment,
    /// No se toca nada: el servidor busca él mismo un puerto libre.
    Untouched,
}

/// Lanzadores que reparten el trabajo entre otros comandos. Un `--port` al final
/// no llega al servidor: `turbo run dev --port 3001` termina con error.
const DELEGATING_RUNNERS: &[&str] = &["turbo", "nx", "lerna", "concurrently", "npm-run-all", "run-p", "run-s", "moon", "wireit"];

/// Lo que hay escrito en `package.json`, no el `pnpm run dev` que lo lanza.
fn node_script_body(root: &Path, name: &str) -> String {
    read_json(&root.join("package.json"))
        .ok()
        .and_then(|package| package.get("scripts")?.get(name)?.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn port_request_for_node(script: &str) -> PortRequest {
    let delegates = script
        .split_whitespace()
        .map(|word| word.rsplit('/').next().unwrap_or(word))
        .any(|word| DELEGATING_RUNNERS.contains(&word));
    if delegates { PortRequest::Untouched } else { PortRequest::Flag("--port") }
}

fn request_port(mut spec: CommandSpec, port: u16, how: PortRequest) -> CommandSpec {
    if how == PortRequest::Untouched {
        return spec;
    }
    let port = port.to_string();
    for name in ["PORT", "VITE_PORT", "NEXT_PUBLIC_PORT"] {
        spec.env.insert(name.into(), port.clone());
    }
    match how {
        PortRequest::Flag(flag) => {
            // npm se queda con las opciones que no vayan detrás de `--`.
            if spec.program == "npm" { spec.args.push("--".into()); }
            if flag == "--server.port" { spec.env.insert("STREAMLIT_SERVER_PORT".into(), port.clone()); }
            spec.args.extend([flag.to_string(), port]);
        }
        PortRequest::Positional => spec.args.push(port),
        PortRequest::ReplaceLast => {
            if let Some(last) = spec.args.last_mut() { *last = port; }
        }
        PortRequest::Environment | PortRequest::Untouched => {}
    }
    spec.display = displayed(&spec);
    spec
}

/// Crea el entorno virtual del proyecto si aún no existe, y devuelve su
/// intérprete.
///
/// Sin esto, «Instalar dependencias» ejecutaba `python3 -m pip install` con el
/// intérprete del sistema: en macOS falla con «externally-managed-environment»,
/// y donde no falla ensucia el Python global con las dependencias del proyecto.
pub fn ensure_python_environment(root: &Path) -> Result<String, String> {
    let existente = find_python_executable(root);
    if existente != "python3" {
        return Ok(existente);
    }

    let salida = Command::new("python3")
        .args(["-m", "venv", ".venv"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("No se pudo crear el entorno virtual: {error}"))?;
    if !salida.status.success() {
        return Err(format!(
            "No se pudo crear el entorno virtual con «python3 -m venv .venv»:\n{}",
            String::from_utf8_lossy(&salida.stderr).trim()
        ));
    }

    let creado = find_python_executable(root);
    if creado == "python3" {
        return Err("El entorno virtual se creó pero no se encontró su intérprete en «.venv/bin/python».".into());
    }
    Ok(creado)
}

pub fn find_python_executable(path: &Path) -> String {
    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            if let Ok(file_type) = entry.file_type() {
                if file_type.is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if (name.starts_with(".venv") || name.starts_with("venv") || name == "env") && entry.path().join("bin/python").is_file() {
                        let py_bin = entry.path().join("bin/python");
                        let site_packages_count = entry.path().join("lib")
                            .read_dir()
                            .ok()
                            .into_iter()
                            .flat_map(|dirs| dirs.flatten())
                            .filter_map(|py_dir| py_dir.path().join("site-packages").read_dir().ok())
                            .flat_map(|sp| sp.flatten())
                            .count();
                        candidates.push((site_packages_count, py_bin.to_string_lossy().to_string()));
                    }
                }
            }
        }
    }
    if let Some((_, best_bin)) = candidates.into_iter().max_by_key(|(count, _)| *count) {
        return best_bin;
    }
    "python3".into()
}

/// Etiqueta legible del proyecto. Antes se unían los lenguajes detectados con
/// « + » («Node.js + Python + Rust»), que además de feo describía la fontanería
/// en vez del proyecto. Se elige el marco más específico y, si no hay ninguno,
/// se cae al lenguaje principal.
fn describe_project_type(types: &[String], frameworks: &BTreeSet<String>) -> String {
    if types.is_empty() {
        return "Desconocido".into();
    }
    let has = |name: &str| frameworks.contains(name);

    // Tauri es JavaScript + Rust por definición y suele traer un workspace: que
    // haya dos lenguajes no lo convierte en un monorepo, así que gana al resto.
    if has("Tauri") {
        return "Tauri Desktop App".into();
    }

    // Un repositorio con varios lenguajes y marcadores de workspace se describe
    // por lo que es; el detalle vive en la lista de frameworks.
    if has("Monorepo") && types.len() > 1 {
        return "Monorepo".into();
    }

    // De lo más específico a lo más genérico.
    let framework_label = if has("Expo") {
        Some("Expo App")
    } else if has("React Native") {
        Some("React Native App")
    } else if has("Next.js") {
        Some("Next.js App")
    } else if has("Nuxt") {
        Some("Nuxt App")
    } else if has("Astro") {
        Some("Astro Site")
    } else if has("SvelteKit") {
        Some("SvelteKit App")
    } else if has("Remix") {
        Some("Remix App")
    } else if has("Angular") {
        Some("Angular App")
    } else if has("NestJS") {
        Some("NestJS Backend")
    } else if has("Django") {
        Some("Django App")
    } else if has("Streamlit") {
        Some("Streamlit App")
    } else if has("FastAPI") {
        Some("FastAPI Backend")
    } else if has("Flask") {
        Some("Flask Backend")
    } else if has("Laravel") {
        Some("Laravel App")
    } else if has("Express") || has("Fastify") {
        Some("Node.js Backend")
    } else if has("React") {
        Some("React App")
    } else if has("Vue") {
        Some("Vue App")
    } else if has("Svelte") {
        Some("Svelte App")
    } else if has("Vite") {
        Some("Vite App")
    } else if has("Jupyter") {
        Some("Jupyter Notebooks")
    } else if has("HTML5") {
        Some("Sitio Web Estático")
    } else {
        None
    };
    if let Some(label) = framework_label {
        return label.to_string();
    }

    if has("Monorepo") {
        return "Monorepo".into();
    }
    types.first().cloned().unwrap_or_else(|| "Desconocido".into())
}

/// Detecta un entorno virtual usable en la raíz del proyecto (`.venv`, `venv312`,
/// `env`…), exigiendo que contenga un intérprete real y no sólo la carpeta.
fn has_virtualenv(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else { return false };
    entries.flatten().any(|entry| {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            return false;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        (name.starts_with(".venv") || name.starts_with("venv") || name == "env")
            && entry.path().join("bin/python").is_file()
    })
}

/// Fuentes Python sueltas en la raíz (`.py` o notebooks) sin ningún manifiesto
/// que las declare: talleres, análisis y trabajos de clase suelen ser así.
fn has_loose_python_sources(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else { return false };
    entries.flatten().any(|entry| {
        entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "py" || extension == "ipynb")
    })
}

/// Un cuaderno de Jupyter en la raíz del proyecto.
fn has_notebook(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else { return false };
    entries.flatten().any(|entry| {
        entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry.path().extension().is_some_and(|extension| extension == "ipynb")
    })
}

/// Comprueba si existe un punto de entrada web estático (`index.html` o `index.htm`) en la raíz del proyecto.
fn has_static_web_entrypoint(path: &Path) -> bool {
    path.join("index.html").is_file() || path.join("index.htm").is_file()
}

/// Comprueba si el proyecto contiene archivos con cierta extensión (.js, .css, etc.) en la raíz o en subdirectorios inmediatos.
fn has_file_with_extension(path: &Path, target_ext: &str) -> bool {
    let Ok(entries) = fs::read_dir(path) else { return false };
    entries.flatten().any(|entry| {
        let is_target_file = entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(target_ext));
        if is_target_file {
            return true;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let dir_name = entry.file_name();
            let dir_str = dir_name.to_string_lossy();
            if !dir_str.starts_with('.') && dir_str != "node_modules" && dir_str != "dist" && dir_str != "build" && dir_str != "target" {
                if let Ok(sub_entries) = fs::read_dir(entry.path()) {
                    return sub_entries.flatten().any(|sub| {
                        sub.file_type().is_ok_and(|kind| kind.is_file())
                            && sub.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case(target_ext))
                    });
                }
            }
        }
        false
    })
}

/// Nombres de entorno por pila, en orden de preferencia.
const ENTORNOS_PYTHON: [&str; 6] = [".venv", ".venv312", ".venv311", ".venv310", "venv", "env"];

struct EntornoDependencias {
    instalado: bool,
    encontrado: Option<String>,
    faltan: Vec<String>,
}

/// Busca el directorio de dependencias de cada pila presente en el proyecto.
///
/// Devuelve TAMBIEN qué se buscó y no estaba: sin ese dato la interfaz solo
/// podía enseñar un mensaje fijo que hablaba de `node_modules` y `.venv` aunque
/// el proyecto fuera de Rust o de PHP.
fn detect_dependency_environment(
    path: &Path,
    types: &[String],
    subprojects: &[(String, PathBuf)],
    declared: usize,
) -> EntornoDependencias {
    if declared == 0 {
        // Nada declarado: no hay entorno que buscar ni que echar en falta.
        return EntornoDependencias { instalado: true, encontrado: None, faltan: Vec::new() };
    }

    let mut encontrado = None;
    let mut faltan = Vec::new();
    let mut instalado = true;

    let en_alguna_parte = |nombre: &str| -> bool {
        path.join(nombre).is_dir() || subprojects.iter().any(|(_, sub)| sub.join(nombre).is_dir())
    };
    let archivo_en_alguna_parte = |nombre: &str| -> bool {
        path.join(nombre).is_file() || subprojects.iter().any(|(_, sub)| sub.join(nombre).is_file())
    };

    if types.iter().any(|t| t == "Node.js") {
        if en_alguna_parte("node_modules") {
            encontrado.get_or_insert_with(|| "node_modules".to_string());
        } else {
            instalado = false;
            faltan.push("node_modules".to_string());
        }
    }

    if types.iter().any(|t| t == "Python") {
        match ENTORNOS_PYTHON.iter().find(|nombre| en_alguna_parte(nombre)) {
            Some(nombre) => {
                encontrado.get_or_insert_with(|| (*nombre).to_string());
            }
            None if find_python_executable(path) != "python3" => {
                encontrado.get_or_insert_with(|| "entorno virtual".to_string());
            }
            None => {
                instalado = false;
                faltan.push(".venv".to_string());
            }
        }
    }

    if types.iter().any(|t| t == "PHP") {
        if en_alguna_parte("vendor") {
            encontrado.get_or_insert_with(|| "vendor".to_string());
        } else {
            instalado = false;
            faltan.push("vendor".to_string());
        }
    }

    if types.iter().any(|t| t == "Rust") {
        // Cargo guarda las dependencias en su caché global, no en el proyecto:
        // con el lockfile ya está resuelto, y `target` solo aparece al compilar.
        //
        // Se busca también en los subproyectos: en una app de Tauri el manifiesto
        // de Rust vive en `src-tauri/`, y mirar solo la raíz daba un «Falta
        // Cargo.lock» en un proyecto que lo tiene.
        if en_alguna_parte("target") {
            encontrado.get_or_insert_with(|| "target".to_string());
        } else if !archivo_en_alguna_parte("Cargo.lock") {
            instalado = false;
            faltan.push("Cargo.lock".to_string());
        }
    }

    EntornoDependencias { instalado, encontrado, faltan }
}

/// Punto de entrada de un proyecto Python sin framework, por convencion.
fn python_entrypoint(root: &Path) -> Option<String> {
    ["main.py", "app.py"]
        .iter()
        .find(|name| root.join(name).is_file())
        .map(|name| (*name).to_string())
}

fn python_server(root: &Path, scan: &ProjectScan) -> Option<python_server::PythonServer> {
    python_server::detect(root, &scan.frameworks.iter().cloned().collect())
}

/// Un comando de `[project.scripts]`: el instalado en el entorno del proyecto y,
/// si no está, el gestor que sabe instalarlo.
fn console_script_spec(root: &Path, scan: &ProjectScan, py_bin: &str, name: &str) -> CommandSpec {
    let installed = Path::new(py_bin).with_file_name(name);
    if py_bin != "python3" && installed.is_file() {
        return spec(&installed.to_string_lossy(), &[]);
    }
    if root.join("uv.lock").is_file() {
        return spec("uv", &["run", name]);
    }
    match scan.package_manager.as_deref() {
        Some(manager @ ("uv" | "poetry" | "pipenv")) => spec(manager, &["run", name]),
        _ => spec(name, &[]),
    }
}

fn python_script_to_spec(root: &Path, scan: &ProjectScan, script_name: &str) -> Result<CommandSpec, String> {
    let py_bin = find_python_executable(root);
    let is_uv = (scan.package_manager.as_deref() == Some("uv") || root.join("uv.lock").is_file()) && py_bin == "python3";
    let mut command_spec = match script_name {
        "notebook" => {
            if is_uv {
                spec("uv", &["run", "jupyter", "lab"])
            } else {
                spec(&py_bin, &["-m", "jupyter", "lab"])
            }
        }
        "dev" => {
            if root.join("manage.py").is_file() {
                if is_uv {
                    spec("uv", &["run", "python", "manage.py", "runserver"])
                } else {
                    spec(&py_bin, &["manage.py", "runserver"])
                }
            } else if let Some(server) = python_server(root, scan) {
                let mut built = match &server.launcher {
                    Launcher::Module(args) if is_uv => spec_from("uv", std::iter::once("run").chain(args.iter().map(String::as_str))),
                    Launcher::Module(args) => spec_from(&py_bin, std::iter::once("-m").chain(args.iter().map(String::as_str))),
                    Launcher::File(file) if is_uv => spec("uv", &["run", "python", file]),
                    Launcher::File(file) => spec(&py_bin, &[file]),
                    Launcher::Console(name) => console_script_spec(root, scan, &py_bin, name),
                };
                if server.port_flag == Some("--server.port") {
                    built.args.extend(["--server.headless=true".to_string(), "--browser.gatherUsageStats=false".to_string()]);
                    built.display = displayed(&built);
                    built.env.insert("STREAMLIT_SERVER_HEADLESS".into(), "true".into());
                    built.env.insert("STREAMLIT_BROWSER_GATHER_USAGE_STATS".into(), "false".into());
                }
                built
            } else {
                // `main.py` no siempre existe: hay proyectos que arrancan por
                // `app.py`, y lanzar un fichero inexistente fallaba en el acto.
                let entrypoint = python_entrypoint(root).unwrap_or_else(|| "main.py".into());
                if is_uv {
                    spec("uv", &["run", "python", &entrypoint])
                } else {
                    spec(&py_bin, &[&entrypoint])
                }
            }
        }
        "test" => {
            if scan.frameworks.iter().any(|f| f == "Django") {
                if is_uv {
                    spec("uv", &["run", "python", "manage.py", "test"])
                } else {
                    spec(&py_bin, &["manage.py", "test"])
                }
            } else if is_uv {
                spec("uv", &["run", "pytest"])
            } else {
                spec(&py_bin, &["-m", "pytest"])
            }
        }
        "migrate" => {
            if is_uv {
                spec("uv", &["run", "python", "manage.py", "migrate"])
            } else {
                spec(&py_bin, &["manage.py", "migrate"])
            }
        }
        _ => {
            if is_uv {
                spec("uv", &["run", "python", script_name])
            } else {
                spec(&py_bin, &[script_name])
            }
        }
    };
    command_spec.env.insert("PYTHONUNBUFFERED".into(), "1".into());
    Ok(command_spec)
}

/// Puerto que realmente debe usar un servidor de desarrollo: el declarado, o el
/// siguiente libre si el declarado ya está ocupado. Se resuelve una sola vez por
/// arranque para que el comando lanzado y el puerto persistido no discrepen.
pub fn resolve_dev_port(scan: &ProjectScan) -> Option<u16> {
    let port = scan.port?;
    if is_port_in_use(port) {
        Some(find_next_available_port(port))
    } else {
        Some(port)
    }
}

pub fn command_for_action(root: &Path, scan: &ProjectScan, action: &str, requested_script: Option<&str>) -> Result<CommandSpec, String> {
    command_for_action_on_port(root, scan, action, requested_script, None)
}

/// Igual que `command_for_action`, pero con el puerto ya resuelto por quien
/// llama. Evita que el puerto se calcule dos veces (una para el registro y otra
/// para el comando) y termine aplicándose en ninguna de las dos.
pub fn command_for_action_on_port(
    root: &Path,
    scan: &ProjectScan,
    action: &str,
    requested_script: Option<&str>,
    desired_port: Option<u16>,
) -> Result<CommandSpec, String> {
    if action == "install" {
        return install_command(root, scan);
    }
    let script = match action {
        "dev" => DEV_SCRIPT_PREFERENCE.iter().find_map(|candidate| scan.scripts.iter().find(|script| script.name == *candidate)),
        "notebook" => scan.scripts.iter().find(|script| script.name == "notebook"),
        "build" | "test" | "lint" | "format" | "typecheck" => scan.scripts.iter().find(|script| script.name == action),
        "script" => requested_script.and_then(|name| scan.scripts.iter().find(|script| script.name == name)),
        _ => return Err("Acción no admitida. Solo se ejecutan scripts detectados o instalaciones del gestor detectado.".into()),
    }
    .ok_or_else(|| format!("No se detectó un script ejecutable para «{action}»."))?;
    
    let is_node_script = script.source == "package.json";
    let (base_spec, port_request) = if script.source == "moon.yml" || script.command.starts_with("moon ") {
        let parts: Vec<&str> = script.command.split_whitespace().collect();
        let built = if parts.is_empty() { spec("moon", &[&script.name]) } else { spec(parts[0], &parts[1..]) };
        (built, PortRequest::Untouched)
    } else if script.source == "Static Web" || script.command.starts_with("python3 -m http.server") {
        let port_str = desired_port.or(scan.port).unwrap_or(5500).to_string();
        (spec("python3", &["-m", "http.server", &port_str]), PortRequest::ReplaceLast)
    } else if is_node_script {
        (script_to_spec(scan.package_manager.as_deref(), &script.name)?, port_request_for_node(&node_script_body(root, &script.name)))
    } else {
        // Un repositorio con `package.json` y servidor Python tiene los dos
        // tipos de script: decide de dónde salió este, no el gestor del repo.
        let request = if root.join("manage.py").is_file() {
            PortRequest::Positional
        } else {
            python_server(root, scan).and_then(|server| server.port_flag).map_or(PortRequest::Environment, PortRequest::Flag)
        };
        (python_script_to_spec(root, scan, &script.name)?, request)
    };

    if action == "dev" {
        if let Some(port) = desired_port.or_else(|| resolve_dev_port(scan)).filter(|port| Some(*port) != scan.port) {
            return Ok(request_port(base_spec, port, port_request));
        }
    }
    Ok(base_spec)
}

fn install_command(root: &Path, scan: &ProjectScan) -> Result<CommandSpec, String> {
    let effective_manager = scan.package_manager.as_deref().or_else(|| {
        if root.join("package.json").is_file() {
            Some("npm")
        } else if root.join("requirements.txt").is_file() || root.join("pyproject.toml").is_file() {
            Some("pip")
        } else {
            None
        }
    });

    match effective_manager {
        Some("pnpm") => Ok(spec("pnpm", &["install"])),
        Some("npm") => Ok(spec("npm", &["install"])),
        Some("yarn") => Ok(spec("yarn", &["install"])),
        Some("bun") => Ok(spec("bun", &["install"])),
        Some("uv") => Ok(spec("uv", &["sync"])),
        Some("poetry") => Ok(spec("poetry", &["install"])),
        Some("pipenv") => Ok(spec("pipenv", &["install", "--dev"])),
        // Instalar con el `python3` del sistema deja las dependencias fuera del
        // entorno virtual del proyecto (y en macOS falla por
        // «externally-managed-environment»): se usa el intérprete detectado.
        Some("pip") => {
            let python = ensure_python_environment(root)?;
            Ok(spec(&python, &["-m", "pip", "install", "-r", "requirements.txt"]))
        }
        _ => Err("No se detectó un gestor de dependencias con un comando de instalación seguro.".into()),
    }
}

fn script_to_spec(manager: Option<&str>, script: &str) -> Result<CommandSpec, String> {
    match manager {
        Some("pnpm") => Ok(spec("pnpm", &["run", script])),
        Some("npm") => Ok(spec("npm", &["run", script])),
        Some("yarn") => Ok(spec("yarn", &[script])),
        Some("bun") => Ok(spec("bun", &["run", script])),
        _ => Err("El proyecto no tiene un gestor Node compatible para ejecutar este script.".into()),
    }
}

fn spec(program: &str, args: &[&str]) -> CommandSpec {
    spec_from(program, args.iter().copied())
}

fn spec_from<'a>(program: &str, args: impl Iterator<Item = &'a str>) -> CommandSpec {
    let mut built = CommandSpec {
        program: program.into(),
        args: args.map(str::to_string).collect(),
        env: std::collections::HashMap::new(),
        display: String::new(),
    };
    built.display = displayed(&built);
    built
}

fn displayed(spec: &CommandSpec) -> String {
    std::iter::once(&spec.program).chain(&spec.args).cloned().collect::<Vec<_>>().join(" ")
}

fn detect_node_manager(path: &Path) -> Option<String> {
    [("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn"), ("package-lock.json", "npm"), ("bun.lock", "bun"), ("bun.lockb", "bun")]
        .iter()
        .find(|(lockfile, _)| path.join(lockfile).is_file())
        .map(|(_, manager)| (*manager).to_string())
        .or(Some("npm".into()))
}

fn lockfile_name(manager: &str) -> Option<&'static str> {
    match manager {
        "pnpm" => Some("pnpm-lock.yaml"),
        "yarn" => Some("yarn.lock"),
        "npm" => Some("package-lock.json"),
        "bun" => Some("bun.lock"),
        _ => None,
    }
}

fn command_for_node_script(manager: Option<&str>, name: &str) -> Option<(String, String)> {
    script_to_spec(manager, name).ok().map(|spec| (name.to_string(), spec.display))
}

fn script_command(scripts: &[DetectedScript], choices: &[&str]) -> Option<String> {
    choices.iter().find_map(|choice| scripts.iter().find(|script| script.name == *choice).map(|script| script.command.clone()))
}

fn add_node_frameworks(dependencies: &[String], frameworks: &mut BTreeSet<String>) {
    for (dependency, framework) in [
        ("astro", "Astro"),
        ("react", "React"),
        ("next", "Next.js"),
        ("nuxt", "Nuxt"),
        ("@nuxt/eslint", "Nuxt"),
        ("vite", "Vite"),
        ("@angular/core", "Angular"),
        ("vue", "Vue"),
        ("svelte", "Svelte"),
        ("tailwindcss", "Tailwind CSS"),
        ("@tailwindcss/vite", "Tailwind CSS"),
        ("three", "Three.js"),
        ("fastify", "Fastify"),
        ("express", "Express"),
        ("nestjs", "NestJS"),
        ("expo", "Expo"),
        ("react-native", "React Native"),
        ("remix", "Remix"),
        ("@remix-run/react", "Remix"),
        ("@sveltejs/kit", "SvelteKit"),
    ] {
        if dependencies.iter().any(|name| dependency_matches(name, dependency)) {
            frameworks.insert(framework.into());
        }
    }
}

/// Coincidencia por nombre exacto, sufijo de paquete (`expo-router`) o ámbito
/// (`@nuxt/kit`). Una comparación por subcadena marcaba `vitest` como Vite y
/// `preact` como React, y con ello el proyecto heredaba un puerto equivocado.
fn dependency_matches(name: &str, dependency: &str) -> bool {
    name == dependency
        || name.starts_with(&format!("{dependency}-"))
        || name.starts_with(&format!("{dependency}/"))
        || name.starts_with(&format!("@{dependency}/"))
}

/// Puerto declarado en un fichero de entorno. Se leen unicamente las claves
/// `PORT` y `APP_PORT`; el resto del contenido se ignora.
fn env_file_port(root: &Path) -> Option<u16> {
    for name in [".env", ".env.local", ".env.development"] {
        let candidate = root.join(name);
        if !candidate.is_file() { continue; }
        let Ok(content) = fs::read_to_string(&candidate) else { continue };
        for line in content.lines() {
            let line = line.trim();
            if line.starts_with('#') { continue; }
            let Some((key, value)) = line.split_once('=') else { continue };
            if !matches!(key.trim(), "PORT" | "APP_PORT") { continue; }
            let value = value.trim().trim_matches('"').trim_matches('\'');
            if let Ok(port) = value.parse::<u16>() {
                if port > 0 { return Some(port); }
            }
        }
    }
    None
}

/// Puerto declarado en la configuracion del bundler. Se toma la primera
/// aparicion de `port:`, que es la del servidor: las siguientes suelen ser
/// secundarias (por ejemplo el `hmr.port` de Vite).
fn detect_config_port(root: &Path) -> Option<u16> {
    const CONFIGS: &[&str] = &[
        "vite.config.ts", "vite.config.js", "vite.config.mjs", "vite.config.mts", "vite.config.cjs",
        "astro.config.ts", "astro.config.js", "astro.config.mjs",
        "svelte.config.js", "nuxt.config.ts", "nuxt.config.js",
    ];
    for name in CONFIGS {
        let candidate = root.join(name);
        if !candidate.is_file() { continue; }
        let Ok(content) = fs::read_to_string(&candidate) else { continue };
        if let Some(port) = first_declared_port(&content) { return Some(port); }
    }
    None
}

fn first_declared_port(content: &str) -> Option<u16> {
    let mut rest = content;
    while let Some(index) = rest.find("port") {
        let after = &rest[index + "port".len()..];
        let trimmed = after.trim_start();
        if let Some(value) = trimmed.strip_prefix(':') {
            let digits = value.trim_start().chars().take_while(char::is_ascii_digit).collect::<String>();
            if let Ok(port) = digits.parse::<u16>() {
                if port > 0 { return Some(port); }
            }
        }
        rest = &rest[index + "port".len()..];
    }
    None
}

fn detect_port(input: &str) -> Option<u16> {
    let tokens = input.split_whitespace().collect::<Vec<_>>();
    for (index, token) in tokens.iter().enumerate() {
        if (*token == "--port" || *token == "-p") && tokens.get(index + 1).is_some_and(|candidate| candidate.parse::<u16>().is_ok()) {
            return tokens[index + 1].parse().ok();
        }
        if let Some(value) = token.strip_prefix("--port=") {
            if let Ok(port) = value.parse() { return Some(port); }
        }
    }
    None
}

/// Lee un manifiesto sin importar cómo lo guardó el editor.
///
/// `fs::read_to_string` falla con UTF-16 y devuelve `Err`, que en varios sitios
/// se ignoraba en silencio: un `requirements.txt` guardado desde PowerShell
/// —UTF-16 con BOM— dejaba el proyecto con CERO dependencias detectadas sin que
/// nada lo dijera.
pub fn read_manifest(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    Some(decode_manifest(&bytes))
}

fn decode_manifest(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, resto @ ..] => decode_utf16(resto, u16::from_le_bytes),
        [0xFE, 0xFF, resto @ ..] => decode_utf16(resto, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, resto @ ..] => String::from_utf8_lossy(resto).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn decode_utf16(bytes: &[u8], convertir: fn([u8; 2]) -> u16) -> String {
    let unidades: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|par| convertir([par[0], par[1]]))
        .collect();
    String::from_utf16_lossy(&unidades)
}

fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let content = read_manifest(path).ok_or_else(|| format!("No se pudo leer {}", path.display()))?;
    serde_json::from_str(&content).map_err(|error| format!("package.json no contiene JSON válido: {error}"))
}

fn parse_python_requirement(line: &str) -> (String, Option<String>) {
    // `requests==2.32  # para la API` y `foo==1.0; python_version < "3.11"`:
    // ni el comentario ni el marcador de entorno son parte de la versión.
    let line = line.split('#').next().unwrap_or(line);
    let line = line.split(';').next().unwrap_or(line).trim();
    let delimiters = ["==", ">=", "<=", "~=", "!=", ">", "<"];
    for delim in delimiters {
        if let Some((pkg, ver)) = line.split_once(delim) {
            return (pkg.trim().to_string(), Some(format!("{delim}{}", ver.trim())));
        }
    }
    (line.trim().to_string(), None)
}

fn parse_pyproject_dependencies(content: &str, dependencies: &mut Vec<DeclaredDependency>, source: &str) {
    if let Ok(toml_val) = content.parse::<toml::Value>() {
        if let Some(deps) = toml_val.get("project").and_then(|p| p.get("dependencies")).and_then(|d| d.as_array()) {
            for item in deps {
                if let Some(s) = item.as_str() {
                    let (name, ver) = parse_python_requirement(s);
                    dependencies.push(DeclaredDependency {
                        name,
                        version: ver,
                        is_dev: false,
                        source: source.into(),
                    });
                }
            }
        }
        if let Some(opt_deps) = toml_val.get("project").and_then(|p| p.get("optional-dependencies")).and_then(|d| d.as_table()) {
            for (_group, list) in opt_deps {
                if let Some(arr) = list.as_array() {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            let (name, ver) = parse_python_requirement(s);
                            dependencies.push(DeclaredDependency {
                                name,
                                version: ver,
                                is_dev: true,
                                source: source.into(),
                            });
                        }
                    }
                }
            }
        }
        if let Some(poetry_deps) = toml_val.get("tool").and_then(|t| t.get("poetry")).and_then(|p| p.get("dependencies")).and_then(|d| d.as_table()) {
            for (name, ver_val) in poetry_deps {
                if name == "python" { continue; }
                let ver = ver_val.as_str().map(str::to_string);
                dependencies.push(DeclaredDependency {
                    name: name.clone(),
                    version: ver,
                    is_dev: false,
                    source: source.into(),
                });
            }
        }
    }
}

fn parse_cargo_dependencies(content: &str, dependencies: &mut Vec<DeclaredDependency>, source: &str) {
    let mut in_deps = false;
    let mut is_dev = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = trimmed.trim_matches(|c| c == '[' || c == ']').trim();
            if section == "dependencies" {
                in_deps = true;
                is_dev = false;
            } else if section == "dev-dependencies" {
                in_deps = true;
                is_dev = true;
            } else {
                in_deps = false;
            }
            continue;
        }
        if in_deps && !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some((pkg, rest)) = trimmed.split_once('=') {
                let pkg_name = pkg.trim().to_string();
                let ver = rest.trim().trim_matches('"').trim_matches('\'').to_string();
                dependencies.push(DeclaredDependency {
                    name: pkg_name,
                    version: if ver.is_empty() || ver.starts_with('{') { None } else { Some(ver) },
                    is_dev,
                    source: source.into(),
                });
            }
        }
    }
}

fn discover_subprojects(path: &Path) -> Vec<(String, PathBuf)> {
    let mut results = Vec::new();
    let ignored_names = [
        ".git", ".venv", ".venv312", ".venv311", ".venv310", ".moon", ".vscode", "node_modules", "target", "dist", "build", ".turbo", ".output", "vendor", ".idea"
    ];

    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let file_type = entry.file_type();
            if file_type.is_ok_and(|ft| ft.is_dir()) {
                let dir_name = entry.file_name().to_string_lossy().to_string();
                if ignored_names.contains(&dir_name.as_str()) || dir_name.starts_with('.') {
                    continue;
                }
                let sub_path = entry.path();
                
                if ["apps", "packages", "services", "modules", "crates"].contains(&dir_name.as_str()) {
                    if let Ok(sub_entries) = fs::read_dir(&sub_path) {
                        for sub_entry in sub_entries.flatten() {
                            if sub_entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                                let child_name = sub_entry.file_name().to_string_lossy().to_string();
                                if ignored_names.contains(&child_name.as_str()) || child_name.starts_with('.') {
                                    continue;
                                }
                                let child_path = sub_entry.path();
                                let rel = format!("{dir_name}/{child_name}");
                                results.push((rel, child_path));
                            }
                        }
                    }
                } else {
                    results.push((dir_name, sub_path));
                }
            }
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn detects_node_stack_and_uses_lockfile_manager() {
        let directory = tempdir().expect("tempdir");
        fs::write(directory.path().join("package.json"), r#"{"scripts":{"dev":"vite --port 5174","test":"vitest run"},"dependencies":{"react":"19","vite":"7"}}"#).expect("package");
        fs::write(directory.path().join("pnpm-lock.yaml"), "lockfileVersion: '9.0'").expect("lock");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.package_manager.as_deref(), Some("pnpm"));
        assert!(scan.frameworks.contains(&"React".to_string()));
        assert!(scan.frameworks.contains(&"Vite".to_string()));
        assert_eq!(scan.port, Some(5174));
        assert_eq!(scan.dev_command.as_deref(), Some("pnpm run dev"));
    }

    /// Regresión: en un backend NestJS `start` es `nest start` (una sola pasada)
    /// y `start:dev` es `nest start --watch`. La lista de preferencia ponía
    /// `start` antes, así que el botón de arranque levantaba el servidor sin
    /// recarga en caliente.
    #[test]
    fn prefers_the_watch_script_of_a_nest_backend() {
        let directory = tempdir().expect("tempdir");
        fs::write(
            directory.path().join("package.json"),
            r#"{"scripts":{"build":"nest build","start":"nest start","start:dev":"nest start --watch","test":"jest"},"dependencies":{"@nestjs/core":"11"}}"#,
        ).expect("package");
        fs::write(directory.path().join("package-lock.json"), "{}").expect("lock");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.dev_command.as_deref(), Some("npm run start:dev"));
        let command = command_for_action(directory.path(), &scan, "dev", None).expect("command");
        assert_eq!(command.display, "npm run start:dev");
    }

    /// Un backend Node declara su puerto en `.env`. Sin puerto la app no puede
    /// abrir su URL ni deducir que está en ejecución, porque el estado real se
    /// resuelve mirando quién escucha ese puerto.
    #[test]
    fn takes_the_port_of_a_node_backend_from_its_env_file() {
        let directory = tempdir().expect("tempdir");
        fs::write(
            directory.path().join("package.json"),
            r#"{"scripts":{"start":"nest start","start:dev":"nest start --watch"},"dependencies":{"@nestjs/core":"11"}}"#,
        ).expect("package");
        fs::write(directory.path().join(".env"), "DATABASE_URL=postgres://x\nPORT=3001\n").expect("env");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.port, Some(3001));

        // Sin fichero de entorno queda el puerto convencional del framework.
        fs::remove_file(directory.path().join(".env")).expect("rm env");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.port, Some(3000));
    }

    /// Regresión: el puerto se buscaba en el texto de TODOS los scripts, así que
    /// un `storybook dev -p 6006` le robaba el puerto a un `next dev` que no
    /// declara ninguno. La app abría la URL equivocada y arrancaba el servidor
    /// en el puerto de Storybook.
    #[test]
    fn ignores_the_port_of_scripts_that_are_not_the_dev_server() {
        let directory = tempdir().expect("tempdir");
        fs::write(
            directory.path().join("package.json"),
            r#"{"scripts":{"dev":"next dev --turbopack","build":"next build","storybook":"storybook dev -p 6006"},"dependencies":{"next":"15"}}"#,
        ).expect("package");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.port, Some(3000), "debe caer al puerto de Next, no al de Storybook");
        assert_eq!(scan.local_url.as_deref(), Some("http://localhost:3000"));
    }

    /// El puerto declarado en la configuración del bundler manda sobre el valor
    /// por omisión del framework: un proyecto Tauri fija el puerto en
    /// `vite.config.ts` y suponer 5173 dejaba la ventana apuntando a un servidor
    /// inexistente. La segunda aparición (`hmr.port`) no debe ganar.
    #[test]
    fn reads_the_port_declared_in_the_bundler_config() {
        let directory = tempdir().expect("tempdir");
        fs::write(directory.path().join("package.json"), r#"{"scripts":{"dev":"vite"},"dependencies":{"vite":"7"}}"#).expect("package");
        fs::write(
            directory.path().join("vite.config.ts"),
            "export default defineConfig({ server: { port: 1420, strictPort: true, hmr: { port: 1421 } } })",
        ).expect("config");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.port, Some(1420));
    }

    /// Un proyecto Python sin framework es una TAREA, no un servidor: su punto de
    /// entrada se registra con su propio nombre —no como `dev`— para que el panel
    /// no le ofrezca «arrancar el servidor de desarrollo» ni le invente un
    /// puerto. Antes no registraba nada y el botón no hacía nada.
    #[test]
    fn runs_a_plain_python_project_by_its_entrypoint() {
        let directory = tempdir().expect("tempdir");
        fs::write(directory.path().join("requirements.txt"), "requests==2.32.0\n").expect("requirements");
        fs::write(directory.path().join("app.py"), "print('hola')").expect("app");
        let scan = scan_project(directory.path()).expect("scan");

        assert_eq!(scan.kind, ProjectKind::Script);
        assert_eq!(scan.dev_command.as_deref(), Some("python app.py"));
        assert_eq!(scan.port, None, "una tarea de una pasada no tiene puerto");
        assert_eq!(scan.local_url, None);
        assert!(command_for_action(directory.path(), &scan, "dev", None).is_err(), "no debe existir un servidor de desarrollo");

        let command = command_for_action(directory.path(), &scan, "script", Some("app.py")).expect("command");
        assert!(command.args.iter().any(|arg| arg == "app.py"), "debe lanzar app.py, no un main.py inexistente: {:?}", command.args);

        // Con `main.py` presente, gana la convención habitual.
        fs::write(directory.path().join("main.py"), "print('hola')").expect("main");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.dev_command.as_deref(), Some("python main.py"));
    }

    /// Cada naturaleza se deduce de lo que ya se detectó, y decide qué acciones
    /// tiene sentido ofrecer.
    #[test]
    fn classifies_projects_by_what_they_actually_are() {
        // Servicio: un marco de servidor.
        let service = tempdir().expect("tempdir");
        fs::write(service.path().join("package.json"), r#"{"scripts":{"dev":"next dev"},"dependencies":{"next":"15"}}"#).expect("package");
        let scan = scan_project(service.path()).expect("scan");
        assert_eq!(scan.kind, ProjectKind::Service);
        assert_eq!(scan.port, Some(3000));

        // Cuaderno: la acción útil es abrir Jupyter, y Jupyter sí es un servidor.
        let notebook = tempdir().expect("tempdir");
        fs::write(notebook.path().join("analisis.ipynb"), "{}").expect("notebook");
        fs::write(notebook.path().join("requirements.txt"), "pandas\n").expect("requirements");
        let scan = scan_project(notebook.path()).expect("scan");
        assert_eq!(scan.kind, ProjectKind::Notebook);
        assert_eq!(scan.port, Some(8888));
        let command = command_for_action(notebook.path(), &scan, "notebook", None).expect("command");
        assert!(command.display.contains("jupyter"), "{}", command.display);

        // Un cuaderno con un `.py` de utilidades sigue siendo un cuaderno.
        fs::write(notebook.path().join("utilidades.py"), "x = 1").expect("utils");
        assert_eq!(scan_project(notebook.path()).expect("scan").kind, ProjectKind::Notebook);

        // Sin nada ejecutable en la raíz: ni arranque ni puerto.
        let inert = tempdir().expect("tempdir");
        fs::write(inert.path().join("README.md"), "# docs").expect("readme");
        fs::create_dir(inert.path().join("docs")).expect("docs");
        let scan = scan_project(inert.path()).expect("scan");
        assert_eq!(scan.kind, ProjectKind::Inert);
        assert_eq!(scan.dev_command, None);
        assert_eq!(scan.port, None);
    }

    #[test]
    fn refuses_actions_that_are_not_detected() {
        let scan = ProjectScan::default();
        assert!(command_for_action(Path::new("."), &scan, "dev", None).is_err());
        assert!(command_for_action(Path::new("."), &scan, "anything", None).is_err());
    }

    /// `turbo run dev --port 3001` termina con error: turbo no conoce la opción.
    #[test]
    fn does_not_pass_a_port_to_a_runner_that_delegates() {
        let start = |script: &str| {
            let directory = tempdir().expect("tempdir");
            fs::write(directory.path().join("package.json"), format!(r#"{{"scripts":{{"dev":"{script}"}},"dependencies":{{"next":"15"}}}}"#)).expect("package");
            fs::write(directory.path().join("pnpm-lock.yaml"), "").expect("lock");
            let scan = scan_project(directory.path()).expect("scan");
            command_for_action_on_port(directory.path(), &scan, "dev", None, Some(3111)).expect("command").display
        };
        assert_eq!(start("turbo run dev"), "pnpm run dev");
        assert_eq!(start("next dev"), "pnpm run dev --port 3111");
    }

    #[test]
    fn a_console_script_gets_its_own_port_and_binary() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::create_dir_all(root.join("src/radar")).expect("src");
        fs::create_dir_all(root.join(".venv/bin")).expect("venv");
        fs::write(root.join("uv.lock"), "").expect("lock");
        fs::write(root.join("pyproject.toml"), "[project]\nname=\"radar\"\ndependencies=[\"fastapi\"]\n[project.scripts]\nradar-web = \"radar.web:main\"\n").expect("pyproject");
        fs::write(root.join("src/radar/web.py"), "DEFAULT_PORT = 8600\nparser.add_argument(\"--port\", default=DEFAULT_PORT)\n").expect("web");
        let scan = scan_project(root).expect("scan");
        assert_eq!((scan.dev_command.as_deref(), scan.port), (Some("uv run radar-web"), Some(8600)));
        assert_eq!(scan.local_url.as_deref(), Some("http://localhost:8600"));
        let start = |port| command_for_action_on_port(root, &scan, "dev", None, Some(port)).expect("command").display;
        assert_eq!(start(8600), "uv run radar-web");
        fs::write(root.join(".venv/bin/python"), "").expect("python");
        fs::write(root.join(".venv/bin/radar-web"), "").expect("script");
        assert!(start(8601).ends_with(".venv/bin/radar-web --port 8601"), "{}", start(8601));
    }

    #[test]
    fn a_port_taken_only_on_ipv6_is_taken() {
        let socket = std::net::TcpListener::bind("[::1]:0").expect("bind");
        assert!(is_port_in_use(socket.local_addr().expect("addr").port()));
    }

    #[test]
    fn rejects_non_directory_project_paths() {
        let directory = tempdir().expect("tempdir");
        let file = directory.path().join("not-a-project.txt");
        fs::write(&file, "fixture").expect("file");
        assert!(canonical_project_path(file.to_string_lossy().as_ref()).is_err());
        assert!(canonical_project_path(directory.path().join("missing").to_string_lossy().as_ref()).is_err());
    }

    #[test]
    fn does_not_claim_a_lockfile_when_only_package_json_exists() {
        let directory = tempdir().expect("tempdir");
        fs::write(directory.path().join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).expect("package");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.package_manager.as_deref(), Some("npm"));
        assert_eq!(scan.lockfile, None);
    }

    #[test]
    fn builds_structured_script_arguments_without_a_shell() {
        let scan = ProjectScan { package_manager: Some("pnpm".into()), scripts: vec![DetectedScript { name: "dev".into(), command: "pnpm run dev".into(), source: "package.json".into() }], ..ProjectScan::default() };
        let command = command_for_action(Path::new("."), &scan, "dev", None).expect("command");
        assert_eq!(command.program, "pnpm");
        assert_eq!(command.args, vec!["run", "dev"]);
        assert!(!command.display.contains("sh -c"));
    }

    #[test]
    fn adapts_command_when_port_is_shifted() {
        let base = spec("pnpm", &["run", "dev"]);
        let adapted = request_port(base, 8001, PortRequest::Flag("--port"));
        assert_eq!(adapted.args, vec!["run", "dev", "--port", "8001"]);
        assert_eq!(adapted.env.get("PORT").map(String::as_str), Some("8001"));
        assert!(adapted.display.contains("8001"));
    }

    /// En una app de Tauri el manifiesto de Rust vive en `src-tauri/`. Mirar solo
    /// la raíz daba «Falta Cargo.lock» en un proyecto que lo tiene.
    #[test]
    fn finds_the_rust_environment_inside_a_subproject() {
        let directory = tempdir().expect("tempdir");
        fs::write(directory.path().join("package.json"), r#"{"dependencies":{"react":"19"}}"#).expect("package");
        fs::create_dir_all(directory.path().join("node_modules")).expect("node_modules");
        let rust = directory.path().join("src-tauri");
        fs::create_dir_all(&rust).expect("src-tauri");
        fs::write(rust.join("Cargo.toml"), "[package]\nname = \"app\"\n").expect("cargo");
        fs::write(rust.join("Cargo.lock"), "version = 3\n").expect("lock");

        let scan = scan_project(directory.path()).expect("scan");
        assert!(scan.installed_dependencies, "faltan: {:?}", scan.missing_environment);
        assert!(scan.missing_environment.is_empty(), "{:?}", scan.missing_environment);
    }

    /// El detector dice DÓNDE están y QUÉ falta, no solo un sí/no: la interfaz
    /// enseñaba «node_modules o .venv» hasta en proyectos de otras pilas.
    #[test]
    fn reports_which_environment_was_found_or_missing() {
        // Sin dependencias declaradas no hay entorno que buscar.
        let vacio = tempdir().expect("tempdir");
        fs::write(vacio.path().join("package.json"), "{}").expect("package");
        let scan = scan_project(vacio.path()).expect("scan");
        assert_eq!(scan.declared_dependencies, 0);
        assert!(scan.installed_dependencies);
        assert_eq!(scan.environment_dir, None);
        assert!(scan.missing_environment.is_empty());

        // Declaradas y sin instalar: se nombra el directorio de ESTA pila.
        let python = tempdir().expect("tempdir");
        fs::write(python.path().join("requirements.txt"), "requests==2.32.0\n").expect("requirements");
        let scan = scan_project(python.path()).expect("scan");
        assert!(!scan.installed_dependencies);
        assert_eq!(scan.missing_environment, vec![".venv".to_string()]);

        // Instaladas: se dice en cuál.
        fs::create_dir_all(python.path().join(".venv312")).expect("venv");
        let scan = scan_project(python.path()).expect("scan");
        assert!(scan.installed_dependencies);
        assert_eq!(scan.environment_dir.as_deref(), Some(".venv312"));
    }

    /// «Instalar dependencias» en un proyecto Python sin entorno virtual debe
    /// crearlo primero: con el intérprete del sistema, macOS lo rechaza por
    /// «externally-managed-environment» y en el resto ensucia el Python global.
    #[test]
    fn installing_python_dependencies_creates_the_virtual_environment() {
        let directory = tempdir().expect("tempdir");
        fs::write(directory.path().join("requirements.txt"), "requests==2.32.0\n").expect("requirements");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.package_manager.as_deref(), Some("pip"));
        assert!(!directory.path().join(".venv").exists(), "todavía no hay entorno");

        let comando = command_for_action(directory.path(), &scan, "install", None).expect("install");

        assert!(directory.path().join(".venv").is_dir(), "debe haber creado el entorno");
        assert!(
            comando.program.ends_with(".venv/bin/python"),
            "debe instalar CON el intérprete del entorno, no con el del sistema: {}",
            comando.program
        );
        assert_eq!(comando.args, vec!["-m", "pip", "install", "-r", "requirements.txt"]);

        // Una segunda llamada reutiliza el entorno en vez de recrearlo.
        let marca = std::fs::metadata(directory.path().join(".venv")).expect("meta").modified().expect("mtime");
        let otra = command_for_action(directory.path(), &scan, "install", None).expect("install");
        assert_eq!(otra.program, comando.program);
        assert_eq!(std::fs::metadata(directory.path().join(".venv")).expect("meta").modified().expect("mtime"), marca);
    }

    /// Regresión: un `requirements.txt` guardado en UTF-16 —lo que produce
    /// PowerShell con `>`— hacía fallar `read_to_string`, y el error se ignoraba
    /// en silencio: el proyecto quedaba con CERO dependencias detectadas
    /// teniendo cuarenta declaradas.
    #[test]
    fn reads_requirements_saved_in_utf16() {
        let directory = tempdir().expect("tempdir");
        let contenido = "requests==2.32.0\nBrotli==1.1.0\ncachetools==5.3.2\n";
        let mut bytes = vec![0xFF, 0xFE];
        for unidad in contenido.encode_utf16() {
            bytes.extend_from_slice(&unidad.to_le_bytes());
        }
        fs::write(directory.path().join("requirements.txt"), bytes).expect("requirements");

        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.declared_dependencies, 3, "las dependencias no se pueden perder por la codificación");
        assert!(scan.dependencies.iter().any(|d| d.name == "Brotli"), "{:?}", scan.dependencies);
    }

    /// Un `requirements.txt` trae más cosas que nombres de paquetes.
    #[test]
    fn ignores_pip_options_and_inline_comments() {
        let directory = tempdir().expect("tempdir");
        fs::write(
            directory.path().join("requirements.txt"),
            "# dependencias\n-r comunes.txt\n--index-url https://pypi.org/simple\n-e .\nrequests==2.32.0  # para la API\nnumpy==2.0 ; python_version < \"3.13\"\n",
        ).expect("requirements");

        let scan = scan_project(directory.path()).expect("scan");
        // La lista se ordena por nombre, así que se compara el conjunto.
        let mut nombres: Vec<&str> = scan.dependencies.iter().map(|d| d.name.as_str()).collect();
        nombres.sort_unstable();
        assert_eq!(nombres, vec!["numpy", "requests"], "{nombres:?}");
        let requests = scan.dependencies.iter().find(|d| d.name == "requests").expect("requests");
        assert_eq!(requests.version.as_deref(), Some("==2.32.0"), "el comentario no es parte de la versión");
    }

    #[test]
    fn detects_python_without_any_manifest() {
        // Caso real: carpeta de scripts/notebooks con caché de ejecución pero sin
        // pyproject.toml ni requirements.txt. Antes salía como «Desconocido».
        let directory = tempdir().expect("tempdir");
        fs::create_dir(directory.path().join("__pycache__")).expect("pycache");
        fs::write(directory.path().join("scheduler.py"), "print('hola')").expect("source");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.project_type, "Python");

        // Sólo scripts sueltos, sin caché ni entorno: también cuenta.
        let bare = tempdir().expect("tempdir");
        fs::write(bare.path().join("analisis.py"), "print('hola')").expect("source");
        assert_eq!(scan_project(bare.path()).expect("scan").project_type, "Python");

        // Un taller de notebooks sin ningún .py también es Python, y se etiqueta.
        let notebooks = tempdir().expect("tempdir");
        fs::write(notebooks.path().join("notebook.ipynb"), "{}").expect("notebook");
        let notebook_scan = scan_project(notebooks.path()).expect("scan");
        assert_eq!(notebook_scan.project_type, "Jupyter Notebooks");
        assert!(notebook_scan.frameworks.contains(&"Jupyter".to_string()));

        // Sin ninguna señal de Python sigue siendo desconocido.
        let empty = tempdir().expect("tempdir");
        fs::write(empty.path().join("notas.txt"), "texto").expect("file");
        assert_eq!(scan_project(empty.path()).expect("scan").project_type, "Desconocido");
    }

    #[test]
    fn a_stray_python_script_does_not_relabel_a_node_project() {
        let directory = tempdir().expect("tempdir");
        fs::write(directory.path().join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).expect("package");
        fs::write(directory.path().join("build_assets.py"), "print('hola')").expect("script");
        let scan = scan_project(directory.path()).expect("scan");
        assert_eq!(scan.project_type, "Node.js");
    }

    #[test]
    fn describes_the_project_with_one_label_instead_of_chaining_languages() {
        let types = vec!["Node.js".to_string(), "Rust".to_string()];
        let frameworks = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();

        // Nunca debe producirse una etiqueta encadenada con « + ».
        let label = describe_project_type(&types, &frameworks(&["React", "Vite", "Tauri", "Rust"]));
        assert_eq!(label, "Tauri Desktop App");
        assert!(!label.contains('+'));

        // Un Tauri con workspace declarado sigue siendo una app, no un monorepo.
        assert_eq!(
            describe_project_type(&types, &frameworks(&["Tauri", "Monorepo", "React"])),
            "Tauri Desktop App"
        );
        // El framework de UI pesa más que la herramienta de build.
        assert_eq!(
            describe_project_type(&["Node.js".to_string()], &frameworks(&["Vite", "React"])),
            "React App"
        );

        // Gana el marco más específico sobre el genérico.
        assert_eq!(
            describe_project_type(&["Node.js".to_string()], &frameworks(&["React", "Vite", "Next.js"])),
            "Next.js App"
        );
        // Sin marco reconocible se cae al lenguaje principal, no a una lista.
        assert_eq!(describe_project_type(&["Node.js".to_string()], &frameworks(&[])), "Node.js");
        // Varios lenguajes con workspace declarado se describen como monorepo.
        assert_eq!(describe_project_type(&types, &frameworks(&["Monorepo"])), "Monorepo");
        assert_eq!(describe_project_type(&[], &frameworks(&[])), "Desconocido");
    }

    #[test]
    fn does_not_confuse_lookalike_packages_with_frameworks() {
        let mut frameworks = BTreeSet::new();
        add_node_frameworks(&["vitest".into(), "preact".into()], &mut frameworks);
        assert!(!frameworks.contains("Vite"));
        assert!(!frameworks.contains("React"));

        let mut real = BTreeSet::new();
        add_node_frameworks(&["vite".into(), "react".into(), "expo-router".into(), "@nuxt/kit".into()], &mut real);
        assert!(real.contains("Vite"));
        assert!(real.contains("React"));
        assert!(real.contains("Expo"));
        assert!(real.contains("Nuxt"));
    }

    #[test]
    fn applies_the_port_resolved_by_the_caller() {
        let scan = ProjectScan {
            package_manager: Some("pnpm".into()),
            port: Some(5173),
            scripts: vec![DetectedScript { name: "dev".into(), command: "pnpm run dev".into(), source: "package.json".into() }],
            ..ProjectScan::default()
        };
        let shifted = command_for_action_on_port(Path::new("."), &scan, "dev", None, Some(5174)).expect("command");
        assert_eq!(shifted.args, vec!["run", "dev", "--port", "5174"]);
        assert_eq!(shifted.env.get("PORT").map(String::as_str), Some("5174"));

        let untouched = command_for_action_on_port(Path::new("."), &scan, "dev", None, Some(5173)).expect("command");
        assert_eq!(untouched.args, vec!["run", "dev"]);
    }

    #[test]
    fn scans_monorepo_with_multiple_apps_and_manifests() {
        let directory = tempdir().expect("tempdir");
        let root = directory.path();
        fs::write(root.join("pnpm-workspace.yaml"), "packages:\n  - 'apps/*'\n").expect("workspace");
        fs::write(root.join("package.json"), r#"{"name":"@source/root"}"#).expect("root pkg");

        let app_web = root.join("apps").join("web");
        fs::create_dir_all(&app_web).expect("mkdir web");
        fs::write(app_web.join("package.json"), r#"{"name":"@source/web","dependencies":{"nuxt":"^4.1.2","vue":"^3.5.22"}}"#).expect("web pkg");

        let app_server = root.join("apps").join("server");
        fs::create_dir_all(&app_server).expect("mkdir server");
        fs::write(app_server.join("pyproject.toml"), "[project]\nname=\"server\"\ndependencies = [\"fastapi>=0.118.0\", \"uvicorn>=0.37.0\"]\n").expect("server pyproject");

        let scan = scan_project(root).expect("scan");
        assert!(scan.frameworks.contains(&"Monorepo".to_string()));
        assert!(scan.frameworks.contains(&"pnpm Workspace".to_string()));
        assert!(scan.frameworks.contains(&"Nuxt".to_string()));
        assert!(scan.frameworks.contains(&"FastAPI".to_string()));
        // Antes era «Node.js + Python»: la etiqueta ya no encadena lenguajes.
        assert_eq!(scan.project_type, "Monorepo");
        assert_eq!(scan.declared_dependencies, 4);
        assert!(scan.dependencies.iter().any(|d| d.name == "nuxt" && d.source == "apps/web/package.json"));
        assert!(scan.dependencies.iter().any(|d| d.name == "fastapi" && d.source == "apps/server/pyproject.toml"));
    }

    #[test]
    fn detects_static_web_app_and_provides_http_server() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path();

        fs::write(root.join("index.html"), "<!DOCTYPE html><html><body><h1>Hola</h1></body></html>").expect("index");
        fs::write(root.join("app.js"), "console.log('listo');").expect("app");
        fs::write(root.join("style.css"), "body { margin: 0; }").expect("css");

        let scan = scan_project(root).expect("scan");
        assert_eq!(scan.project_type, "Sitio Web Estático");
        assert_eq!(scan.kind, ProjectKind::Service);
        assert!(scan.frameworks.contains(&"HTML5".to_string()));
        assert!(scan.frameworks.contains(&"JavaScript".to_string()));
        assert!(scan.frameworks.contains(&"CSS3".to_string()));
        assert_eq!(scan.dev_command.as_deref(), Some("python3 -m http.server 5500"));
        assert_eq!(scan.port, Some(5500));
        assert_eq!(scan.local_url.as_deref(), Some("http://localhost:5500"));

        let command = command_for_action(root, &scan, "dev", None).expect("command");
        assert_eq!(command.program, "python3");
        assert_eq!(command.args, vec!["-m", "http.server", "5500"]);

        let shifted = command_for_action_on_port(root, &scan, "dev", None, Some(5501)).expect("shifted");
        assert_eq!(shifted.args, vec!["-m", "http.server", "5501"]);
        assert_eq!(shifted.display, "python3 -m http.server 5501");
    }
}

