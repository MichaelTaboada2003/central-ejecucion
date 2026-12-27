//! Con qué se arranca de verdad un servidor Python.
//!
//! Que un manifiesto mencione FastAPI no dice qué módulo servir: suponer siempre
//! `app:app` lanzaba un `uvicorn --reload` que se quedaba vivo sin escuchar en
//! ningún puerto. Aquí solo se propone lo que existe en disco.
use crate::scanner::read_manifest;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launcher {
    /// `python -m <args>`.
    Module(Vec<String>),
    /// `python <fichero>`.
    File(String),
    /// Comando declarado por el proyecto en `[project.scripts]`.
    Console(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonServer {
    pub launcher: Launcher,
    pub source: String,
    pub port: u16,
    /// Opción con la que se le cambia el puerto, si admite alguna.
    pub port_flag: Option<&'static str>,
}

impl PythonServer {
    /// Comando tal como lo escribiría una persona, para enseñarlo.
    pub fn display(&self, uses_uv: bool) -> String {
        match &self.launcher {
            Launcher::Module(args) => args.join(" "),
            Launcher::File(file) => format!("python {file}"),
            Launcher::Console(name) if uses_uv => format!("uv run {name}"),
            Launcher::Console(name) => name.clone(),
        }
    }
}

/// Última palabra del nombre de un comando que sirve algo por HTTP, por orden de
/// preferencia: `futures-radar-web` sí, `futures-radar-capture` no.
const SERVER_WORDS: &[&str] = &["web", "serve", "server", "dev", "ui", "dashboard", "api"];
/// Nombres de fichero habituales para el punto de entrada, por preferencia.
const ENTRY_NAMES: &[&str] = &["app", "main", "server", "asgi", "api", "web", "wsgi", "streamlit_app", "dashboard", "__init__"];
const SKIPPED_DIRS: &[&str] = &["node_modules", "tests", "test", "docs", "scripts", "migrations", "env", "venv", "build", "dist", "examples", "notebooks"];
const MAX_DEPTH: usize = 3;

pub fn detect(root: &Path, frameworks: &BTreeSet<String>) -> Option<PythonServer> {
    if !["FastAPI", "Flask", "Streamlit"].iter().any(|name| frameworks.contains(*name)) {
        return None;
    }
    if let Some(server) = console_script(root) {
        return Some(server);
    }
    let entries: Vec<(PathBuf, String)> = entry_files(root)
        .into_iter()
        .filter_map(|file| Some((file.clone(), read_manifest(&root.join(&file))?)))
        .collect();
    // El orden importa: un proyecto que se pasó de Streamlit a FastAPI puede
    // seguir declarando los dos, y gana el que todavía tiene fichero.
    let finders: [(&str, fn(&[(PathBuf, String)]) -> Option<PythonServer>); 3] =
        [("Streamlit", streamlit), ("FastAPI", fastapi), ("Flask", flask)];
    finders
        .iter()
        .filter(|(framework, _)| frameworks.contains(*framework))
        .find_map(|(_, find)| find(&entries))
        .or_else(|| self_serving_file(&entries))
}

/// Un comando propio del proyecto es la forma de arrancarlo que eligió su autor.
fn console_script(root: &Path) -> Option<PythonServer> {
    let manifest = read_manifest(&root.join("pyproject.toml"))?.parse::<toml::Value>().ok()?;
    let tables = [
        manifest.get("project").and_then(|value| value.get("scripts")),
        manifest.get("tool").and_then(|value| value.get("poetry")).and_then(|value| value.get("scripts")),
    ];
    let (_, name, source) = tables
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .flatten()
        .filter_map(|(name, target)| {
            let words: Vec<&str> = name.split(['-', '_', '.']).collect();
            if words.contains(&"mcp") {
                return None;
            }
            let rank = SERVER_WORDS.iter().position(|word| words.last() == Some(word))?;
            let source = module_source(root, target.as_str()?.split(':').next()?)?;
            Some((rank, name.clone(), source))
        })
        .min_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)))?;
    Some(PythonServer {
        port: declared_port(&source).unwrap_or(8000),
        port_flag: accepts_port_flag(&source).then_some("--port"),
        source: "pyproject.toml".into(),
        launcher: Launcher::Console(name),
    })
}

