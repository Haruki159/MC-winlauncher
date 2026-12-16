use serde::Serialize;
use tauri::Manager;

use crate::error::AppResult;

/// Static runtime information surfaced to the frontend (About / diagnostics).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub tauri_version: String,
    pub platform: &'static str,
    pub arch: &'static str,
    pub data_dir: Option<String>,
    pub log_level: Option<String>,
}

#[tauri::command]
pub fn app_info(app: tauri::AppHandle) -> AppResult<AppInfo> {
    let package = app.package_info();
    let data_dir = app
        .path()
        .app_data_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());

    Ok(AppInfo {
        name: package.name.to_string(),
        version: package.version.to_string(),
        tauri_version: tauri::VERSION.to_string(),
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        data_dir,
        log_level: std::env::var("RUST_LOG").ok(),
    })
}
