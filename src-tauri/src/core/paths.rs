use std::path::{Path, PathBuf};

use crate::error::AppResult;

const SETTINGS_FILE: &str = "settings.json";
const INSTANCES_DIR: &str = "instances";
const SHARED_DIR: &str = "shared";
const RUNTIMES_DIR: &str = "runtimes";

/// Layout of the launcher data directory. Every core module resolves its
/// locations through this struct, so nothing hardcodes platform paths.
///
/// ```text
/// <app data dir>/
///   settings.json
///   accounts.json                          # accounts + active account (no secrets)
///   secrets/<account-id>.json              # token fallback when no OS keychain
///   instances/<uuid>/instance.json
///   instances/<uuid>/version.json          # resolved launch profile
///   instances/<uuid>/.minecraft/{mods,saves,config,resourcepacks}
///   instances/<uuid>/.minecraft/natives/   # extracted native libraries
///   shared/
///     meta/versions/manifest_v2.json       # cached Mojang version manifest
///     meta/versions/<id>.json              # cached version JSONs
///     versions/<id>/<id>.jar               # client jars
///     libraries/<maven path>               # libraries (vanilla + Fabric/Quilt)
///     assets/indexes/<id>.json             # asset indexes
///     assets/objects/<xx>/<sha1>           # asset objects
///     assets/log_configs/<file>            # log4j configuration
///     loaders/<kind>/<key>/                # Forge / NeoForge installer targets
///     authlib-injector/                    # cached authlib-injector jar
///   runtimes/temurin-<major>/              # managed Java runtimes
/// ```
#[derive(Debug, Clone)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join(SETTINGS_FILE)
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.root.join("accounts.json")
    }

    /// Fallback directory for token secrets when the OS keychain is unavailable.
    pub fn secrets_dir(&self) -> PathBuf {
        self.root.join("secrets")
    }

    pub fn instances_dir(&self) -> PathBuf {
        self.root.join(INSTANCES_DIR)
    }

    pub fn shared_dir(&self) -> PathBuf {
        self.root.join(SHARED_DIR)
    }

    pub fn runtimes_dir(&self) -> PathBuf {
        self.root.join(RUNTIMES_DIR)
    }

    /// Cached Mojang metadata (`shared/meta/versions`).
    pub fn meta_versions_dir(&self) -> PathBuf {
        self.shared_dir().join("meta").join("versions")
    }

    /// Client jars: `shared/versions/<id>/<id>.jar`.
    pub fn versions_dir(&self) -> PathBuf {
        self.shared_dir().join("versions")
    }

    /// Shared library root: `shared/libraries/<maven path>`.
    pub fn libraries_dir(&self) -> PathBuf {
        self.shared_dir().join("libraries")
    }

    /// Shared assets root (`indexes/`, `objects/`, `log_configs/`).
    pub fn assets_dir(&self) -> PathBuf {
        self.shared_dir().join("assets")
    }

    pub fn assets_indexes_dir(&self) -> PathBuf {
        self.assets_dir().join("indexes")
    }

    pub fn assets_objects_dir(&self) -> PathBuf {
        self.assets_dir().join("objects")
    }

    /// Directory for the log4j configuration referenced by the launch profile.
    pub fn log_configs_dir(&self) -> PathBuf {
        self.assets_dir().join("log_configs")
    }

    /// Installer-based loader targets (Forge / NeoForge): `shared/loaders/...`.
    pub fn loaders_dir(&self) -> PathBuf {
        self.shared_dir().join("loaders")
    }

    /// Cached `authlib-injector.jar` for Ely.by accounts.
    pub fn authlib_injector_dir(&self) -> PathBuf {
        self.shared_dir().join("authlib-injector")
    }

    /// Creates the directory skeleton if it does not exist yet.
    pub fn ensure_base_dirs(&self) -> AppResult<()> {
        for dir in [
            self.root().to_path_buf(),
            self.instances_dir(),
            self.shared_dir(),
            self.runtimes_dir(),
        ] {
            std::fs::create_dir_all(&dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_are_relative_to_the_root() {
        let paths = AppPaths::new("winlauncher-test-root");

        assert_eq!(
            paths.settings_file(),
            Path::new("winlauncher-test-root").join("settings.json")
        );
        assert_eq!(
            paths.accounts_file(),
            Path::new("winlauncher-test-root").join("accounts.json")
        );
        assert_eq!(
            paths.instances_dir(),
            Path::new("winlauncher-test-root").join("instances")
        );
        assert_eq!(
            paths.libraries_dir(),
            Path::new("winlauncher-test-root")
                .join("shared")
                .join("libraries")
        );
        assert_eq!(
            paths.meta_versions_dir(),
            Path::new("winlauncher-test-root")
                .join("shared")
                .join("meta")
                .join("versions")
        );
        assert_eq!(
            paths.assets_objects_dir(),
            Path::new("winlauncher-test-root")
                .join("shared")
                .join("assets")
                .join("objects")
        );
        assert_eq!(
            paths.authlib_injector_dir(),
            Path::new("winlauncher-test-root")
                .join("shared")
                .join("authlib-injector")
        );
    }

    #[test]
    fn ensure_base_dirs_creates_the_skeleton() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path().join("data"));

        paths.ensure_base_dirs().expect("base dirs");

        assert!(paths.root().is_dir());
        assert!(paths.instances_dir().is_dir());
        assert!(paths.shared_dir().is_dir());
        assert!(paths.runtimes_dir().is_dir());
    }
}
