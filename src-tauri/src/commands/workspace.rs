use tauri::State;

use crate::core::workspace::WorkspaceSnapshot;
use crate::error::AppResult;
use crate::state::AppState;

/// Initial payload for the UI: instances and settings in a single round trip.
#[tauri::command]
pub fn get_workspace(state: State<'_, AppState>) -> AppResult<WorkspaceSnapshot> {
    Ok(state.workspace.snapshot())
}
