use async_trait::async_trait;

use crate::core::http;
use crate::core::instances::LoaderKind;
use crate::core::loaders::installer::{run_installer, InstallerSpec};
use crate::core::loaders::{
    parse_maven_metadata_versions, sanitize_key, LoaderInstallContext, LoaderInstallResult,
    LoaderProvider, LoaderVersionInfo,
};
use crate::core::manifest::{resolve_libraries, Environment};
use crate::error::{AppError, AppResult};

const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases";

struct NeoForgeTarget {
    /// Maven artifact: `neoforge` (1.20.2+) or `forge` (legacy 1.20.1).
    artifact: &'static str,
    /// Version prefix that identifies builds for the Minecraft version.
    prefix: String,
    /// Prefix removed for the display label.
    label_prefix: String,
}

/// Maps a Minecraft version to the NeoForge Maven coordinate scheme:
/// * `1.20.1` -> `net.neoforged:forge` versions `1.20.1-47.1.x`,
/// * `1.<minor>[.<patch>]` (>= 1.20.2) -> `net.neoforged:neoforge` versions
///   `<minor>.<patch|0>.x` (e.g. 1.21.4 -> `21.4.*`),
/// * newer date-style versions such as `26.4` -> `neoforge` versions `26.4.x`.
fn neoforge_target(mc_version: &str) -> Option<NeoForgeTarget> {
    if mc_version == "1.20.1" {
        return Some(NeoForgeTarget {
            artifact: "forge",
            prefix: "1.20.1-".to_owned(),
            label_prefix: "1.20.1-".to_owned(),
        });
    }

    let mut parts = mc_version.split('.');
    let first: u32 = parts.next()?.parse().ok()?;
    let second: u32 = parts.next()?.parse().ok()?;

    if first == 1 {
        if second < 20 {
            return None;
        }
        let patch: u32 = match parts.next() {
            Some(patch) => patch.parse().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        // No NeoForge builds exist for 1.20 / 1.20.1 (the latter uses the `forge` artifact above).
        if second == 20 && patch <= 1 {
            return None;
        }
        let prefix = format!("{second}.{patch}.");
        Some(NeoForgeTarget {
            artifact: "neoforge",
            prefix: prefix.clone(),
            label_prefix: prefix,
        })
    } else {
        // Date-like versioning (e.g. Minecraft 26.4 -> NeoForge 26.4.x).
        if parts.next().is_some() {
            return None;
        }
        let prefix = format!("{first}.{second}.");
        Some(NeoForgeTarget {
            artifact: "neoforge",
            prefix: prefix.clone(),
            label_prefix: prefix,
        })
    }
}

/// NeoForge provider backed by `maven.neoforged.net`:
/// * versions: `net/neoforged/<artifact>/maven-metadata.xml` filtered by the
///   version prefix derived from the Minecraft version,
/// * install: the official `<artifact>-<version>-installer.jar` runs headlessly
///   into `shared/loaders/neoforge/<key>`.
pub struct NeoForgeProvider;

#[async_trait]
impl LoaderProvider for NeoForgeProvider {
    fn kind(&self) -> LoaderKind {
        LoaderKind::NeoForge
    }

    async fn list_versions(&self, mc_version: &str) -> AppResult<Vec<LoaderVersionInfo>> {
        let Some(target) = neoforge_target(mc_version) else {
            return Ok(Vec::new());
        };

        let url = format!(
            "{NEOFORGE_MAVEN}/net/neoforged/{}/maven-metadata.xml",
            target.artifact
        );
        let metadata = http::get_text(&url).await?;

        let mut versions: Vec<String> = parse_maven_metadata_versions(&metadata)
            .into_iter()
            .filter(|version| version.starts_with(&target.prefix))
            .collect();
        versions.reverse(); // newest first

        Ok(versions
            .into_iter()
            .map(|version| {
                let label = version
                    .strip_prefix(&target.label_prefix)
                    .filter(|label| !label.is_empty())
                    .map(str::to_owned);
                LoaderVersionInfo {
                    version,
                    label,
                    stable: None,
                    recommended: false,
                }
            })
            .collect())
    }

    async fn install(&self, ctx: &LoaderInstallContext<'_>) -> AppResult<LoaderInstallResult> {
        let target = neoforge_target(ctx.mc_version).ok_or_else(|| {
            AppError::invalid_input(format!(
                "NeoForge is not available for Minecraft {}",
                ctx.mc_version
            ))
        })?;
        let version = ctx.loader_version;
        if !super::is_safe_component(version) {
            return Err(AppError::invalid_input("invalid NeoForge version"));
        }

        let artifact = target.artifact;
        let installer_url = format!(
            "{NEOFORGE_MAVEN}/net/neoforged/{artifact}/{version}/{artifact}-{version}-installer.jar"
        );
        let key = sanitize_key(version);
        let relative_dir = format!("loaders/neoforge/{key}");
        let install_dir = ctx.paths.shared_dir().join(&relative_dir);

        let spec = InstallerSpec {
            loader_name: "NeoForge",
            installer_url,
            installer_file_name: format!("neoforge-{key}-installer.jar"),
            install_dir: install_dir.clone(),
        };
        let profile = run_installer(ctx, &spec).await?;

        let environment = Environment::current();
        let libraries = resolve_libraries(&profile.libraries, &environment, NEOFORGE_MAVEN);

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
            "NeoForge profile resolved"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_minecraft_versions_to_neoforge_artifacts() {
        let legacy = neoforge_target("1.20.1").expect("1.20.1");
        assert_eq!(legacy.artifact, "forge");
        assert_eq!(legacy.prefix, "1.20.1-");

        let modern = neoforge_target("1.21.4").expect("1.21.4");
        assert_eq!(modern.artifact, "neoforge");
        assert_eq!(modern.prefix, "21.4.");
        assert_eq!(modern.label_prefix, "21.4.");

        let no_patch = neoforge_target("1.21").expect("1.21");
        assert_eq!(no_patch.prefix, "21.0.");

        let v20 = neoforge_target("1.20.4").expect("1.20.4");
        assert_eq!(v20.prefix, "20.4.");

        // New date-style versioning.
        let dated = neoforge_target("26.4").expect("26.4");
        assert_eq!(dated.artifact, "neoforge");
        assert_eq!(dated.prefix, "26.4.");
        assert_eq!(dated.label_prefix, "26.4.");

        assert!(neoforge_target("1.19.4").is_none());
        assert!(neoforge_target("1.20").is_none());
        assert!(neoforge_target("25w45a").is_none());
        assert!(neoforge_target("1.20.1-pre1").is_none());
    }
}
