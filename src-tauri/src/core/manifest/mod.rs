mod assets;
mod library;
mod natives;
mod rules;
mod version;

pub use assets::*;
pub use library::*;
pub use natives::*;
pub use rules::*;
pub use version::*;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::core::fs::{write_bytes_atomic, write_json_atomic};
use crate::core::http;
use crate::core::paths::AppPaths;
use crate::core::util::checksum_matches;
use crate::error::{AppError, AppResult};

/// Official Mojang version manifest (v2).
pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

const MANIFEST_CACHE_FILE: &str = "manifest_v2.json";
/// How long the in-memory manifest stays fresh before refetching.
const MANIFEST_TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<VersionSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

/// One entry of the Mojang manifest. Serialized with `type` (not `kind`) to
/// match both Mojang's JSON and the frontend `VersionSummary` type.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionSummary {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub release_time: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compliance_level: Option<u32>,
}

struct CachedManifest {
    manifest: VersionManifest,
    fetched_at: Instant,
}

/// Loads and caches Mojang metadata.
///
/// * The version manifest is kept in memory for [`MANIFEST_TTL`] and mirrored
///   to `shared/meta/versions/manifest_v2.json` for offline fallback.
/// * Version JSONs are immutable, so they are cached on disk and validated
///   against the manifest SHA-1 before reuse; downloads are verified too.
pub struct ManifestService {
    meta_versions_dir: PathBuf,
    manifest_url: String,
    cached: Mutex<Option<CachedManifest>>,
}

impl ManifestService {
    pub fn new(paths: &AppPaths) -> Self {
        Self::with_manifest_url(paths.meta_versions_dir(), VERSION_MANIFEST_URL)
    }

    pub fn with_manifest_url(meta_versions_dir: PathBuf, manifest_url: impl Into<String>) -> Self {
        Self {
            meta_versions_dir,
            manifest_url: manifest_url.into(),
            cached: Mutex::new(None),
        }
    }

    fn memory_cache(&self) -> Option<VersionManifest> {
        let guard = self
            .cached
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.as_ref().and_then(|cached| {
            (cached.fetched_at.elapsed() < MANIFEST_TTL).then(|| cached.manifest.clone())
        })
    }

    fn store_memory(&self, manifest: VersionManifest) {
        let mut guard = self
            .cached
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(CachedManifest {
            manifest,
            fetched_at: Instant::now(),
        });
    }

    fn manifest_cache_path(&self) -> PathBuf {
        self.meta_versions_dir.join(MANIFEST_CACHE_FILE)
    }

    /// Returns the Mojang version manifest. Falls back to the last cached copy
    /// when the network is unavailable.
    pub async fn get_manifest(&self) -> AppResult<VersionManifest> {
        if let Some(manifest) = self.memory_cache() {
            return Ok(manifest);
        }

        let cache_path = self.manifest_cache_path();
        match http::get_json::<VersionManifest>(&self.manifest_url).await {
            Ok(manifest) => {
                if let Err(error) = write_json_atomic(&cache_path, &manifest) {
                    tracing::warn!(%error, path = %cache_path.display(), "failed to cache the version manifest");
                }
                self.store_memory(manifest.clone());
                Ok(manifest)
            }
            Err(network_error) => {
                let cached = std::fs::read(&cache_path)
                    .ok()
                    .and_then(|raw| serde_json::from_slice::<VersionManifest>(&raw).ok());
                match cached {
                    Some(manifest) => {
                        tracing::warn!(%network_error, "version manifest download failed; using the cached copy");
                        self.store_memory(manifest.clone());
                        Ok(manifest)
                    }
                    None => Err(network_error),
                }
            }
        }
    }

