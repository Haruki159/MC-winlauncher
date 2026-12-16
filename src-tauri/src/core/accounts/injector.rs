use std::path::PathBuf;

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::core::fs::{write_bytes_atomic, write_json_atomic};
use crate::core::http;
use crate::core::launch::JvmInjector;
use crate::core::util::{checksum_matches, sha256_file_hex, sha256_hex};
use crate::error::{AppError, AppResult};

const LATEST_URL: &str = "https://authlib-injector.yushi.moe/artifact/latest.json";
/// API root passed to authlib-injector; `https://ely.by` points at the real
/// Ely.by metadata endpoint through the `X-Authlib-Injector-Api-Location` header.
const ELYBY_API_ROOT_FOR_AGENT: &str = "ely.by";
/// Ely.by metadata endpoint (also reachable via the ALI redirect from `ely.by`).
const ELYBY_METADATA_URL: &str = "https://account.ely.by/api/authlib-injector";
const JAR_FILE_NAME: &str = "authlib-injector.jar";
const VERSION_FILE_NAME: &str = "installed.json";

#[derive(Debug, Clone, Deserialize)]
struct InjectorRelease {
    version: String,
    download_url: String,
    checksums: InjectorChecksums,
}

#[derive(Debug, Clone, Deserialize)]
struct InjectorChecksums {
    sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InstalledInjector {
    version: String,
    sha256: String,
}

/// Downloads and caches `authlib-injector.jar` and prepares the JVM agent
/// arguments for Ely.by accounts (base64-prefetched Yggdrasil metadata).
pub struct AuthlibInjector {
    dir: PathBuf,
    latest_url: String,
    metadata_url: String,
    api_root: String,
}

impl AuthlibInjector {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_urls(
            dir,
            LATEST_URL,
            ELYBY_METADATA_URL,
            ELYBY_API_ROOT_FOR_AGENT,
        )
    }

    pub fn with_urls(
        dir: impl Into<PathBuf>,
        latest_url: impl Into<String>,
        metadata_url: impl Into<String>,
        api_root: impl Into<String>,
    ) -> Self {
        Self {
            dir: dir.into(),
            latest_url: latest_url.into(),
            metadata_url: metadata_url.into(),
            api_root: api_root.into(),
        }
    }

    pub fn jar_path(&self) -> PathBuf {
        self.dir.join(JAR_FILE_NAME)
    }

    /// Ensures a SHA-256 verified `authlib-injector.jar` is cached locally.
    /// When the update check fails but the jar is already cached, the cached
    /// copy is used so launches stay possible offline.
    pub async fn ensure_jar(&self) -> AppResult<PathBuf> {
        let jar_path = self.jar_path();

        match http::get_json::<InjectorRelease>(&self.latest_url).await {
            Ok(release) => {
                let expected = release.checksums.sha256.trim().to_ascii_lowercase();
                let cached_ok = jar_path.is_file() && {
                    let path = jar_path.clone();
                    let expected = expected.clone();
                    tokio::task::spawn_blocking(move || {
                        sha256_file_hex(&path)
                            .map(|actual| checksum_matches(&actual, &expected))
                            .unwrap_or(false)
                    })
                    .await
                    .unwrap_or(false)
                };

                if !cached_ok {
                    let bytes = http::get_bytes(&release.download_url).await?;
                    if !checksum_matches(&sha256_hex(&bytes), &expected) {
                        return Err(AppError::Other(
                            "Checksum mismatch for the downloaded authlib-injector.jar".into(),
                        ));
                    }
                    let dir = self.dir.clone();
                    let path = jar_path.clone();
                    let installed = InstalledInjector {
                        version: release.version.clone(),
                        sha256: expected,
                    };
                    tokio::task::spawn_blocking(move || -> AppResult<()> {
                        std::fs::create_dir_all(&dir)?;
                        write_bytes_atomic(&path, &bytes)?;
                        write_json_atomic(&dir.join(VERSION_FILE_NAME), &installed)?;
                        Ok(())
                    })
                    .await
                    .map_err(join_error)??;
                    tracing::info!(version = %release.version, "downloaded authlib-injector");
                }

                Ok(jar_path)
            }
            Err(network_error) => {
                if jar_path.is_file() {
                    tracing::warn!(%network_error, "authlib-injector update check failed; using the cached jar");
                    Ok(jar_path)
                } else {
                    Err(AppError::auth(format!(
                        "Could not download authlib-injector for the Ely.by sign-in: {network_error}"
                    )))
                }
            }
        }
    }

    /// Builds the JVM agent for an Ely.by launch: the verified jar, the
    /// `ely.by` API root (resolved by authlib-injector via ALI) and the
    /// Base64-encoded prefetched Yggdrasil metadata.
    pub async fn prepare(&self) -> AppResult<JvmInjector> {
        let jar = self.ensure_jar().await?;

        let metadata = http::get_bytes(&self.metadata_url).await.map_err(|error| {
            AppError::auth(format!(
                "Could not load the Ely.by authlib-injector metadata: {error}"
            ))
        })?;
        let value: serde_json::Value = serde_json::from_slice(&metadata).map_err(|error| {
            AppError::auth(format!(
                "Ely.by returned invalid authlib-injector metadata: {error}"
            ))
        })?;
        if !value.is_object() {
            return Err(AppError::auth(
                "Ely.by returned unexpected authlib-injector metadata",
            ));
        }

        let prefetched = base64::engine::general_purpose::STANDARD.encode(&metadata);
        Ok(JvmInjector {
            jar,
            api_root: self.api_root.clone(),
            prefetched_metadata_base64: prefetched,
        })
    }
}

