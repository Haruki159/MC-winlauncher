mod fabric;
mod forge;
mod installer;
mod neoforge;
mod quilt;
mod vanilla;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::Serialize;
use tokio::sync::Mutex as AsyncMutex;

use crate::core::download::DownloadItem;
use crate::core::instances::LoaderKind;
use crate::core::java::JavaManager;
use crate::core::manifest::{ResolvedLibrary, VersionArguments};
use crate::core::paths::AppPaths;
use crate::core::progress::ProgressReporter;
use crate::error::AppResult;

pub use fabric::FabricProvider;
pub use forge::ForgeProvider;
pub use neoforge::NeoForgeProvider;
pub use quilt::QuiltProvider;
pub use vanilla::VanillaProvider;

/// How long loader version lists are cached in memory.
const LOADER_LIST_TTL: Duration = Duration::from_secs(5 * 60);

/// A selectable loader build for a specific Minecraft version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoaderVersionInfo {
    /// Identifier passed back when installing (e.g. `0.16.9`, `1.21.4-54.1.22`).
    pub version: String,
    /// Display label when it differs from `version` (Forge/NeoForge legacy naming).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Loader-reported stability flag (Fabric); `None` when the source has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stable: Option<bool>,
    /// Recommended / promoted build for this Minecraft version when known.
    pub recommended: bool,
}

/// Everything a provider needs to install a loader for one instance.
pub struct LoaderInstallContext<'a> {
    pub mc_version: &'a str,
    pub loader_version: &'a str,
    /// Java major required by the Minecraft version (also used to run installers).
    pub java_major: u32,
    pub paths: &'a AppPaths,
    pub java: &'a JavaManager,
    pub reporter: &'a ProgressReporter,
    /// Serializes installer-based loaders that share a target directory.
    pub installer_lock: &'a AsyncMutex<()>,
}

/// Launch-relevant overlay produced by a loader installation.
#[derive(Debug, Clone, Default)]
pub struct LoaderInstallResult {
    pub main_class: String,
    pub arguments: Option<VersionArguments>,
    pub minecraft_arguments: Option<String>,
    /// Filtered for the current platform: classpath jars and native archives.
    pub libraries: Vec<ResolvedLibrary>,
    /// Loader library root relative to the shared directory, when separate
    /// from `shared/libraries` (Forge / NeoForge installer targets).
    pub library_root: Option<String>,
    /// Extra client jars relative to the shared directory, placed before the
    /// vanilla client jar on the classpath.
    pub client_jars: Vec<String>,
    pub java_major: Option<u32>,
}

#[async_trait]
pub trait LoaderProvider: Send + Sync {
    fn kind(&self) -> LoaderKind;

    /// Loader builds for `mc_version`, newest first.
    async fn list_versions(&self, mc_version: &str) -> AppResult<Vec<LoaderVersionInfo>>;

    /// Downloads/installs loader artifacts and returns the launch overlay.
    async fn install(&self, ctx: &LoaderInstallContext<'_>) -> AppResult<LoaderInstallResult>;
}

pub fn provider(kind: LoaderKind) -> Box<dyn LoaderProvider> {
    match kind {
        LoaderKind::Vanilla => Box::new(VanillaProvider),
        LoaderKind::Fabric => Box::new(FabricProvider),
        LoaderKind::Quilt => Box::new(QuiltProvider),
        LoaderKind::Forge => Box::new(ForgeProvider),
        LoaderKind::NeoForge => Box::new(NeoForgeProvider),
    }
}

type LoaderListCache = Mutex<HashMap<(LoaderKind, String), (Instant, Vec<LoaderVersionInfo>)>>;

/// Loader versions for a Minecraft version, with a short-lived in-memory cache
/// so switching between loaders in the UI stays snappy.
pub async fn list_versions(
    kind: LoaderKind,
    mc_version: &str,
) -> AppResult<Vec<LoaderVersionInfo>> {
    if kind == LoaderKind::Vanilla {
        return Ok(Vec::new());
    }

    static CACHE: OnceLock<LoaderListCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (kind, mc_version.to_owned());

    let cached = cache
        .lock()
        .ok()
        .and_then(|guard| guard.get(&key).cloned())
        .filter(|(fetched_at, _)| fetched_at.elapsed() < LOADER_LIST_TTL)
        .map(|(_, versions)| versions);
    if let Some(versions) = cached {
        return Ok(versions);
    }

    let versions = provider(kind).list_versions(mc_version).await?;
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, (Instant::now(), versions.clone()));
    }
    Ok(versions)
}