    /// Returns the vanilla version JSON for `version_id`.
    ///
    /// The file is requested from Mojang (or served from the verified disk
    /// cache), checked against the manifest SHA-1, cached, and parsed.
    pub async fn version_json(&self, version_id: &str) -> AppResult<VersionJson> {
        if version_id.is_empty()
            || version_id.contains(['/', '\\'])
            || version_id.contains("..")
            || version_id.chars().any(char::is_control)
        {
            return Err(AppError::invalid_input(format!(
                "invalid Minecraft version id \"{version_id}\""
            )));
        }

        let manifest = self.get_manifest().await?;
        let summary = manifest
            .versions
            .iter()
            .find(|version| version.id == version_id)
            .ok_or_else(|| {
                AppError::not_found(format!(
                    "Minecraft version {version_id} is not present in the version manifest"
                ))
            })?;

        let cache_path = self.meta_versions_dir.join(format!("{version_id}.json"));

        // Immutable version files are reused when they match the manifest hash.
        if let Some(expected) = summary.sha1.as_deref() {
            if let Ok(raw) = std::fs::read(&cache_path) {
                if checksum_matches(&crate::core::util::sha1_hex(&raw), expected) {
                    if let Ok(parsed) = serde_json::from_slice::<VersionJson>(&raw) {
                        return Ok(parsed);
                    }
                }
            }
        }

        let bytes = http::get_bytes(&summary.url).await?;
        if let Some(expected) = summary.sha1.as_deref() {
            if !checksum_matches(&crate::core::util::sha1_hex(&bytes), expected) {
                return Err(AppError::Other(format!(
                    "Checksum mismatch for version {version_id}"
                )));
            }
        }

        if let Err(error) = write_bytes_atomic(&cache_path, &bytes) {
            tracing::warn!(%error, path = %cache_path.display(), "failed to cache version JSON");
        }

        serde_json::from_slice::<VersionJson>(&bytes).map_err(|error| {
            AppError::Other(format!("Invalid version JSON for {version_id}: {error}"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::spawn_file_server;

    const SAMPLE_VERSION: &[u8] = br#"{
        "id": "1.21.4",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 },
        "assets": "19",
        "assetIndex": { "id": "19", "url": "https://example.invalid/19.json" },
        "arguments": {
            "game": ["--username", "${auth_player_name}", {"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"--demo"}],
            "jvm": ["-Djava.library.path=${natives_directory}", {"rules":[{"action":"allow","os":{"name":"windows"}}],"value":"-XX:HeapDumpPath=foo"}]
        },
        "libraries": [
            { "name": "com.example:lib:1.0", "downloads": { "artifact": { "path": "com/example/lib/1.0/lib-1.0.jar", "sha1": "aa", "size": 3, "url": "https://example.invalid/lib.jar" } } }
        ],
        "downloads": { "client": { "sha1": "cc", "size": 10, "url": "https://example.invalid/client.jar" } }
    }"#;

    fn manifest_body(version_sha1: &str, version_path: &str) -> String {
        serde_json::json!({
            "latest": { "release": "1.21.4", "snapshot": "25w01a" },
            "versions": [
                {
                    "id": "1.21.4",
                    "type": "release",
                    "url": format!("{{{{BASE}}}}{version_path}"),
                    "time": "2024-12-03T10:15:30+00:00",
                    "releaseTime": "2024-12-03T10:12:57+00:00",
                    "sha1": version_sha1,
                    "complianceLevel": 1
                },
                {
                    "id": "b1.7.3",
                    "type": "old_beta",
                    "url": "{{BASE}}/missing.json",
                    "time": "2011-07-08T12:00:00+00:00",
                    "releaseTime": "2011-07-08T12:00:00+00:00",
                    "sha1": "0000000000000000000000000000000000000000",
                    "complianceLevel": 1
                }
            ]
        })
        .to_string()
    }

    #[tokio::test]
    async fn manifest_and_version_json_are_cached_and_verified() {
        let dir = tempfile::tempdir().expect("temp dir");
        let meta_dir = dir.path().join("meta");
        let version_sha1 = crate::core::util::sha1_hex(SAMPLE_VERSION);
        let manifest = manifest_body(&version_sha1, "/1.21.4.json");
        let server = spawn_file_server(&[
            ("/manifest.json", manifest.as_bytes()),
            ("/1.21.4.json", SAMPLE_VERSION),
        ])
        .await;

        let service = ManifestService::with_manifest_url(
            meta_dir.clone(),
            format!("{}/manifest.json", server.base_url),
        );

        let loaded = service.get_manifest().await.expect("manifest loads");
        assert_eq!(loaded.latest.release, "1.21.4");
        assert_eq!(loaded.versions.len(), 2);
        assert_eq!(loaded.versions[0].kind, "release");
        assert_eq!(loaded.versions[1].kind, "old_beta");
        assert!(meta_dir.join("manifest_v2.json").is_file());

        // The in-memory copy is used for the second call (no extra request).
        let requests_after_manifest = server.request_count();
        service.get_manifest().await.expect("cached manifest");
        assert_eq!(server.request_count(), requests_after_manifest);

        let version = service.version_json("1.21.4").await.expect("version loads");
        assert_eq!(version.id, "1.21.4");
        assert_eq!(version.main_class, "net.minecraft.client.main.Main");
        assert_eq!(
            version.java_version.as_ref().expect("java").major_version,
            21
        );
        assert_eq!(version.libraries.len(), 1);
        assert_eq!(version.libraries[0].name, "com.example:lib:1.0");
        assert!(meta_dir.join("1.21.4.json").is_file());
        assert_eq!(server.request_count(), requests_after_manifest + 1);

        // A fresh service whose manifest endpoint is unreachable falls back to
        // the cached manifest, and reuses the verified version JSON from disk.
        let requests_before_fresh = server.request_count();
        let fresh = ManifestService::with_manifest_url(
            meta_dir.clone(),
            format!("{}/gone.json", server.base_url),
        );
        let fallback_manifest = fresh.get_manifest().await.expect("disk manifest fallback");
        assert_eq!(fallback_manifest.latest.release, "1.21.4");
        let cached_version = fresh.version_json("1.21.4").await.expect("cached version");
        assert_eq!(cached_version.main_class, "net.minecraft.client.main.Main");
        assert_eq!(
            server.request_count(),
            requests_before_fresh + 1,
            "only the failed manifest request hits the network; the version comes from cache"
        );
    }

    #[tokio::test]
    async fn tampered_version_json_fails_the_checksum_check() {
        let dir = tempfile::tempdir().expect("temp dir");
        let meta_dir = dir.path().join("meta");
        let manifest = manifest_body("1111111111111111111111111111111111111111", "/1.21.4.json");
        let server = spawn_file_server(&[
            ("/manifest.json", manifest.as_bytes()),
            ("/1.21.4.json", SAMPLE_VERSION),
        ])
        .await;
        let service = ManifestService::with_manifest_url(
            meta_dir.clone(),
            format!("{}/manifest.json", server.base_url),
        );

        let error = service
            .version_json("1.21.4")
            .await
            .expect_err("checksum mismatch must fail");
        assert!(
            error.to_string().contains("Checksum mismatch"),
            "unexpected: {error}"
        );
        assert!(!meta_dir.join("1.21.4.json").exists());
    }

    #[tokio::test]
    async fn unknown_or_unsafe_version_ids_are_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manifest = manifest_body(&crate::core::util::sha1_hex(SAMPLE_VERSION), "/1.21.4.json");
        let server = spawn_file_server(&[("/manifest.json", manifest.as_bytes())]).await;
        let service = ManifestService::with_manifest_url(
            dir.path().join("meta"),
            format!("{}/manifest.json", server.base_url),
        );

        let unknown = service
            .version_json("9.9.9")
            .await
            .expect_err("unknown version");
        assert!(
            unknown.to_string().contains("not present"),
            "unexpected: {unknown}"
        );

        let traversal = service
            .version_json("../secret")
            .await
            .expect_err("unsafe id");
        assert!(
            traversal
                .to_string()
                .contains("invalid Minecraft version id"),
            "unexpected: {traversal}"
        );
    }

    #[tokio::test]
    async fn network_failure_without_cache_is_reported() {
        let dir = tempfile::tempdir().expect("temp dir");
        let server = spawn_file_server(&[]).await;
        let service = ManifestService::with_manifest_url(
            dir.path().join("meta"),
            format!("{}/nowhere.json", server.base_url),
        );

        let error = service
            .get_manifest()
            .await
            .expect_err("network error expected");
        assert!(error.to_string().contains("404"), "unexpected: {error}");
    }
}
