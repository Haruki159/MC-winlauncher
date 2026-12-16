use tauri::State;
use uuid::Uuid;

use crate::core::instances::{Instance, LoaderKind};
use crate::core::loaders::{self, LoaderVersionInfo};
use crate::core::manifest::VersionManifest;
use crate::error::AppResult;
use crate::state::AppState;

/// Mojang version manifest (cached in memory for a few minutes and on disk for
/// offline fallback).
#[tauri::command]
pub async fn get_version_manifest(state: State<'_, AppState>) -> AppResult<VersionManifest> {
    state.manifest.get_manifest().await
}

/// Loader builds for a Minecraft version (cached briefly in memory).
#[tauri::command]
pub async fn list_loader_versions(
    mc_version: String,
    loader: LoaderKind,
) -> AppResult<Vec<LoaderVersionInfo>> {
    loaders::list_versions(loader, &mc_version).await
}

/// Installs a previously created instance and returns the refreshed record
/// (with `installed = true` once the launch profile exists).
#[tauri::command]
pub async fn install_instance(id: Uuid, state: State<'_, AppState>) -> AppResult<Instance> {
    let instance = state.workspace.get_instance(id)?;
    state.installer.install(&instance).await?;

    let instances = state.workspace.list_instances();
    state.events.instances_changed(&instances);

    state.workspace.get_instance(id)
}
