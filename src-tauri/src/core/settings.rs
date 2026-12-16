use std::path::{Path, PathBuf};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::fs::write_json_atomic;
use crate::core::util::MIN_MEMORY_MB;
use crate::error::AppResult;

pub const DEFAULT_MEMORY_MB: u32 = 4096;
pub const MAX_MEMORY_MB: u32 = 65_536;

/// Launcher-wide settings persisted in `<data dir>/settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Memory used for new instances when no explicit value is given.
    pub default_memory_mb: u32,
    /// Instance highlighted on Home; always references an existing instance.
    pub active_instance_id: Option<Uuid>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_memory_mb: DEFAULT_MEMORY_MB,
            active_instance_id: None,
        }
    }
}

impl Settings {
    /// Clamps out-of-range values. Returns `true` when something changed.
    fn sanitize(&mut self) -> bool {
        let clamped = self.default_memory_mb.clamp(MIN_MEMORY_MB, MAX_MEMORY_MB);
        let changed = clamped != self.default_memory_mb;
        self.default_memory_mb = clamped;
        changed
    }
}

/// Partial settings update coming from the frontend.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    pub default_memory_mb: Option<u32>,
}

/// Thread-safe settings holder with atomic on-disk persistence.
pub struct SettingsStore {
    path: PathBuf,
    inner: RwLock<Settings>,
}

impl SettingsStore {
    /// Loads settings from `path`. A missing file yields defaults; a corrupt
    /// file is moved aside to `settings.json.bak` so the user can inspect it.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let settings = read_settings(&path);
        Self {
            path,
            inner: RwLock::new(settings),
        }
    }

    pub fn get(&self) -> Settings {
        self.read_guard().clone()
    }

    /// Applies `change` to a copy, persists it, then publishes it in memory.
    /// If writing fails, the in-memory state stays untouched.
    pub fn modify<F>(&self, change: F) -> AppResult<Settings>
    where
        F: FnOnce(&mut Settings),
    {
        let mut guard = self.write_guard();
        let mut next = guard.clone();
        change(&mut next);
        next.sanitize();
        write_json_atomic(&self.path, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    pub fn apply_patch(&self, patch: SettingsPatch) -> AppResult<Settings> {
        self.modify(|settings| {
            if let Some(memory_mb) = patch.default_memory_mb {
                settings.default_memory_mb = memory_mb;
            }
        })
    }

    pub fn set_active_instance(&self, id: Option<Uuid>) -> AppResult<Settings> {
        self.modify(|settings| settings.active_instance_id = id)
    }

    fn read_guard(&self) -> RwLockReadGuard<'_, Settings> {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_guard(&self) -> RwLockWriteGuard<'_, Settings> {
        self.inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn read_settings(path: &Path) -> Settings {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "failed to read settings, using defaults");
            return Settings::default();
        }
    };

    match serde_json::from_str::<Settings>(&raw) {
        Ok(mut settings) => {
            if settings.sanitize() {
                tracing::warn!(
                    path = %path.display(),
                    "settings contained out-of-range values; clamped"
                );
            }
            settings
        }
        Err(error) => {
            let backup = path.with_extension("json.bak");
            tracing::warn!(
                %error,
                path = %path.display(),
                backup = %backup.display(),
                "settings file is corrupted; using defaults"
            );
            if let Err(rename_error) = std::fs::rename(path, &backup) {
                tracing::warn!(%rename_error, "failed to back up corrupted settings");
            }
            Settings::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SettingsStore::load(dir.path().join("settings.json"));

        assert_eq!(store.get(), Settings::default());
    }

    #[test]
    fn patch_is_persisted_and_reloaded() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("settings.json");
        let store = SettingsStore::load(&path);

        let updated = store
            .apply_patch(SettingsPatch {
                default_memory_mb: Some(6144),
            })
            .expect("patch applies");
        assert_eq!(updated.default_memory_mb, 6144);

        let reloaded = SettingsStore::load(&path);
        assert_eq!(reloaded.get().default_memory_mb, 6144);
        assert!(path.is_file());
    }

    #[test]
    fn clamps_memory_into_supported_range() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SettingsStore::load(dir.path().join("settings.json"));

        let low = store
            .apply_patch(SettingsPatch {
                default_memory_mb: Some(1),
            })
            .expect("low memory clamps");
        assert_eq!(low.default_memory_mb, MIN_MEMORY_MB);

        let high = store
            .apply_patch(SettingsPatch {
                default_memory_mb: Some(u32::MAX),
            })
            .expect("high memory clamps");
        assert_eq!(high.default_memory_mb, MAX_MEMORY_MB);
    }

    #[test]
    fn active_instance_roundtrip() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("settings.json");
        let store = SettingsStore::load(&path);
        let id = Uuid::new_v4();

        store.set_active_instance(Some(id)).expect("set active");
        assert_eq!(
            SettingsStore::load(&path).get().active_instance_id,
            Some(id)
        );

        store.set_active_instance(None).expect("clear active");
        assert_eq!(store.get().active_instance_id, None);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_replaced_with_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ definitely not json").expect("write corrupt file");

        let store = SettingsStore::load(&path);

        assert_eq!(store.get(), Settings::default());
        assert!(dir.path().join("settings.json.bak").is_file());
    }
}