fn module_source(root: &Path, module: &str) -> Option<String> {
    let relative = module.trim().replace('.', "/");
    ["", "src"].iter().find_map(|base| {
        let path = root.join(base).join(&relative);
        read_manifest(&path.with_extension("py")).or_else(|| read_manifest(&path.join("__init__.py")))
    })
}

/// Ficheros candidatos, de menor a mayor profundidad y por nombre preferido.
fn entry_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut level = vec![PathBuf::new()];
    for depth in 0..=MAX_DEPTH {
        for name in ENTRY_NAMES {
            for dir in &level {
                let file = dir.join(format!("{name}.py"));
                if root.join(&file).is_file() {
                    found.push(file);
                }
            }
        }
        if depth == MAX_DEPTH {
            break;
        }
        let mut next: Vec<PathBuf> = level
            .iter()
            .filter_map(|dir| Some((dir, fs::read_dir(root.join(dir)).ok()?)))
            .flat_map(|(dir, entries)| {
                entries
                    .flatten()
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| !name.starts_with(['.', '_']) && !name.starts_with("venv") && !SKIPPED_DIRS.contains(&name.as_str()))
                    .map(|name| dir.join(name))
                    .collect::<Vec<_>>()
            })
            .collect();
        next.sort();
        level = next;
    }
    found
}

/// Carpeta desde la que se importa el fichero y su nombre de módulo.
fn import_path(file: &Path, source: &str, exists: impl Fn(&Path) -> bool) -> (PathBuf, String) {
    let mut base = file.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut parts = Vec::new();
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if stem != "__init__" {
        parts.push(stem.clone());
    }
    let imports = |name: &str| {
        source.lines().map(str::trim_start).any(|line| {
            line.starts_with(&format!("from {name}.")) || line.starts_with(&format!("from {name} ")) || line.starts_with(&format!("import {name}."))
        })
    };
    let relative_import = source.lines().any(|line| line.trim_start().starts_with("from ."));
    let mut first = true;
    while let Some(name) = base.file_name().map(|name| name.to_string_lossy().into_owned()) {
        let is_package = exists(&base.join("__init__.py")) || imports(&name) || (first && (relative_import || stem == "__init__"));
        if !is_package {
            break;
        }
        parts.insert(0, name);
        base.pop();
        first = false;
    }
    (base, parts.join("."))
}

/// Variable de módulo a la que se asigna `Clase(...)`, o la función que la crea.
fn application(source: &str, class: &str) -> Option<(String, bool)> {
    let call = format!("{class}(");
    let variable = source.lines().find_map(|line| {
        // Con sangría es una variable local: uvicorn no puede importarla.
        let (left, right) = line.split_once('=')?;
        let built = right.trim_start();
        let name = left.split(':').next()?.trim_end();
        let is_name = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        (is_name && (built.starts_with(&call) || built.split_once('.').is_some_and(|(_, rest)| rest.starts_with(&call)))).then(|| name.to_string())
    });
    if let Some(name) = variable {
        return Some((name, false));
    }
    if !source.contains(&call) {
        return None;
    }
    ["create_app", "get_app", "make_app", "build_app"]
        .iter()
        .find(|name| source.lines().any(|line| line.starts_with(&format!("def {name}("))))
        .map(|name| ((*name).to_string(), true))
}

