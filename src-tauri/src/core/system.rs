use serde::Serialize;
use sysinfo::System;

/// Snapshot of host memory, used by the Memory widget and by validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub total_memory_mb: u64,
    pub available_memory_mb: u64,
}

pub fn system_info() -> SystemInfo {
    let mut system = System::new();
    system.refresh_memory();

    SystemInfo {
        total_memory_mb: bytes_to_mb(system.total_memory()),
        available_memory_mb: bytes_to_mb(system.available_memory()),
    }
}

/// Total physical memory in MiB, never below 1 GiB so instance limits stay sane.
pub fn total_memory_mb() -> u32 {
    let total = system_info().total_memory_mb.max(1024);
    u32::try_from(total).unwrap_or(u32::MAX)
}

fn bytes_to_mb(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_plausible_host_memory() {
        let info = system_info();
        assert!(
            info.total_memory_mb >= 1024,
            "host should have at least 1 GiB RAM"
        );
        assert!(info.available_memory_mb <= info.total_memory_mb);
        assert!(total_memory_mb() >= 1024);
    }
}
