use tauri::State;
use uuid::Uuid;

use crate::core::launch::LaunchStarted;
use crate::error::AppResult;
use crate::state::AppState;

/// Launches an installed instance with the active account. Returns as soon as
/// the game process is spawned; output and exit status stream through
/// `launcher://game-log` and `launcher://game-status` events.
#[tauri::command]
pub async fn launch_instance(id: Uuid, state: State<'_, AppState>) -> AppResult<LaunchStarted> {
    let instance = state.workspace.get_instance(id)?;
    let credentials = state.accounts.resolve_launch_credentials().await?;
    let started = state
        .launcher
        .launch(
            &instance,
            &credentials.account,
            credentials.injector.as_ref(),
        )
        .await?;

    // Persist the launch time after the process is up; a failure here must not
    // report the already running game as failed to launch.
    if let Err(error) = state.workspace.mark_launched(id) {
        tracing::warn!(%error, instance = %id, "failed to persist the last launch time");
    }

    Ok(started)
}
