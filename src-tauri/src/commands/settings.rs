use tauri::State;

use crate::core::settings::{Settings, SettingsPatch};
use crate::error::AppResult;
use crate::state::AppState;

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppResult<Settings> {
    Ok(state.workspace.settings())
}

#[tauri::command]
pub fn update_settings(patch: SettingsPatch, state: State<'_, AppState>) -> AppResult<Settings> {
    state.workspace.update_settings(patch)
}
