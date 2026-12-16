use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::core::accounts::Accounts;
use crate::core::events::{EventSink, TauriEvents};
use crate::core::install::Installer;
use crate::core::java::JavaManager;
use crate::core::launch::Launcher;
use crate::core::manifest::ManifestService;
use crate::core::paths::AppPaths;
use crate::core::workspace::Workspace;
use crate::error::AppResult;

/// Managed Tauri state shared by every command.
pub struct AppState {
    pub paths: AppPaths,
    pub events: Arc<dyn EventSink>,
    pub workspace: Workspace,
    pub manifest: Arc<ManifestService>,
    pub installer: Arc<Installer>,
    pub launcher: Arc<Launcher>,
    pub accounts: Arc<Accounts>,
}

impl AppState {
    /// Resolves the data directory, creates the layout and wires the services.
    pub fn initialize(app: &AppHandle) -> AppResult<Self> {
        let paths = AppPaths::new(resolve_data_dir(app));
        paths.ensure_base_dirs()?;

        let events: Arc<dyn EventSink> = Arc::new(TauriEvents::new(app.clone()));
        let workspace = Workspace::initialize(&paths, events.clone())?;
        let manifest = Arc::new(ManifestService::new(&paths));
        let java = Arc::new(JavaManager::new(paths.runtimes_dir()));
        let installer = Arc::new(Installer::new(
            paths.clone(),
            manifest.clone(),
            java.clone(),
            events.clone(),
        ));
        let launcher = Arc::new(Launcher::new(paths.clone(), java, events.clone()));
        let accounts = Arc::new(Accounts::new(&paths, events.clone()));

        Ok(Self {
            paths,
            events,
            workspace,
            manifest,
            installer,
            launcher,
            accounts,
        })
    }
}

/// `<app data dir>` is identifier-based on every platform (Tauri path API).
/// The `dirs` fallback keeps the core usable if that lookup ever fails.
fn resolve_data_dir(app: &AppHandle) -> PathBuf {
    if let Ok(dir) = app.path().app_data_dir() {
        return dir;
    }
    if let Some(dir) = dirs::data_dir() {
        return dir.join("WinLauncher");
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".winlauncher")
}
