use std::path::{Path, PathBuf};

use serde::Serialize;
use uuid::Uuid;

use crate::error::AppResult;

/// Writes `bytes` to `path` atomically: a uniquely named sibling temp file is
/// written first and then renamed over the destination. Prevents truncated
/// files on crashes and makes concurrent writers of the same target safe.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let temp_path = temp_sibling(path);
    std::fs::write(&temp_path, bytes)?;

    if let Err(error) = std::fs::rename(&temp_path, path) {
        // Do not leave a stale temp file behind if the rename was rejected.
        let _ = std::fs::remove_file(&temp_path);
        return Err(error.into());
    }

    Ok(())
}

/// Writes JSON to `path` atomically. See [`write_bytes_atomic`].
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_bytes_atomic(path, &bytes)
}

fn temp_sibling(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(format!(".{}.tmp", Uuid::new_v4().simple()));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct Sample {
        value: u32,
    }

    #[test]
    fn writes_and_replaces_json_atomically() {
        let dir = tempfile::tempdir().expect("temp dir");
        let nested = dir.path().join("nested");
        let path = nested.join("sample.json");

        write_json_atomic(&path, &Sample { value: 1 }).expect("first write");
        write_json_atomic(&path, &Sample { value: 2 }).expect("second write");

        let raw = std::fs::read_to_string(&path).expect("read back");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(parsed["value"], 2);

        let leftovers: Vec<_> = std::fs::read_dir(&nested)
            .expect("read dir")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "no temp files should remain");
    }

    #[test]
    fn writes_raw_bytes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("blob.bin");

        write_bytes_atomic(&path, b"hello").expect("write");
        assert_eq!(std::fs::read(&path).expect("read"), b"hello");
    }
}
