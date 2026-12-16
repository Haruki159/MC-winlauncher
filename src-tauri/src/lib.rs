mod commands;
pub mod core;
pub mod error;
mod logging;
mod state;

use tauri::Manager;

use crate::state::AppState;

pub fn run() {
    // Kept alive for the whole event loop so buffered log lines are flushed.
    let _log_guard = logging::init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        // Restores window size, position and maximized state from the previous
        // run (stored in the app config directory by the plugin).
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            commands::app::app_info,
            commands::instances::list_instances,
            commands::instances::get_instance,
            commands::instances::create_instance,
            commands::instances::update_instance,
            commands::instances::delete_instance,
            commands::instances::set_active_instance,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::system::get_system_info,
            commands::workspace::get_workspace,
            commands::versions::get_version_manifest,
            commands::versions::list_loader_versions,
            commands::versions::install_instance,
            commands::launch::launch_instance,
            commands::accounts::list_accounts,
            commands::accounts::set_active_account,
            commands::accounts::remove_account,
            commands::accounts::refresh_account,
            commands::accounts::add_offline_account,
            commands::accounts::elyby_login,
            commands::accounts::microsoft_start_login,
            commands::accounts::microsoft_complete_login,
            commands::accounts::microsoft_cancel_login,
        ])
        .setup(|app| {
            let state = AppState::initialize(app.handle())?;
            tracing::info!(
                data_dir = %state.paths.root().display(),
                instances = state.workspace.list_instances().len(),
                active_instance = ?state.workspace.settings().active_instance_id,
                "WinLauncher initialized"
            );
            app.manage(state);

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running WinLauncher");
}
