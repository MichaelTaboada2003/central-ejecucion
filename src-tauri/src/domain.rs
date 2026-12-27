use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub canonical_path: String,
    pub project_type: String,
    pub frameworks: Vec<String>,
    pub package_manager: Option<String>,
    pub dev_command: Option<String>,
    pub build_command: Option<String>,
    pub test_command: Option<String>,
    pub local_url: Option<String>,
    pub port: Option<u16>,
    pub status: ProjectStatus,
    pub last_used_at: Option<String>,
    pub disk_size_bytes: u64,
    pub tags: Vec<String>,
    pub created_at: String,
    pub last_error: Option<String>,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub is_archived: bool,
    /// En marcha, pero arrancado por otro programa: el panel no lo detiene. No se
    /// guarda, se deduce en cada sondeo.
    #[serde(default)]
    pub external: bool,
    /// Cómo se trata el proyecto. Se deduce del contenido de la carpeta en cada
    /// escaneo y NO se puede forzar a mano: la naturaleza decide qué acciones
    /// ofrece el panel, y permitir contradecir al detector deja estados
    /// imposibles —un «servicio» sin comando de arranque tendría un botón de
    /// arrancar que no puede funcionar—. Si el detector se equivoca, se arregla
    /// el detector.
    #[serde(default)]
    pub kind: ProjectKind,
}

impl Project {
    /// Adopta lo que dice un escaneo reciente de su carpeta.
    pub fn adopt_scan(&mut self, scan: &ProjectScan) {
        self.project_type = scan.project_type.clone();
        self.kind = scan.kind;
        self.frameworks = scan.frameworks.clone();
        self.package_manager = scan.package_manager.clone();
        self.dev_command = scan.dev_command.clone();
        self.build_command = scan.build_command.clone();
        self.test_command = scan.test_command.clone();
        self.local_url = scan.local_url.clone();
        self.port = scan.port;
    }
}

/// Cómo debe tratarse un proyecto. El panel asumía que todo era un servidor de
/// desarrollo: un script de Python que corre y termina no tiene puerto, y su
/// estado «en ejecución» —que se deduce de quién escucha el puerto— era una
/// ficción.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    /// Servidor de larga duración: tiene puerto, URL y arrancar/detener.
    #[default]
    Service,
    /// Tarea de una pasada: importa el código de salida y la duración, no el puerto.
    Script,
    /// Cuadernos Jupyter: la acción útil es abrir Jupyter Lab.
    Notebook,
    /// Nada ejecutable en la raíz (repos de documentación, monorepos sin scripts).
    Inert,
}

impl ProjectKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Service => "service",
            Self::Script => "script",
            Self::Notebook => "notebook",
            Self::Inert => "inert",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "script" => Self::Script,
            "notebook" => Self::Notebook,
            "inert" => Self::Inert,
            _ => Self::Service,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProjectStatus {
    Stopped,
    Starting,
    Running,
    Error,
}

