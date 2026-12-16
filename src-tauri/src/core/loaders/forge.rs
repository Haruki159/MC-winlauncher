use std::collections::HashMap;

use async_trait::async_trait;
use serde::Deserialize;

use crate::core::http;
use crate::core::instances::LoaderKind;
use crate::core::loaders::installer::{run_installer, InstallerSpec};
use crate::core::loaders::{
    label_for_prefixed_version, parse_maven_metadata_versions, sanitize_key, LoaderInstallContext,
    LoaderInstallResult, LoaderProvider, LoaderVersionInfo,
};
use crate::core::manifest::{resolve_libraries, Environment};
use crate::error::AppResult;

const FORGE_MAVEN: &str = "https://maven.minecraftforge.net";
const FORGE_METADATA_URL: &str =
    "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const FORGE_PROMOTIONS_URL: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";

#[derive(Debug, Deserialize)]
struct ForgePromotions {
    #[serde(default)]
    promos: HashMap<String, String>,
}

/// Legacy Forge provider:
/// * versions: `forge/maven-metadata.xml` filtered by `<mc>-` + `promotions_slim.json`
///   to mark the recommended build,
/// * install: the official `forge-<mc>-<loader>-installer.jar` (Maven version
///   string, e.g. `1.21.4-54.1.22` or `1.7.10-10.13.4.1614-1.7.10`) runs
///   headlessly into `shared/loaders/forge/<key>`.
pub struct ForgeProvider;

#[async_trait]
impl LoaderProvider for ForgeProvider {
    fn kind(&self) -> LoaderKind {
        LoaderKind::Forge
    }

    async fn list_versions(&self, mc_version: &str) -> AppResult<Vec<LoaderVersionInfo>> {
        let (metadata, promotions) = tokio::join!(
            http::get_text(FORGE_METADATA_URL),
            http::get_json::<ForgePromotions>(FORGE_PROMOTIONS_URL)
        );
        let metadata = metadata?;
        let promos = match promotions {
            Ok(promotions) => promotions.promos,
            Err(error) => {
                tracing::warn!(%error, "failed to load Forge promotions; recommended builds will not be marked");
                HashMap::new()
            }
        };

        let prefix = format!("{mc_version}-");
        let mut versions: Vec<String> = parse_maven_metadata_versions(&metadata)
            .into_iter()
            .filter(|version| version.starts_with(&prefix))
            .collect();
        versions.reverse(); // newest first

        let recommended = promos.get(&format!("{mc_version}-recommended"));
        let latest = promos.get(&format!("{mc_version}-latest"));

        Ok(versions
            .into_iter()
            .map(|version| {
                let label = label_for_prefixed_version(&version, mc_version);
                let short = label.as_deref().unwrap_or(version.as_str());
                let is_recommended = match recommended {
                    Some(value) => value == short,
                    None => latest.is_some_and(|value| value == short),
                };
                LoaderVersionInfo {
                    version,
                    label,
                    stable: None,
                    recommended: is_recommended,
                }
            })
            .collect())
    }

    async fn install(&self, ctx: &LoaderInstallContext<'_>) -> AppResult<LoaderInstallResult> {
        let version = ctx.loader_version;
        if !super::is_safe_component(version) {
            return Err(crate::error::AppError::invalid_input(
                "invalid Forge version",
            ));
        }

        let installer_url = format!(
            "{FORGE_MAVEN}/net/minecraftforge/forge/{version}/forge-{version}-installer.jar"
        );
        let key = sanitize_key(version);
        let relative_dir = format!("loaders/forge/{key}");
        let install_dir = ctx.paths.shared_dir().join(&relative_dir);

        let spec = InstallerSpec {
            loader_name: "Forge",
            installer_url,
            installer_file_name: format!("forge-{key}-installer.jar"),
            install_dir: install_dir.clone(),
        };
        let profile = run_installer(ctx, &spec).await?;

        let environment = Environment::current();
        let libraries = resolve_libraries(&profile.libraries, &environment, FORGE_MAVEN);

        // Installer-generated jars (e.g. the patched client jar) precede the vanilla one.
        let mut client_jars = Vec::new();
        if super::is_safe_component(&profile.id) {
            let jar = install_dir
                .join("versions")
                .join(&profile.id)
                .join(format!("{}.jar", profile.id));
            if jar.is_file() {
                client_jars.push(format!(
                    "{relative_dir}/versions/{}/{}.jar",
                    profile.id, profile.id
                ));
            }
        }

        tracing::info!(
            version,
            profile_id = %profile.id,
            libraries = libraries.len(),
            "Forge profile resolved"
        );

        Ok(LoaderInstallResult {
            main_class: profile.main_class,
            arguments: profile.arguments,
            minecraft_arguments: profile.minecraft_arguments,
            libraries,
            library_root: Some(format!("{relative_dir}/libraries")),
            client_jars,
            java_major: None,
        })
    }
}