fn fastapi(entries: &[(PathBuf, String)]) -> Option<PythonServer> {
    entries.iter().find_map(|(file, source)| {
        let (name, factory) = application(source, "FastAPI")?;
        let (base, module) = import_path(file, source, |path| entries.iter().any(|(entry, _)| entry == path));
        let mut args = vec!["uvicorn".to_string(), format!("{module}:{name}"), "--reload".into()];
        if factory {
            args.push("--factory".into());
        }
        if !base.as_os_str().is_empty() {
            args.extend(["--app-dir".to_string(), base.to_string_lossy().into_owned()]);
        }
        Some(PythonServer { launcher: Launcher::Module(args), source: file.to_string_lossy().into_owned(), port: 8000, port_flag: Some("--port") })
    })
}

fn flask(entries: &[(PathBuf, String)]) -> Option<PythonServer> {
    entries.iter().find_map(|(file, source)| {
        application(source, "Flask")?;
        let file = file.to_string_lossy().into_owned();
        // `flask run` ya encuentra solo estos dos nombres.
        let args: Vec<String> = if file == "app.py" || file == "wsgi.py" {
            vec!["flask".into(), "run".into()]
        } else {
            vec!["flask".into(), "--app".into(), file.clone(), "run".into()]
        };
        Some(PythonServer { launcher: Launcher::Module(args), source: file, port: 5000, port_flag: Some("--port") })
    })
}

fn streamlit(entries: &[(PathBuf, String)]) -> Option<PythonServer> {
    let (file, _) = entries.iter().find(|(_, source)| {
        source.lines().map(str::trim_start).any(|line| line.starts_with("import streamlit") || line.starts_with("from streamlit"))
    })?;
    let file = file.to_string_lossy().into_owned();
    Some(PythonServer {
        launcher: Launcher::Module(vec!["streamlit".into(), "run".into(), file.clone()]),
        source: file,
        port: 8501,
        port_flag: Some("--server.port"),
    })
}

/// `python main.py` cuando el propio fichero levanta el servidor.
fn self_serving_file(entries: &[(PathBuf, String)]) -> Option<PythonServer> {
    let (file, source) = entries.iter().find(|(file, source)| {
        file.file_stem().is_some_and(|stem| stem != "__init__") && ["uvicorn.run(", "app.run("].iter().any(|call| source.contains(call))
    })?;
    let default = if source.contains("uvicorn.run(") { 8000 } else { 5000 };
    let file = file.to_string_lossy().into_owned();
    Some(PythonServer {
        launcher: Launcher::File(file.clone()),
        port: declared_port(source).unwrap_or(default),
        port_flag: accepts_port_flag(source).then_some("--port"),
        source: file,
    })
}

fn accepts_port_flag(source: &str) -> bool {
    source.contains("\"--port\"") || source.contains("'--port'")
}

/// Puerto por omisión que declara el código: `--port` de argparse, `port=8600` o
/// una constante como `DEFAULT_PORT = 8600`.
fn declared_port(source: &str) -> Option<u16> {
    let resolve = |value: &str| {
        let value = value.trim_start();
        let word: String = value.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        word.parse::<u16>().ok().filter(|port| *port > 0).or_else(|| (!word.is_empty()).then(|| constant(source, &word)).flatten())
    };
    let argument = ["\"--port\"", "'--port'"].iter().find_map(|flag| {
        let rest = &source[source.find(flag)?..];
        let call = &rest[..rest.find('\n').map_or(rest.len(), |line| rest[line..].find(')').map_or(rest.len(), |end| line + end))];
        resolve(call.split_once("default=")?.1)
    });
    argument
        .or_else(|| source.match_indices("port=").find_map(|(index, text)| resolve(&source[index + text.len()..])))
        .or_else(|| ["DEFAULT_PORT", "PORT"].iter().find_map(|name| constant(source, name)))
}

