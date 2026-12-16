use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::core::download::{self, DownloadItem};
use crate::core::events::ProgressStage;
use crate::core::http;
use crate::core::loaders::LoaderInstallContext;
use crate::core::manifest::VersionJson;
use crate::error::{AppError, AppResult};

/// Forge/NeoForge installers can take several minutes on a cold cache.
const INSTALLER_TIMEOUT: Duration = Duration::from_secs(15 * 60);

pub(super) struct InstallerSpec<'a> {
    /// Display name used in errors, logs and progress messages ("Forge", "NeoForge").
    pub loader_name: &'a str,
    pub installer_url: String,
    pub installer_file_name: String,
    /// Target directory: `shared/loaders/<kind>/<key>`.
    pub install_dir: PathBuf,
}

/// Runs the official Maven-published installer headlessly
/// (`java -jar installer.jar --installClient <dir>`) and returns the version
/// profile it generated.
///
/// * Concurrent calls are serialized through `ctx.installer_lock` because
///   installer-based loaders share target directories.
/// * An already generated profile is reused without running the installer.
/// * The installer jar is verified against the `.sha1` published next to it.
pub(super) async fn run_installer(
    ctx: &LoaderInstallContext<'_>,
    spec: &InstallerSpec<'_>,
) -> AppResult<VersionJson> {
    let _guard = ctx.installer_lock.lock().await;

    if let Some(profile) = find_installed_profile(&spec.install_dir, ctx.mc_version) {
        tracing::debug!(
            loader = spec.loader_name,
            dir = %spec.install_dir.display(),
            "reusing the already installed loader"
        );
        return Ok(profile);
    }

    // The installer is a Java application; use the Java required by the game version.
    let java = ctx.java.ensure(ctx.java_major, ctx.reporter).await?;

    let cache_dir = ctx.paths.loaders_dir().join(".cache");
    let installer_path = cache_dir.join(&spec.installer_file_name);
    let expected_sha1 = fetch_remote_sha1(&format!("{}.sha1", spec.installer_url)).await;
    let message = format!("{} installer", spec.loader_name);
    ctx.reporter
        .update(ProgressStage::DownloadingLoader, 0, Some(1), Some(&message));
    download::fetch_many(
        vec![DownloadItem {
            url: spec.installer_url.clone(),
            destination: installer_path.clone(),
            sha1: expected_sha1,
            size: None,
        }],
        1,
        |progress| {
            ctx.reporter.update(
                ProgressStage::DownloadingLoader,
                progress.completed,
                Some(progress.total),
                Some(&message),
            );
        },
    )
    .await?;

    // The installer refuses to run without a launcher profile file in the target.
    tokio::fs::create_dir_all(&spec.install_dir).await?;
    let launcher_profiles = spec.install_dir.join("launcher_profiles.json");
    if !launcher_profiles.exists() {
        tokio::fs::write(&launcher_profiles, b"{}").await?;
    }

    let installing = format!("Running the {} installer", spec.loader_name);
    ctx.reporter
        .update(ProgressStage::DownloadingLoader, 0, None, Some(&installing));
    tracing::info!(
        loader = spec.loader_name,
        version = ctx.loader_version,
        dir = %spec.install_dir.display(),
        "running the loader installer"
    );

    let java_executable = java.path.clone();
    let installer = installer_path.clone();
    let install_dir = spec.install_dir.clone();
    let loader_name = spec.loader_name.to_owned();

    let output = tokio::time::timeout(
        INSTALLER_TIMEOUT,
        tokio::task::spawn_blocking(move || {
            Command::new(&java_executable)
                .arg("-Djava.awt.headless=true")
                .arg("-jar")
                .arg(&installer)
                .arg("--installClient")
                .arg(&install_dir)
                .current_dir(&install_dir)
                .stdin(std::process::Stdio::null())
                .output()
        }),
    )
    .await
    .map_err(|_| {
        AppError::Other(format!(
            "The {loader_name} installer timed out after {} minutes",
            INSTALLER_TIMEOUT.as_secs() / 60
        ))
    })?
    .map_err(|error| {
        AppError::Other(format!(
            "Failed to run the {loader_name} installer: {error}"
        ))
    })?
    .map_err(|error| {
        AppError::Other(format!(
            "Failed to start the {loader_name} installer: {error}"
        ))
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() {
        let combined = format!("{stdout}\n{stderr}");
        let tail = tail_lines(&combined, 12);
        tracing::warn!(
            loader = spec.loader_name,
            code = ?output.status.code(),
            "loader installer failed:\n{tail}"
        );
        let code = output
            .status
            .code()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "unknown".to_owned());
        let details = if tail.is_empty() {
            "No output.".to_owned()
        } else {
            format!("Last output:\n{tail}")
        };
        return Err(AppError::Other(format!(
            "The {} installer exited with code {code}. {details}",
            spec.loader_name
        )));
    }

    tracing::debug!(
        loader = spec.loader_name,
        "loader installer finished:\n{}",
        tail_lines(&stdout, 6)
    );

    find_installed_profile(&spec.install_dir, ctx.mc_version).ok_or_else(|| {
        AppError::Other(format!(
            "The {} installer finished but did not produce a version profile in {}",
            spec.loader_name,
            spec.install_dir.display()
        ))
    })
}

/// Looks for a generated version JSON under `<install_dir>/versions/<dir>/*.json`
/// whose `inheritsFrom` matches the requested Minecraft version.
pub(super) fn find_installed_profile(install_dir: &Path, mc_version: &str) -> Option<VersionJson> {
    let versions_dir = install_dir.join("versions");
    let mut directories: Vec<PathBuf> = std::fs::read_dir(versions_dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();

    for directory in directories {
        let Some(folder) = directory.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if folder == mc_version {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&directory) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = std::fs::read(&path) else {
                continue;
            };
            let Ok(profile) = serde_json::from_slice::<VersionJson>(&raw) else {
                continue;
            };
            if profile.main_class.trim().is_empty() {
                continue;
            }
            // Installer-generated profiles inherit from the vanilla version;
            // accept standalone profiles as well (inheritsFrom absent).
            let compatible = match profile.inherits_from.as_deref() {
                Some(parent) => parent == mc_version,
                None => true,
            };
            if compatible {
                return Some(profile);
            }
        }
    }

    None
}

async fn fetch_remote_sha1(url: &str) -> Option<String> {
    let text = http::get_text(url).await.ok()?;
    let value = text.trim();
    (value.len() == 40 && value.chars().all(|character| character.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

fn tail_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(count);
    let mut tail = lines[start..].join("\n");
    const MAX_CHARS: usize = 2000;
    if tail.chars().count() > MAX_CHARS {
        tail = tail
            .chars()
            .skip(tail.chars().count() - MAX_CHARS)
            .collect();
    }
    tail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_generated_profile_that_inherits_from_vanilla() {
        let dir = tempfile::tempdir().expect("temp dir");
        let profile_dir = dir.path().join("versions").join("1.21.4-forge-54.1.22");
        std::fs::create_dir_all(&profile_dir).expect("mkdir");
        std::fs::write(
            profile_dir.join("1.21.4-forge-54.1.22.json"),
            r#"{"id":"1.21.4-forge-54.1.22","inheritsFrom":"1.21.4","mainClass":"cpw.mods.bootstraplauncher.BootstrapLauncher","arguments":{"game":[],"jvm":[]},"libraries":[]}"#,
        )
        .expect("write");

        // A decoy folder for another Minecraft version must be ignored.
        let other_dir = dir.path().join("versions").join("1.20.1-forge-47.2.0");
        std::fs::create_dir_all(&other_dir).expect("mkdir");
        std::fs::write(
            other_dir.join("1.20.1-forge-47.2.0.json"),
            r#"{"id":"1.20.1-forge-47.2.0","inheritsFrom":"1.20.1","mainClass":"other.Main","arguments":{"game":[],"jvm":[]},"libraries":[]}"#,
        )
        .expect("write");

        let found = find_installed_profile(dir.path(), "1.21.4").expect("profile found");
        assert_eq!(found.id, "1.21.4-forge-54.1.22");
        assert_eq!(
            found.main_class,
            "cpw.mods.bootstraplauncher.BootstrapLauncher"
        );
        assert!(find_installed_profile(dir.path(), "1.19.2").is_none());
        assert!(find_installed_profile(&dir.path().join("missing"), "1.21.4").is_none());
    }

    #[test]
    fn tail_lines_keeps_the_last_non_empty_lines() {
        let text = "one\n\ntwo\nthree\nfour";
        assert_eq!(tail_lines(text, 2), "three\nfour");
        assert_eq!(tail_lines("  \n", 3), "");
    }
}
