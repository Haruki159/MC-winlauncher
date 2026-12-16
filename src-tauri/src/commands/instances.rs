use tauri::State;
use uuid::Uuid;

use crate::core::instances::{CreateInstanceInput, Instance, UpdateInstanceInput};
use crate::core::settings::Settings;
use crate::error::AppResult;
use crate::state::AppState;

#[tauri::command]
pub fn list_instances(state: State<'_, AppState>) -> AppResult<Vec<Instance>> {
    Ok(state.workspace.list_instances())
}

#[tauri::command]
pub fn get_instance(id: Uuid, state: State<'_, AppState>) -> AppResult<Instance> {
    state.workspace.get_instance(id)
}

#[tauri::command]
pub fn create_instance(
    input: CreateInstanceInput,
    state: State<'_, AppState>,
) -> AppResult<Instance> {
    state.workspace.create_instance(input)
}

#[tauri::command]
pub fn update_instance(
    id: Uuid,
    patch: UpdateInstanceInput,
    state: State<'_, AppState>,
) -> AppResult<Instance> {
    state.workspace.update_instance(id, patch)
}

#[tauri::command]
pub fn delete_instance(id: Uuid, state: State<'_, AppState>) -> AppResult<()> {
    state.workspace.delete_instance(id)
}

/// Switches the active instance (`null` clears the selection).
#[tauri::command]
pub fn set_active_instance(id: Option<Uuid>, state: State<'_, AppState>) -> AppResult<Settings> {
    state.workspace.set_active_instance(id)
}