fn constant(source: &str, name: &str) -> Option<u16> {
    source.lines().find_map(|line| {
        let (left, right) = line.split_once('=')?;
        if left.split(':').next()?.trim() != name {
            return None;
        }
        right.split('#').next()?.trim().parse::<u16>().ok().filter(|port| *port > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let directory = tempfile::tempdir().expect("tempdir");
        for (name, content) in files {
            let path = directory.path().join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("dir");
            fs::write(path, content).expect("write");
        }
        directory
    }

    fn found(framework: &str, files: &[(&str, &str)]) -> Option<PythonServer> {
        detect(project(files).path(), &BTreeSet::from([framework.to_string()]))
    }

    /// El caso que lo destapó: varias utilidades de consola y una sola web, sin
    /// ningún `app.py` en la raíz.
    #[test]
    fn prefers_the_web_command_the_project_declares() {
        let server = found("FastAPI", &[
            ("pyproject.toml", "[project.scripts]\nradar = \"radar.cli:main\"\nradar-capture = \"radar.capture:main\"\nradar-mcp-server = \"radar.web.app:main\"\nradar-web = \"radar.web.app:main\"\n"),
            ("src/radar/web/app.py", "DEFAULT_PORT = 8600\n\ndef main():\n    parser.add_argument(\"--host\", default=HOST)\n    parser.add_argument(\"--port\", type=int, default=DEFAULT_PORT)\n"),
        ]).expect("server");
        assert_eq!(server.launcher, Launcher::Console("radar-web".into()));
        assert_eq!((server.port, server.port_flag), (8600, Some("--port")));
        assert_eq!(server.display(true), "uv run radar-web");
    }

    #[test]
    fn ignores_a_command_whose_module_is_gone() {
        assert_eq!(found("FastAPI", &[("pyproject.toml", "[project.scripts]\nradar-web = \"radar.web:main\"\n")]), None);
    }

    #[test]
    fn proposes_nothing_when_no_module_serves() {
        assert_eq!(found("FastAPI", &[("lib/tools.py", "x = 1\n")]), None);
        assert_eq!(found("Streamlit", &[("main.py", "print('hola')\n")]), None);
    }

    #[test]
    fn names_the_module_that_holds_the_application() {
        let cases: &[(&[(&str, &str)], &str)] = &[
            (&[("app.py", "app = FastAPI()\n")], "uvicorn app:app --reload"),
            (&[("main.py", "api: FastAPI = fastapi.FastAPI(title='x')\n")], "uvicorn main:api --reload"),
            (&[("app/__init__.py", "app = FastAPI()\n")], "uvicorn app:app --reload"),
            (&[("app/__init__.py", ""), ("app/main.py", "app = FastAPI()\n")], "uvicorn app.main:app --reload"),
            (&[("backend/main.py", "from routes import r\napp = FastAPI()\n")], "uvicorn main:app --reload --app-dir backend"),
            (&[("backend/main.py", "from backend.routes import r\napp = FastAPI()\n")], "uvicorn backend.main:app --reload"),
            (&[("src/shop/__init__.py", ""), ("src/shop/api.py", "app = FastAPI()\n")], "uvicorn shop.api:app --reload --app-dir src"),
            (&[("main.py", "def create_app():\n    app = FastAPI()\n    return app\n")], "uvicorn main:create_app --reload --factory"),
        ];
        for (files, expected) in cases {
            let server = found("FastAPI", files).unwrap_or_else(|| panic!("sin servidor para {expected}"));
            assert_eq!(server.display(false), *expected);
        }
    }

    #[test]
    fn flask_and_streamlit_use_the_file_that_exists() {
        assert_eq!(found("Flask", &[("app.py", "app = Flask(__name__)\n")]).expect("flask").display(false), "flask run");
        assert_eq!(found("Flask", &[("server.py", "app = Flask(__name__)\n")]).expect("flask").display(false), "flask --app server.py run");
        assert_eq!(found("Streamlit", &[("ui/dashboard.py", "import streamlit as st\n")]).expect("streamlit").display(false), "streamlit run ui/dashboard.py");
    }

    #[test]
    fn a_file_that_serves_itself_is_run_directly() {
        let server = found("FastAPI", &[("main.py", "from web import app\nuvicorn.run(app, host=\"127.0.0.1\", port=9100)\n")]).expect("server");
        assert_eq!((server.launcher, server.port), (Launcher::File("main.py".into()), 9100));
    }
}
