//! Cuenta de GitHub, catálogo de repositorios, clonado y liberación de espacio.
use crate::domain::{CloneRepoRequest, GitHubAccountStatus, GitHubRepo, Project, SafeOffloadResult};
use crate::{github, AppState, GITHUB_TOKEN_KEY};
use std::path::Path;

#[tauri::command(async)]
pub fn get_github_status(custom_token: Option<String>, state: tauri::State<'_, AppState>) -> Result<GitHubAccountStatus, String> {
    let token = state.github_token(custom_token.as_deref());
    github::GitHubService::get_account_status(token.as_deref())
}

/// Cuenta y catálogo tal como los devolvió GitHub la última vez.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubCache {
    pub status: GitHubAccountStatus,
    pub repos: Vec<GitHubRepo>,
    pub saved_at: String,
}

#[tauri::command(async)]
pub fn get_github_cache(state: tauri::State<'_, AppState>) -> Result<Option<GitHubCache>, String> {
    let saved = state.with_storage(|db| db.get_setting(crate::GITHUB_CACHE_KEY))?;
    Ok(saved.and_then(|json| serde_json::from_str(&json).ok()))
}

#[tauri::command(async)]
pub fn save_github_token(token: String, state: tauri::State<'_, AppState>) -> Result<GitHubAccountStatus, String> {
    state.with_storage(|db| db.set_setting(GITHUB_TOKEN_KEY, &token))?;
    // Lo guardado puede ser de otra cuenta.
    state.with_storage(|db| db.set_setting(crate::GITHUB_CACHE_KEY, ""))?;
    github::GitHubService::get_account_status(Some(&token))
}

#[tauri::command(async)]
pub fn list_github_repos(custom_token: Option<String>, state: tauri::State<'_, AppState>) -> Result<Vec<GitHubRepo>, String> {
    let token = state.github_token(custom_token.as_deref());
    let local_projects = state.with_storage(|db| db.list_projects())?;
    let repos = github::GitHubService::list_repos(token.as_deref(), &local_projects)?;
    // La copia es solo una comodidad: si no se puede guardar, no se avisa.
    if let Ok(status) = github::GitHubService::get_account_status(token.as_deref()) {
        let cache = GitHubCache { status, repos, saved_at: chrono::Utc::now().to_rfc3339() };
        if let Ok(json) = serde_json::to_string(&cache) {
            let _ = state.with_storage(|db| db.set_setting(crate::GITHUB_CACHE_KEY, &json));
        }
        return Ok(cache.repos);
    }
    Ok(repos)
}

#[tauri::command(async)]
pub fn clone_github_repo(request: CloneRepoRequest, state: tauri::State<'_, AppState>) -> Result<Project, String> {
    // El bloqueo se libera antes de clonar: `git clone` puede tardar minutos y
    // mantener el mutex dejaba congelado todo el resto del panel mientras tanto.
    let local_projects = state.with_storage(|db| db.list_projects())?;
    let token = state.github_token(None);
    let project = github::GitHubService::clone_and_register(
        &request.repo_name,
        &request.clone_url,
        request.is_private,
        token.as_deref(),
        request.target_path.as_deref(),
        &local_projects,
    )?;
    state.with_storage(|db| db.insert_project(&project))?;
    Ok(project)
}

#[tauri::command(async)]
pub fn safe_offload_project(project_id: String, force: bool, app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<SafeOffloadResult, String> {
    let project = state.with_storage(|db| db.get_project(&project_id))?;
    if state.processes.get(&project_id).is_some() {
        let _ = state.processes.stop(&app, &state.storage, &project_id);
    }
    let path = Path::new(&project.canonical_path);
    github::GitHubService::safe_offload_project(path, force)?;
    // Con `force` la comprobación de ficheros ignorados se salta, así que un
    // `.env` que no está en GitHub se va con la carpeta: las variables que
    // hubiera en la bóveda son lo único que queda de él.
    let _ = state.with_storage(|db| db.stamp_env_var_origin(&project_id));
    state.with_storage(|db| db.delete_project(&project_id))?;
    Ok(SafeOffloadResult {
        success: true,
        project_id,
        project_name: project.name,
        message: "Proyecto archivado y carpeta local liberada de forma segura.".to_string(),
    })
}
