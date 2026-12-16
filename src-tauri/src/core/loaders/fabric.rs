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

const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
const FABRIC_MAVEN: &str = "https://maven.fabricmc.net/";

#[derive(Debug, Deserialize)]
struct FabricLoaderEntry {
    loader: FabricLoaderInfo,
}

#[derive(Debug, Deserialize)]
struct FabricLoaderInfo {
    version: String,
    #[serde(default)]
    stable: Option<bool>,
}

/// Fabric Meta v2 provider:
/// * versions: `GET /v2/versions/loader/{game_version}`
/// * profile:  `GET /v2/versions/loader/{game_version}/{loader_version}/profile/json`
pub struct FabricProvider;

#[async_trait]
impl LoaderProvider for FabricProvider {
    fn kind(&self) -> LoaderKind {
        LoaderKind::Fabric
    }

    async fn list_versions(&self, mc_version: &str) -> AppResult<Vec<LoaderVersionInfo>> {
        let url = format!("{FABRIC_META}/versions/loader/{mc_version}");
        // Fabric answers HTTP 400 for Minecraft versions it does not support.
        let entries: Vec<FabricLoaderEntry> =
            http::get_json_optional(&url).await?.unwrap_or_default();

        Ok(entries
            .into_iter()
            .map(|entry| LoaderVersionInfo {
                recommended: entry.loader.stable == Some(true),
                stable: entry.loader.stable,
                label: None,
                version: entry.loader.version,
            })
            .collect())
    }

    async fn install(&self, ctx: &LoaderInstallContext<'_>) -> AppResult<LoaderInstallResult> {
        if !super::is_safe_component(ctx.loader_version) {
            return Err(AppError::invalid_input("invalid Fabric loader version"));
        }

        let url = format!(
            "{FABRIC_META}/versions/loader/{}/{}/profile/json",
            ctx.mc_version, ctx.loader_version
        );
        let profile: VersionJson = http::get_json(&url).await?;

        let environment = Environment::current();
        let libraries = resolve_libraries(&profile.libraries, &environment, FABRIC_MAVEN);
        let items: Vec<_> = libraries
            .iter()
            .filter_map(|library| library_download_item(library, &ctx.paths.libraries_dir()))
            .collect();

        let total = items.len() as u64;
        ctx.reporter.update(
            ProgressStage::DownloadingLoader,
            0,
            Some(total),
            Some("Fabric libraries"),
        );
        download::fetch_many(items, DEFAULT_CONCURRENCY, |progress| {
            ctx.reporter.update(
                ProgressStage::DownloadingLoader,
                progress.completed,
                Some(progress.total),
                Some("Fabric libraries"),
            );
        })
        .await?;

        tracing::info!(
            version = ctx.loader_version,
            libraries = libraries.len(),
            "Fabric profile resolved"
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
