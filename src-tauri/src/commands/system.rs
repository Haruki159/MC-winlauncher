use crate::core::system::{self, SystemInfo};

/// Fresh snapshot of host memory (total and currently available, in MiB).
#[tauri::command]
pub fn get_system_info() -> SystemInfo {
    system::system_info()
}