/// Download descriptor for a resolved library that has a URL.
pub(crate) fn library_download_item(
    library: &ResolvedLibrary,
    libraries_dir: &Path,
) -> Option<DownloadItem> {
    let url = library.url.clone()?;
    Some(DownloadItem {
        url,
        destination: libraries_dir.join(&library.path),
        sha1: library.sha1.clone(),
        size: library.size,
    })
}

/// `1.21.4-54.1.22` with mc `1.21.4` -> `54.1.22`;
/// `1.7.10-10.13.4.1614-1.7.10` with mc `1.7.10` -> `10.13.4.1614`.
pub(crate) fn label_for_prefixed_version(version: &str, mc_version: &str) -> Option<String> {
    let rest = version.strip_prefix(&format!("{mc_version}-"))?;
    let suffix = format!("-{mc_version}");
    let label = rest.strip_suffix(&suffix).unwrap_or(rest);
    (!label.is_empty()).then(|| label.to_owned())
}

/// Extracts `<version>` values from a Maven `maven-metadata.xml` document
/// (kept in document order, which is ascending for Maven repositories).
pub(crate) fn parse_maven_metadata_versions(xml: &str) -> Vec<String> {
    xml.split("<version>")
        .skip(1)
        .filter_map(|chunk| chunk.split("</version>").next())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect()
}

/// Keeps installer directory names to a safe subset (no separators).
pub(crate) fn sanitize_key(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_' | '+') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

/// Relative path segment check for ids coming from remote metadata.
pub(crate) fn is_safe_component(value: &str) -> bool {
    !value.is_empty()
        && !value.contains(['/', '\\'])
        && !value.contains("..")
        && !value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_strip_minecraft_version_prefix_and_suffix() {
        assert_eq!(
            label_for_prefixed_version("1.21.4-54.1.22", "1.21.4").as_deref(),
            Some("54.1.22")
        );
        assert_eq!(
            label_for_prefixed_version("1.7.10-10.13.4.1614-1.7.10", "1.7.10").as_deref(),
            Some("10.13.4.1614")
        );
        assert_eq!(label_for_prefixed_version("1.21.4-54.1.22", "1.20.1"), None);
    }

    #[test]
    fn maven_metadata_parsing_keeps_order_and_ignores_other_tags() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<metadata>
  <groupId>net.minecraftforge</groupId>
  <artifactId>forge</artifactId>
  <versioning>
    <latest>1.21.4-54.1.22</latest>
    <release>1.21.4-54.1.22</release>
    <versions>
      <version>1.21.4-54.1.20</version>
      <version>1.21.4-54.1.21</version>
      <version>1.21.4-54.1.22</version>
    </versions>
    <lastUpdated>20260101000000</lastUpdated>
  </versioning>
</metadata>"#;
        assert_eq!(
            parse_maven_metadata_versions(xml),
            vec!["1.21.4-54.1.20", "1.21.4-54.1.21", "1.21.4-54.1.22"]
        );
    }

    #[test]
    fn keys_and_components_are_sanitized() {
        assert_eq!(sanitize_key("1.21.4-54.1.22"), "1.21.4-54.1.22");
        assert_eq!(sanitize_key("../evil/name"), ".._evil_name");
        assert!(is_safe_component("1.20.1-forge-47.2.0"));
        assert!(!is_safe_component("../escape"));
        assert!(!is_safe_component("a/b"));
        assert!(!is_safe_component(""));
    }
}
