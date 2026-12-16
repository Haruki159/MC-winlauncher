use async_trait::async_trait;
use serde::Deserialize;

use crate::core::download::{self, DEFAULT_CONCURRENCY};
use crate::core::events::ProgressStage;
use crate::core::http;
use crate::core::instances::LoaderKind;
use crate::core::loaders::{
    library_download_item, LoaderInstallContext, LoaderInstallResult, LoaderProvider,
    LoaderVersionInfo,
};
use crate::core::manifest::{resolve_libraries, Environment, VersionJson};
use crate::error::{AppError, AppResult};

const QUILT_META: &str = "https://meta.quiltmc.org/v3";
const QUILT_MAVEN: &str = "https://maven.quiltmc.org/repository/release/";

#[derive(Debug, Deserialize)]
struct QuiltLoaderEntry {
    loader: QuiltLoaderInfo,
}

#[derive(Debug, Deserialize)]
struct QuiltLoaderInfo {
    version: String,
}

/// Quilt Meta v3 provider (API-compatible with Fabric Meta):
/// * versions: `GET /v3/versions/loader/{game_version}`
/// * profile:  `GET /v3/versions/loader/{game_version}/{loader_version}/profile/json`
pub struct QuiltProvider;

#[async_trait]
impl LoaderProvider for QuiltProvider {
    fn kind(&self) -> LoaderKind {
        LoaderKind::Quilt
    }

    async fn list_versions(&self, mc_version: &str) -> AppResult<Vec<LoaderVersionInfo>> {
        let url = format!("{QUILT_META}/versions/loader/{mc_version}");
        let entries: Vec<QuiltLoaderEntry> =
            http::get_json_optional(&url).await?.unwrap_or_default();

        Ok(entries
            .into_iter()
            .map(|entry| LoaderVersionInfo {
                version: entry.loader.version,
                label: None,
                // Quilt Meta does not expose a stability flag.
                stable: None,
                recommended: false,
            })
            .collect())
    }

    async fn install(&self, ctx: &LoaderInstallContext<'_>) -> AppResult<LoaderInstallResult> {
        if !super::is_safe_component(ctx.loader_version) {
            return Err(AppError::invalid_input("invalid Quilt loader version"));
        }

        let url = format!(
            "{QUILT_META}/versions/loader/{}/{}/profile/json",
            ctx.mc_version, ctx.loader_version
        );
        let profile: VersionJson = http::get_json(&url).await?;

        let environment = Environment::current();
        let libraries = resolve_libraries(&profile.libraries, &environment, QUILT_MAVEN);
        let items: Vec<_> = libraries
            .iter()
            .filter_map(|library| library_download_item(library, &ctx.paths.libraries_dir()))
            .collect();

        let total = items.len() as u64;
        ctx.reporter.update(
            ProgressStage::DownloadingLoader,
            0,
            Some(total),
            Some("Quilt libraries"),
        );
        download::fetch_many(items, DEFAULT_CONCURRENCY, |progress| {
            ctx.reporter.update(
                ProgressStage::DownloadingLoader,
                progress.completed,
                Some(progress.total),
                Some("Quilt libraries"),
            );
        })
        .await?;

        tracing::info!(
            version = ctx.loader_version,
            libraries = libraries.len(),
            "Quilt profile resolved"
        );
        Ok(LoaderInstallResult {
            main_class: profile.main_class,
            arguments: profile.arguments,
            minecraft_arguments: profile.minecraft_arguments,
            libraries,
            library_root: None,
            client_jars: Vec::new(),
            java_major: None,
        })
    }
}