fn join_error(error: tokio::task::JoinError) -> AppError {
    AppError::Other(format!("Background task failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::spawn_file_server;

    const JAR_BYTES: &[u8] = b"authlib-injector test jar payload";

    fn release_json(sha256: &str) -> String {
        serde_json::json!({
            "build_number": 56,
            "version": "1.2.8",
            "release_time": "2026-07-11T17:14:13Z",
            "download_url": "{{BASE}}/authlib-injector.jar",
            "checksums": { "sha256": sha256 }
        })
        .to_string()
    }

    fn metadata_json() -> String {
        serde_json::json!({
            "meta": { "serverName": "Ely.by", "implementationName": "authlib-injector", "feature.no_mojang_namespace": true },
            "skinDomains": ["ely.by", ".ely.by"],
            "signaturePublickey": "-----BEGIN PUBLIC KEY-----\nMIIB\n-----END PUBLIC KEY-----\n"
        })
        .to_string()
    }

    #[tokio::test]
    async fn ensure_jar_downloads_verifies_and_caches() {
        let dir = tempfile::tempdir().expect("temp dir");
        let release = release_json(&sha256_hex(JAR_BYTES));
        let metadata = metadata_json();
        let server = spawn_file_server(&[
            ("/latest.json", release.as_bytes()),
            ("/authlib-injector.jar", JAR_BYTES),
            ("/metadata", metadata.as_bytes()),
        ])
        .await;

        let injector = AuthlibInjector::with_urls(
            dir.path().join("aj"),
            format!("{}/latest.json", server.base_url),
            format!("{}/metadata", server.base_url),
            "ely.by",
        );

        let jar = injector.ensure_jar().await.expect("downloaded");
        assert!(jar.is_file());
        let count_after_first = server.request_count();

        // Second call still runs the update check but reuses the cached jar
        // instead of downloading it again (exactly one extra request).
        injector.ensure_jar().await.expect("cached");
        assert_eq!(
            server.request_count(),
            count_after_first + 1,
            "the update check runs again, but the jar must not be re-downloaded"
        );
    }

    #[tokio::test]
    async fn ensure_jar_rejects_a_checksum_mismatch() {
        let dir = tempfile::tempdir().expect("temp dir");
        let release = release_json(&sha256_hex(b"different bytes"));
        let server = spawn_file_server(&[
            ("/latest.json", release.as_bytes()),
            ("/authlib-injector.jar", JAR_BYTES),
        ])
        .await;

        let injector = AuthlibInjector::with_urls(
            dir.path().join("aj"),
            format!("{}/latest.json", server.base_url),
            format!("{}/metadata", server.base_url),
            "ely.by",
        );

        let error = injector.ensure_jar().await.expect_err("mismatch must fail");
        assert!(
            error.to_string().contains("Checksum mismatch"),
            "unexpected: {error}"
        );
        assert!(!injector.jar_path().exists());
    }

    #[tokio::test]
    async fn ensure_jar_uses_the_cached_copy_when_the_update_check_fails() {
        let dir = tempfile::tempdir().expect("temp dir");
        let release = release_json(&sha256_hex(JAR_BYTES));
        let server = spawn_file_server(&[
            ("/latest.json", release.as_bytes()),
            ("/authlib-injector.jar", JAR_BYTES),
            ("/metadata", metadata_json().as_bytes()),
        ])
        .await;

        let injector = AuthlibInjector::with_urls(
            dir.path().join("aj"),
            format!("{}/latest.json", server.base_url),
            format!("{}/metadata", server.base_url),
            "ely.by",
        );
        injector.ensure_jar().await.expect("first download");

        // Point the update check at a dead endpoint; the cache is still used.
        let offline = AuthlibInjector::with_urls(
            dir.path().join("aj"),
            format!("{}/gone", server.base_url),
            format!("{}/metadata", server.base_url),
            "ely.by",
        );
        offline.ensure_jar().await.expect("cached jar is used");
    }

    #[tokio::test]
    async fn prepare_builds_javaagent_and_prefetched_arguments() {
        let dir = tempfile::tempdir().expect("temp dir");
        let release = release_json(&sha256_hex(JAR_BYTES));
        let metadata = metadata_json();
        let server = spawn_file_server(&[
            ("/latest.json", release.as_bytes()),
            ("/authlib-injector.jar", JAR_BYTES),
            ("/metadata", metadata.as_bytes()),
        ])
        .await;

        let injector = AuthlibInjector::with_urls(
            dir.path(),
            format!("{}/latest.json", server.base_url),
            format!("{}/metadata", server.base_url),
            "ely.by",
        );

        let config = injector.prepare().await.expect("prepared");
        assert_eq!(config.api_root, "ely.by");
        assert!(config.jar.is_file());

        // Prefetched metadata decodes back to the JSON returned by Ely.by.
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&config.prefetched_metadata_base64)
            .expect("valid base64");
        let parsed: serde_json::Value =
            serde_json::from_slice(&decoded).expect("prefetched metadata is JSON");
        assert_eq!(parsed["meta"]["serverName"], "Ely.by");
        assert_eq!(parsed["skinDomains"][0], "ely.by");
    }

    #[test]
    fn jar_path_is_stable() {
        let injector = AuthlibInjector::new("dir");
        assert_eq!(
            injector.jar_path(),
            std::path::Path::new("dir").join("authlib-injector.jar")
        );
    }
}