impl ProjectStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Error => "error",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "starting" => Self::Starting,
            "running" => Self::Running,
            "error" => Self::Error,
            _ => Self::Stopped,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedScript {
    pub name: String,
    pub command: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredDependency {
    pub name: String,
    pub version: Option<String>,
    pub is_dev: bool,
    pub source: String,
}

/// Resultado de auditar las dependencias declaradas frente al código fuente.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencyAuditResult {
    /// Nombres de las dependencias declaradas que no se encontraron en uso.
    pub unused: Vec<String>,
    /// Cuántos archivos de código fueron analizados en el proyecto.
    pub total_scanned_files: usize,
    /// Marca de tiempo de la auditoría.
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProjectScan {
    pub project_type: String,
    #[serde(default)]
    pub kind: ProjectKind,
    pub frameworks: Vec<String>,
    pub package_manager: Option<String>,
    pub manifests: Vec<String>,
    pub lockfile: Option<String>,
    pub scripts: Vec<DetectedScript>,
    pub dev_command: Option<String>,
    pub build_command: Option<String>,
    pub test_command: Option<String>,
    pub local_url: Option<String>,
    pub port: Option<u16>,
    pub declared_dependencies: usize,
    pub dependencies: Vec<DeclaredDependency>,
    pub installed_dependencies: bool,
    /// Directorio donde están de verdad las dependencias instaladas
    /// (`node_modules`, `.venv312`, `vendor`, `target`…), si se encontró.
    #[serde(default)]
    pub environment_dir: Option<String>,
    /// Qué directorios se buscaron y faltan. Sin esto la interfaz tenía que
    /// adivinar, y decía «node_modules o .venv» hasta en proyectos de Rust.
    #[serde(default)]
    pub missing_environment: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::HashMap<String, String>,
    pub display: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub project_id: String,
    pub pid: u32,
    pub started_at: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub project_id: String,
    pub stream: String,
    pub line: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRecord {
    pub id: String,
    pub project_id: String,
    pub action: String,
    pub command: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub exit_code: Option<i32>,
    pub status: String,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDetail {
    pub project: Project,
    pub scan: ProjectScan,
    pub process: Option<ProcessInfo>,
    pub recent_commands: Vec<CommandRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskEntry {
    pub target: String,
    pub label: String,
    pub path: String,
    pub bytes: u64,
    pub regenerable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskReport {
    pub project_id: String,
    pub total_bytes: u64,
    pub entries: Vec<DiskEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPreview {
    pub project_id: String,
    pub total_bytes: u64,
    pub entries: Vec<DiskEntry>,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupRequest {
    pub project_id: String,
    pub targets: Vec<String>,
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterProjectRequest {
    pub path: String,
    pub name: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunProjectRequest {
    pub project_id: String,
    pub action: String,
    pub script: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeConfig {
    pub id: String,
    pub label: String,
    pub command: Option<String>,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeSettings {
    pub tools: Vec<IdeConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortInfo {
    pub port: u16,
    pub pid: Option<u32>,
    pub listening: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubAccountStatus {
    pub authenticated: bool,
    pub username: Option<String>,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    pub total_repos: usize,
    pub token_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepo {
    pub id: u64,
    pub name: String,
    pub full_name: String,
    pub description: Option<String>,
    pub html_url: String,
    pub clone_url: String,
    pub ssh_url: Option<String>,
    pub is_private: bool,
    pub language: Option<String>,
    pub stars: u32,
    pub forks: u32,
    pub updated_at: String,
    pub default_branch: String,
    pub is_cloned: bool,
    pub local_project_id: Option<String>,
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneRepoRequest {
    pub repo_name: String,
    pub clone_url: String,
    pub is_private: bool,
    pub target_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeOffloadResult {
    pub success: bool,
    pub project_id: String,
    pub project_name: String,
    pub message: String,
}

/// Estado de git de un proyecto, lo justo para una celda de la tabla.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitOverview {
    pub project_id: String,
    pub branch: Option<String>,
    pub changes: usize,
    pub ahead: usize,
    pub behind: usize,
    pub has_remote: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatusInfo {
    pub is_repo: bool,
    pub current_branch: Option<String>,
    pub remote_url: Option<String>,
    pub remote_name: Option<String>,
    pub branches: Vec<String>,
    pub remote_branches: Vec<String>,
    pub uncommitted_changes: Vec<GitFileChange>,
    pub ahead_count: usize,
    pub behind_count: usize,
    pub last_commit_message: Option<String>,
    pub last_commit_hash: Option<String>,
    pub last_commit_date: Option<String>,
    pub is_clean: bool,
    /// Cuándo se consultó GitHub por última vez. Sin esto, un «0 por bajar»
    /// mentiría: las cuentas se hacen contra la copia local de `origin/*`, que
    /// solo cambia al hacer `git fetch`.
    #[serde(default)]
    pub last_fetch_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileChange {
    pub path: String,
    pub status: String,
    pub staged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitActionResult {
    pub success: bool,
    pub message: String,
    pub output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishToGitHubRequest {
    pub project_id: String,
    pub repo_name: String,
    pub description: Option<String>,
    pub is_private: bool,
    #[serde(default)]
    pub topics: Option<Vec<String>>,
}

/// Una variable de entorno guardada en la bóveda local.
///
/// `project_id` es `Option` a propósito: al borrar un proyecto la clave ajena
/// se pone a `NULL` (`ON DELETE SET NULL`) en vez de arrastrar la fila, y la
/// variable queda «huérfana». Es lo contrario de lo que hace
/// `command_history`, que sí usa `ON DELETE CASCADE`: un historial de comandos
/// sin proyecto no sirve para nada, mientras que una credencial que no está en
/// GitHub ni en el disco es irrecuperable.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVar {
    pub id: String,
    pub project_id: Option<String>,
    /// Fichero de entorno al que pertenece (`.env`, `.env.local`…). Es también
    /// lo que fija la precedencia al fusionar.
    pub scope: String,
    pub key: String,
    pub value: String,
    /// Si la interfaz debe ocultar el valor. Se calcula al importar con la
    /// heurística de [`crate::env_vars::is_secret_key`] y después se respeta lo
    /// que diga el usuario.
    pub is_secret: bool,
    /// Una variable deshabilitada no se inyecta al ejecutar y se escribe
    /// comentada en el fichero.
    pub is_enabled: bool,
    pub comment: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Nombre del proyecto al que pertenecía, rellenado justo antes de borrarlo.
    /// Sin esto una huérfana sería un montón de claves sin contexto.
    pub origin_project_name: Option<String>,
    pub origin_project_path: Option<String>,
    pub orphaned_at: Option<String>,
}

/// Estado de un fichero `.env` del proyecto frente a la bóveda.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvFileInfo {
    pub name: String,
    pub path: String,
    /// `.env.example` y compañía: dan la lista de claves esperadas, no valores.
    pub is_template: bool,
    pub size_bytes: u64,
    pub file_var_count: usize,
    pub vault_var_count: usize,
    /// Claves que están en el disco y no en la bóveda: se perderían al borrar.
    pub missing_in_vault: Vec<String>,
    /// Claves con el mismo nombre y distinto valor en disco y en la bóveda.
    pub differing: Vec<String>,
    /// Claves que solo están en la bóveda: aparecerían al escribir el fichero.
    pub only_in_vault: Vec<String>,
}

/// Un grupo de la bóveda global: las variables de un proyecto registrado, o
/// el bloque de las que perdieron el suyo.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVaultGroup {
    /// `None` solo en el grupo de huérfanas.
    pub project_id: Option<String>,
    pub project_name: String,
    pub project_path: Option<String>,
    /// La carpeta sigue estando en el disco. Un proyecto registrado cuyo
    /// volumen no está montado sigue teniendo sus variables aquí: es
    /// precisamente cuando más falta hace poder copiarlas.
    pub available: bool,
    pub secret_count: usize,
    pub vars: Vec<EnvVar>,
}

/// Fotografía completa de la bóveda, con todo lo guardado agrupado por dueño.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVaultSnapshot {
    /// Proyectos por nombre y, siempre al final, las huérfanas.
    pub groups: Vec<EnvVaultGroup>,
    pub total: usize,
    pub orphan_count: usize,
    /// Filas que esta carga acaba de rescatar porque apuntaban a un proyecto
    /// que ya no existe. Es lo que convierte «Actualizar» en algo más que un
    /// recargado de la lista.
    pub reconciled: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEnvVars {
    pub project_id: String,
    pub vars: Vec<EnvVar>,
    pub files: Vec<EnvFileInfo>,
    /// Claves presentes en algún fichero del disco que la bóveda no tiene. Es
    /// el número que justifica el aviso antes de borrar un proyecto.
    pub unprotected_keys: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveEnvVarRequest {
    /// Ausente al crear; presente al editar una fila existente.
    pub id: Option<String>,
    pub project_id: Option<String>,
    pub scope: String,
    pub key: String,
    pub value: String,
    pub is_secret: Option<bool>,
    pub is_enabled: Option<bool>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportEnvRequest {
    pub project_id: String,
    pub scope: String,
    /// Contenido a interpretar. Si es `None` se lee del fichero `scope` en la
    /// carpeta del proyecto; con valor, se importa lo que se haya pegado.
    pub content: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportEnvResult {
    pub scope: String,
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteEnvFileRequest {
    pub project_id: String,
    pub scope: String,
    /// Sobrescribir un `.env` es destructivo, así que la interfaz tiene que
    /// pedirlo explícitamente tras mostrar el resumen.
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteEnvFileResult {
    pub path: String,
    pub scope: String,
    pub written: usize,
    /// Copia del fichero anterior. Se genera siempre que había algo que pisar.
    pub backup_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptEnvVarsRequest {
    pub ids: Vec<String>,
    pub project_id: String,
    pub scope: Option<String>,
}
