use tauri::State;
use uuid::Uuid;

use crate::core::accounts::{Account, AccountsSnapshot, DeviceCodeInfo};
use crate::error::AppResult;
use crate::state::AppState;

/// Accounts + active account, broadcast on `launcher://accounts-changed` after
/// every mutation.
#[tauri::command]
pub fn list_accounts(state: State<'_, AppState>) -> AppResult<AccountsSnapshot> {
    Ok(state.accounts.snapshot())
}

#[tauri::command]
pub fn set_active_account(
    id: Option<Uuid>,
    state: State<'_, AppState>,
) -> AppResult<AccountsSnapshot> {
    state.accounts.set_active(id)
}

#[tauri::command]
pub fn remove_account(id: Uuid, state: State<'_, AppState>) -> AppResult<AccountsSnapshot> {
    state.accounts.remove_account(id)
}

/// Adds a local offline-mode account (UUID from `OfflinePlayer:<nickname>`)
/// and makes it active. No password or token is involved.
#[tauri::command]
pub fn add_offline_account(username: String, state: State<'_, AppState>) -> AppResult<Account> {
    state.accounts.add_offline_account(&username)
}

/// Refreshes the account session (Microsoft refresh token chain / Ely.by
/// validate+refresh) and returns the updated public account.
#[tauri::command]
pub async fn refresh_account(id: Uuid, state: State<'_, AppState>) -> AppResult<Account> {
    state.accounts.refresh_account(id).await
}

/// Ely.by sign-in with login (username/email) and password.
#[tauri::command]
pub async fn elyby_login(
    username: String,
    password: String,
    state: State<'_, AppState>,
) -> AppResult<Account> {
    state.accounts.login_elyby(&username, &password).await
}

/// Starts the Microsoft Device Code Flow and returns the code for the UI.
#[tauri::command]
pub async fn microsoft_start_login(state: State<'_, AppState>) -> AppResult<DeviceCodeInfo> {
    state.accounts.start_microsoft_login().await
}

/// Polls the token endpoint until the user finishes signing in, then completes
/// the Xbox Live → XSTS → Minecraft chain and stores the account.
#[tauri::command]
pub async fn microsoft_complete_login(state: State<'_, AppState>) -> AppResult<Account> {
    state.accounts.complete_microsoft_login().await
}

/// Cancels an in-flight Microsoft sign-in (best effort).
#[tauri::command]
pub fn microsoft_cancel_login(state: State<'_, AppState>) {
    state.accounts.cancel_microsoft_login();
}
