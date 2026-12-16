use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::instances::{LoaderKind, LAUNCH_PROFILE_FILE};
use crate::core::manifest::{AssetIndexInfo, VersionArguments};
use crate::error::AppResult;

/// Current schema version of `instances/<uuid>/version.json`.
pub const LAUNCH_PROFILE_SCHEMA: u32 = 1;
/// Natives directory relative to the instance directory.
pub const NATIVES_DIR_RELATIVE: &str = ".minecraft/natives";

/// Log4j configuration to pass to the JVM at launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchLogging {
    /// Argument template from the version JSON, e.g. `-Dlog4j.configurationFile=${path}`.
    pub argument: String,
    /// Configuration file path relative to the shared directory.
    pub file: String,
}

/// Fully resolved description of what to launch for an instance.
///
/// Written by the version installer (phase 3) into
/// `instances/<uuid>/version.json` and consumed by `core::launch` (phase 4).
/// All paths are relative: library/asset/client paths to the shared directory,
/// natives to the instance directory, so the layout survives moving the data
/// directory. Rules for arguments are kept verbatim and evaluated at launch.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchProfile {
    pub schema_version: u32,
    pub instance_id: Uuid,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub loader_version: String,
    /// Mojang version type (`release`, `snapshot`, `old_beta`, `old_alpha`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_type: Option<String>,
    pub main_class: String,
    /// Java major version required by the game (and used for loader installers).
    pub java_major: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_index: Option<AssetIndexInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<VersionArguments>,
    /// Legacy argument string (Minecraft <= 1.12.2 and old Forge profiles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minecraft_arguments: Option<String>,
    /// Classpath jars (without client jars), relative to one of `library_roots`.
    #[serde(default)]
    pub classpath: Vec<String>,
    /// Library roots relative to the shared directory, in lookup order.
    #[serde(default)]
    pub library_roots: Vec<String>,
    /// Client jars relative to the shared directory, in classpath order.
    #[serde(default)]
    pub client_jars: Vec<String>,
    /// Natives directory relative to the instance directory.
    pub natives_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logging: Option<LaunchLogging>,
    /// Whether legacy assets (`virtual` / `map_to_resources`) were copied into
    /// `.minecraft/resources` during installation.
    #[serde(default)]
    pub legacy_assets_unpacked: bool,
    /// Epoch milliseconds of the successful installation.
    pub installed_at: u64,
}

impl LaunchProfile {
    /// Path of the launch profile inside an instance directory.
    pub fn path(instance_dir: &Path) -> PathBuf {
        instance_dir.join(LAUNCH_PROFILE_FILE)
    }

    /// Reads `version.json` from an instance directory.
    pub fn read(instance_dir: &Path) -> AppResult<Self> {
        let raw = std::fs::read_to_string(Self::path(instance_dir))?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// Natives directory for an instance directory.
    pub fn natives_dir(&self, instance_dir: &Path) -> PathBuf {
        instance_dir.join(&self.natives_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_profile_roundtrips_through_instance_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let profile = LaunchProfile {
            schema_version: LAUNCH_PROFILE_SCHEMA,
            instance_id: Uuid::new_v4(),
            mc_version: "1.21.4".into(),
            loader: LoaderKind::Fabric,
            loader_version: "0.16.9".into(),
            version_type: Some("release".into()),
            main_class: "net.fabricmc.loader.impl.launch.knot.KnotClient".into(),
            java_major: 21,
            asset_index: Some(AssetIndexInfo {
                id: "19".into(),
                sha1: Some("abc".into()),
                size: Some(10),
                total_size: Some(100),
                url: "https://example.invalid/19.json".into(),
            }),
            arguments: Some(VersionArguments::default()),
            minecraft_arguments: None,
            classpath: vec!["org/ow2/asm/asm/9.10.1/asm-9.10.1.jar".into()],
            library_roots: vec!["libraries".into()],
            client_jars: vec!["versions/1.21.4/1.21.4.jar".into()],
            natives_dir: NATIVES_DIR_RELATIVE.into(),
            logging: Some(LaunchLogging {
                argument: "-Dlog4j.configurationFile=${path}".into(),
                file: "assets/log_configs/client-1.21.2.xml".into(),
            }),
            legacy_assets_unpacked: false,
            installed_at: 1_700_000_000_000,
        };

        let path = LaunchProfile::path(dir.path());
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("version.json")
        );
        crate::core::fs::write_json_atomic(&path, &profile).expect("write profile");

        let restored = LaunchProfile::read(dir.path()).expect("read profile");
        assert_eq!(restored.instance_id, profile.instance_id);
        assert_eq!(restored.main_class, profile.main_class);
        assert_eq!(restored.classpath, profile.classpath);
        assert_eq!(restored.client_jars, profile.client_jars);
        assert_eq!(restored.logging, profile.logging);
        assert_eq!(restored.loader, LoaderKind::Fabric);
        assert_eq!(
            restored.natives_dir(dir.path()),
            dir.path().join(".minecraft").join("natives")
        );
    }

    #[test]
    fn minimal_profile_json_uses_defaults() {
        let profile: LaunchProfile = serde_json::from_str(
            r#"{
                "schemaVersion": 1,
                "instanceId": "8f1c2a4e-6b1d-4f1a-9c3e-2f5b7d8a1c01",
                "mcVersion": "b1.7.3",
                "loader": "vanilla",
                "loaderVersion": "",
                "mainClass": "net.minecraft.launchwrapper.Launch",
                "javaMajor": 8,
                "nativesDir": ".minecraft/natives",
                "installedAt": 1
            }"#,
        )
        .expect("minimal profile parses");

        assert!(profile.classpath.is_empty());
        assert!(profile.library_roots.is_empty());
        assert!(profile.client_jars.is_empty());
        assert!(!profile.legacy_assets_unpacked);
        assert!(profile.arguments.is_none());
    }
}
