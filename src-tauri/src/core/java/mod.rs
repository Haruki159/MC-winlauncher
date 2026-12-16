use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::core::events::ProgressStage;
use crate::core::http;
use crate::core::progress::ProgressReporter;
use crate::core::util::{checksum_matches, sha256_file_hex};
use crate::error::{AppError, AppResult};

const ADOPTIUM_API: &str = "https://api.adoptium.net/v3";
const MANAGED_PREFIX: &str = "temurin-";
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Executable name of the Java launcher on the current platform.
pub fn java_executable_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JavaSource {
    /// Found on the host (JAVA_HOME, PATH, vendor directories).
    System,
    /// Downloaded by the launcher into `runtimes/temurin-<major>`.
    Managed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaInstallation {
    /// Path to the console launcher (`java` / `java.exe`).
    pub path: PathBuf,
    pub major: Option<u32>,
    /// Raw version string reported by `java -version` (e.g. `21.0.5`).
    pub version: Option<String>,
    pub source: JavaSource,
    pub vendor: Option<String>,
}

/// Discovers installed JREs/JDKs and installs Eclipse Temurin JREs on demand.
pub struct JavaManager {
    runtimes_dir: PathBuf,
    system_cache: OnceCell<Vec<JavaInstallation>>,
}

impl JavaManager {
    pub fn new(runtimes_dir: impl Into<PathBuf>) -> Self {
        Self {
            runtimes_dir: runtimes_dir.into(),
            system_cache: OnceCell::new(),
        }
    }

    pub fn runtimes_dir(&self) -> &Path {
        &self.runtimes_dir
    }

    /// `runtimes/temurin-<major>`.
    pub fn managed_runtime_dir(&self, major: u32) -> PathBuf {
        self.runtimes_dir.join(format!("{MANAGED_PREFIX}{major}"))
    }

    fn managed_executable(&self, major: u32) -> PathBuf {
        self.managed_runtime_dir(major)
            .join("bin")
            .join(java_executable_name())
    }

    /// System installations, detected once per process.
    pub async fn system_installations(&self) -> &[JavaInstallation] {
        self.system_cache
            .get_or_init(detect_system_javas)
            .await
            .as_slice()
    }

    /// Managed runtimes that are fully present under `runtimes/`.
    pub async fn managed_installations(&self) -> Vec<JavaInstallation> {
        let candidates: Vec<(u32, PathBuf)> = std::fs::read_dir(&self.runtimes_dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let major: u32 = name.strip_prefix(MANAGED_PREFIX)?.parse().ok()?;
                        let executable = entry.path().join("bin").join(java_executable_name());
                        executable.is_file().then_some((major, executable))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let probes = candidates
            .into_iter()
            .map(|(major, executable)| async move {
                let probe = probe_java(&executable).await?;
                if probe.major != Some(major) {
                    tracing::warn!(
                        expected = major,
                        actual = ?probe.major,
                        executable = %executable.display(),
                        "managed Java runtime reports an unexpected major version; ignoring it"
                    );
                    return None;
                }
                Some(managed_installation(executable, probe))
            });
        let mut found: Vec<JavaInstallation> = futures::future::join_all(probes)
            .await
            .into_iter()
            .flatten()
            .collect();
        found.sort_by(|a, b| b.major.cmp(&a.major).then_with(|| a.path.cmp(&b.path)));
        found
    }

    /// All installations: managed runtimes first, then system JVMs.
    pub async fn detect_all(&self) -> Vec<JavaInstallation> {
        let mut all = self.managed_installations().await;
        all.extend(self.system_installations().await.iter().cloned());
        all
    }

    /// Local installation (managed or system) matching `major`, if any.
    pub async fn find_local(&self, major: u32) -> Option<JavaInstallation> {
        let managed = self.managed_executable(major);
        if managed.is_file() {
            if let Some(probe) = probe_java(&managed).await {
                if probe.major == Some(major) {
                    return Some(managed_installation(managed, probe));
                }
            }
        }

        self.system_installations()
            .await
            .iter()
            .find(|installation| installation.major == Some(major))
            .cloned()
    }

    /// Returns a Java installation of the requested major version, downloading
    /// Eclipse Temurin JRE into `runtimes/` when nothing suitable is installed.
    pub async fn ensure(
        &self,
        major: u32,
        reporter: &ProgressReporter,
    ) -> AppResult<JavaInstallation> {
        if let Some(installation) = self.find_local(major).await {
            tracing::debug!(
                major,
                executable = %installation.path.display(),
                source = ?installation.source,
                "using local Java runtime"
            );
            return Ok(installation);
        }

        tracing::info!(
            major,
            "no local Java {major} runtime found; downloading Eclipse Temurin JRE"
        );
        self.install_temurin(major, reporter).await
    }

    async fn install_temurin(
        &self,
        major: u32,
        reporter: &ProgressReporter,
    ) -> AppResult<JavaInstallation> {
        let os = adoptium_os()?;
        let arch = adoptium_arch()?;
        let url = format!(
            "{ADOPTIUM_API}/assets/latest/{major}/hotspot?architecture={arch}&image_type=jre&os={os}&vendor=eclipse"
        );

        reporter.start(
            ProgressStage::DownloadingJava,
            Some(&format!("Resolving Eclipse Temurin {major}")),
        );
        let assets: Vec<AdoptiumAsset> = http::get_json(&url).await?;
        let package = assets
            .into_iter()
            .next()
            .and_then(|asset| asset.binary.package)
            .ok_or_else(|| {
                AppError::Other(format!(
                    "No Eclipse Temurin {major} JRE build is available for {os}/{arch}"
                ))
            })?;

        let cache_dir = self.runtimes_dir.join(".cache");
        tokio::fs::create_dir_all(&cache_dir).await?;
        let archive_name = package
            .name
            .as_deref()
            .map(sanitize_file_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("temurin-{major}.archive"));
        let archive_path = cache_dir.join(archive_name);

        let download_message = format!("Downloading Eclipse Temurin {major}");
        download_archive(
            &package.link,
            &archive_path,
            package.checksum.as_deref(),
            package.size,
            |downloaded, total| {
                reporter.update(
                    ProgressStage::DownloadingJava,
                    downloaded,
                    total,
                    Some(&download_message),
                );
            },
        )
        .await?;

        reporter.update(
            ProgressStage::DownloadingJava,
            1,
            None,
            Some(&format!("Installing Eclipse Temurin {major}")),
        );

        let archive = archive_path.clone();
        let final_dir = self.managed_runtime_dir(major);
        let executable = tokio::task::spawn_blocking(move || {
            extract_runtime_archive(&archive, &final_dir, major)
        })
        .await
        .map_err(join_error)??;
        let _ = tokio::fs::remove_file(&archive_path).await;

        let probe = probe_java(&executable).await.ok_or_else(|| {
            AppError::Other(format!(
                "Downloaded Java runtime at {} cannot be started",
                executable.display()
            ))
        })?;
        if probe.major != Some(major) {
            return Err(AppError::Other(format!(
                "Downloaded Java runtime reports major version {:?}, expected {major}",
                probe.major
            )));
        }

        tracing::info!(
            major,
            executable = %executable.display(),
            version = ?probe.version,
            "installed managed Java runtime"
        );
        Ok(JavaInstallation {
            path: executable,
            major: probe.major,
            version: probe.version,
            source: JavaSource::Managed,
            vendor: Some("Eclipse Temurin".to_owned()),
        })
    }
}

fn managed_installation(executable: PathBuf, probe: JavaProbe) -> JavaInstallation {
    JavaInstallation {
        path: executable,
        major: probe.major,
        version: probe.version,
        source: JavaSource::Managed,
        vendor: Some("Eclipse Temurin".to_owned()),
    }
}

fn join_error(error: tokio::task::JoinError) -> AppError {
    AppError::Other(format!("Background task failed: {error}"))
}

// ---------------------------------------------------------------------------
// Adoptium API
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: AdoptiumBinary,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    #[serde(default)]
    package: Option<AdoptiumPackage>,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackage {
    #[serde(default)]
    checksum: Option<String>,
    link: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    size: Option<u64>,
}

fn adoptium_os_for(os: &str) -> AppResult<&'static str> {
    match os {
        "windows" => Ok("windows"),
        "macos" => Ok("mac"),
        "linux" => Ok("linux"),
        other => Err(AppError::Other(format!(
            "No Eclipse Temurin runtime is available for OS \"{other}\""
        ))),
    }
}

fn adoptium_arch_for(arch: &str) -> AppResult<&'static str> {
    match arch {
        "x86_64" => Ok("x64"),
        "x86" => Ok("x86"),
        "aarch64" => Ok("aarch64"),
        "arm" => Ok("arm"),
        other => Err(AppError::Other(format!(
            "No Eclipse Temurin runtime is available for architecture \"{other}\""
        ))),
    }
}

fn adoptium_os() -> AppResult<&'static str> {
    adoptium_os_for(std::env::consts::OS)
}

fn adoptium_arch() -> AppResult<&'static str> {
    adoptium_arch_for(std::env::consts::ARCH)
}

/// Keeps archive file names to a safe subset (no separators or traversal).
fn sanitize_file_name(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_' | '+') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

async fn download_archive(
    url: &str,
    destination: &Path,
    expected_sha256: Option<&str>,
    expected_size: Option<u64>,
    on_progress: impl Fn(u64, Option<u64>),
) -> AppResult<()> {
    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    // Reuse an already downloaded, verified archive (e.g. after an interrupted extraction).
    if let Some(expected) = expected_sha256 {
        if destination.is_file() {
            let path = destination.to_path_buf();
            let expected = expected.to_owned();
            let valid = tokio::task::spawn_blocking(move || sha256_matches(&path, &expected))
                .await
                .unwrap_or(false);
            if valid {
                on_progress(1, Some(1));
                return Ok(());
            }
        }
    }

    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("archive");
    let temp_path =
        destination.with_file_name(format!(".{file_name}.{}.part", Uuid::new_v4().simple()));

    let result = async {
        let response = http::get(url).await?;
        let progress_total = response.content_length().or(expected_size);
        let mut file = tokio::fs::File::create(&temp_path).await?;
        let mut stream = response.bytes_stream();
        let mut downloaded = 0u64;
        on_progress(0, progress_total);

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| AppError::network(format!("{url}: {error}")))?;
            file.write_all(&chunk).await?;
            downloaded += chunk.len() as u64;
            on_progress(downloaded, progress_total);
        }
        file.flush().await?;
        drop(file);

        if let Some(expected) = expected_sha256 {
            let temp = temp_path.clone();
            let expected = expected.to_owned();
            let actual = tokio::task::spawn_blocking(move || sha256_file_hex(&temp))
                .await
                .map_err(join_error)??;
            if !checksum_matches(&actual, &expected) {
                return Err(AppError::Other(format!(
                    "Checksum mismatch for the Java archive from {url}"
                )));
            }
        }
        if let Some(expected) = expected_size {
            let actual = tokio::fs::metadata(&temp_path).await?.len();
            if actual != expected {
                return Err(AppError::Other(format!(
                    "Size mismatch for the Java archive: expected {expected} bytes, got {actual}"
                )));
            }
        }

        tokio::fs::rename(&temp_path, destination).await?;
        Ok(())
    }
    .await;

    if result.is_err() {
        let _ = tokio::fs::remove_file(&temp_path).await;
    }
    result
}

fn sha256_matches(path: &Path, expected: &str) -> bool {
    crate::core::util::sha256_file_hex(path)
        .map(|actual| checksum_matches(&actual, expected))
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Archive extraction
// ---------------------------------------------------------------------------

/// Extracts `archive` (zip or tar.gz) into `final_dir` (replacing it) and
/// returns the path to the `bin/java` executable. Staging happens in a sibling
/// temp directory so a failed extraction never leaves a half-installed runtime.
fn extract_runtime_archive(archive: &Path, final_dir: &Path, major: u32) -> AppResult<PathBuf> {
    let parent = final_dir
        .parent()
        .ok_or_else(|| AppError::Other("invalid Java runtime directory".to_owned()))?;
    std::fs::create_dir_all(parent)?;

    let staging = parent.join(format!(
        ".staging-{MANAGED_PREFIX}{major}-{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&staging)?;

    let result = (|| -> AppResult<PathBuf> {
        let is_zip = archive
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));
        if is_zip {
            extract_zip_archive(archive, &staging)?;
        } else {
            extract_tar_gz_archive(archive, &staging)?;
        }

        // Archives wrap everything into one top-level directory (jdk-21...-jre/).
        let entries: Vec<PathBuf> = std::fs::read_dir(&staging)?
            .flatten()
            .map(|entry| entry.path())
            .collect();
        let root = match entries.as_slice() {
            [single] if single.is_dir() => single.clone(),
            _ => staging.clone(),
        };

        let executable = root.join("bin").join(java_executable_name());
        if !executable.is_file() {
            return Err(AppError::Other(format!(
                "The Java archive does not contain bin/{}",
                java_executable_name()
            )));
        }

        if final_dir.exists() {
            std::fs::remove_dir_all(final_dir)?;
        }
        std::fs::rename(&root, final_dir)?;
        Ok(final_dir.join("bin").join(java_executable_name()))
    })();

    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

fn extract_zip_archive(archive: &Path, target: &Path) -> AppResult<()> {
    let file = File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|error| {
        AppError::Other(format!("Failed to open {}: {error}", archive.display()))
    })?;

    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|error| {
            AppError::Other(format!("Failed to read {}: {error}", archive.display()))
        })?;
        let Some(relative) = entry.enclosed_name() else {
            tracing::warn!(entry = %entry.name(), "skipping unsafe path in Java archive");
            continue;
        };
        let destination = target.join(&relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&destination)?;
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut output = File::create(&destination)?;
        std::io::copy(&mut entry, &mut output)?;
    }
    Ok(())
}

fn extract_tar_gz_archive(archive: &Path, target: &Path) -> AppResult<()> {
    let file = File::open(archive)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(decoder);
    tar.unpack(target).map_err(|error| {
        AppError::Other(format!("Failed to extract {}: {error}", archive.display()))
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// `java -version` probing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct JavaProbe {
    major: Option<u32>,
    version: Option<String>,
    vendor: Option<String>,
}

async fn probe_java(executable: &Path) -> Option<JavaProbe> {
    let mut command = tokio::process::Command::new(executable);
    command
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = tokio::time::timeout(PROBE_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // `java -version` prints to stderr, but some wrappers/probes print to stdout.
    parse_java_version_output(&stderr).or_else(|| parse_java_version_output(&stdout))
}

fn parse_java_version_output(output: &str) -> Option<JavaProbe> {
    let line = output.lines().find(|line| line.contains("version \""))?;
    let start = line.find('"')? + 1;
    let end = line[start..].find('"')? + start;
    let version = &line[start..end];
    let major = parse_java_major(version)?;
    let vendor = line[..line.find(" version")?].trim();

    Some(JavaProbe {
        major: Some(major),
        version: Some(version.to_owned()),
        vendor: (!vendor.is_empty()).then(|| vendor.to_owned()),
    })
}

/// `21.0.5` -> 21, `17` -> 17, `25-ea` -> 25, legacy `1.8.0_412` -> 8.
fn parse_java_major(version: &str) -> Option<u32> {
    let mut numbers = version
        .split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty());
    let first: u32 = numbers.next()?.parse().ok()?;
    if first == 1 {
        let second: u32 = numbers.next()?.parse().ok()?;
        Some(second)
    } else {
        Some(first)
    }
}

// ---------------------------------------------------------------------------
// System discovery
// ---------------------------------------------------------------------------

async fn detect_system_javas() -> Vec<JavaInstallation> {
    let candidates = tokio::task::spawn_blocking(collect_java_candidates)
        .await
        .unwrap_or_default();

    let probes = candidates.into_iter().map(|path| async move {
        let probe = probe_java(&path).await?;
        Some(JavaInstallation {
            path,
            major: probe.major,
            version: probe.version,
            source: JavaSource::System,
            vendor: probe.vendor,
        })
    });
    let mut installations: Vec<JavaInstallation> = futures::future::join_all(probes)
        .await
        .into_iter()
        .flatten()
        .collect();
    installations.sort_by(|a, b| b.major.cmp(&a.major).then_with(|| a.path.cmp(&b.path)));
    installations
}

fn collect_java_candidates() -> Vec<PathBuf> {
    let mut candidates: BTreeSet<PathBuf> = BTreeSet::new();

    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        push_candidate(
            &mut candidates,
            PathBuf::from(java_home)
                .join("bin")
                .join(java_executable_name()),
        );
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path_var) {
            push_candidate(&mut candidates, directory.join(java_executable_name()));
        }
    }

    if cfg!(windows) {
        let mut bases: Vec<PathBuf> = Vec::new();
        for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(value) = std::env::var_os(variable) {
                bases.push(PathBuf::from(value));
            }
        }
        for base in &bases {
            for vendor in [
                "Java",
                "Eclipse Adoptium",
                "Eclipse Foundation",
                "AdoptOpenJDK",
                "Microsoft",
                "Zulu",
                "BellSoft",
                "Amazon Corretto",
                "Semeru",
            ] {
                scan_vendor_directory(&mut candidates, &base.join(vendor), &[]);
            }
            push_candidate(
                &mut candidates,
                base.join("Android")
                    .join("Android Studio")
                    .join("jbr")
                    .join("bin")
                    .join("java.exe"),
            );
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            scan_vendor_directory(
                &mut candidates,
                &PathBuf::from(local)
                    .join("Programs")
                    .join("Eclipse Adoptium"),
                &[],
            );
        }
    } else if cfg!(target_os = "macos") {
        let mut roots = vec![
            PathBuf::from("/Library/Java/JavaVirtualMachines"),
            PathBuf::from("/System/Library/Java/JavaVirtualMachines"),
        ];
        if let Some(home) = dirs::home_dir() {
            roots.push(
                home.join("Library")
                    .join("Java")
                    .join("JavaVirtualMachines"),
            );
        }
        for root in roots {
            scan_vendor_directory(&mut candidates, &root, &["Contents", "Home"]);
        }
    } else {
        for root in [
            "/usr/lib/jvm",
            "/usr/lib64/jvm",
            "/usr/java",
            "/opt/java",
            "/opt/jdk",
        ] {
            scan_vendor_directory(&mut candidates, Path::new(root), &[]);
        }
        if let Some(home) = dirs::home_dir() {
            scan_vendor_directory(&mut candidates, &home.join(".sdkman/candidates/java"), &[]);
        }
    }

    candidates.into_iter().collect()
}

fn push_candidate(candidates: &mut BTreeSet<PathBuf>, path: PathBuf) {
    if !path.is_file() {
        return;
    }
    match path.canonicalize() {
        Ok(canonical) => {
            candidates.insert(canonical);
        }
        Err(_) => {
            candidates.insert(path);
        }
    }
}

fn scan_vendor_directory(candidates: &mut BTreeSet<PathBuf>, base: &Path, home_suffix: &[&str]) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let directory = entry.path();
        if !directory.is_dir() {
            continue;
        }
        let mut home = directory;
        for part in home_suffix {
            home = home.join(part);
        }
        push_candidate(candidates, home.join("bin").join(java_executable_name()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modern_and_legacy_java_version_output() {
        let modern = "openjdk version \"21.0.5\" 2024-10-15 LTS\nOpenJDK Runtime Environment Temurin-21.0.5+11 (build 21.0.5+11-LTS)\nOpenJDK 64-Bit Server VM Temurin-21.0.5+11 (build 21.0.5+11-LTS, mixed mode, sharing)\n";
        let probe = parse_java_version_output(modern).expect("modern output");
        assert_eq!(probe.major, Some(21));
        assert_eq!(probe.version.as_deref(), Some("21.0.5"));
        assert_eq!(probe.vendor.as_deref(), Some("openjdk"));

        let legacy =
            "java version \"1.8.0_412\"\nJava(TM) SE Runtime Environment (build 1.8.0_412-b08)\n";
        let probe = parse_java_version_output(legacy).expect("legacy output");
        assert_eq!(probe.major, Some(8));
        assert_eq!(probe.version.as_deref(), Some("1.8.0_412"));
        assert_eq!(probe.vendor.as_deref(), Some("java"));

        let ea = "openjdk version \"25-ea\" 2025-09-16\n";
        assert_eq!(
            parse_java_version_output(ea).and_then(|p| p.major),
            Some(25)
        );

        let garbage = "command not found\n";
        assert!(parse_java_version_output(garbage).is_none());
    }

    #[test]
    fn parses_java_major_versions() {
        assert_eq!(parse_java_major("21.0.5"), Some(21));
        assert_eq!(parse_java_major("17"), Some(17));
        assert_eq!(parse_java_major("11.0.24"), Some(11));
        assert_eq!(parse_java_major("1.8.0_412"), Some(8));
        assert_eq!(parse_java_major("1.7.0_80"), Some(7));
        assert_eq!(parse_java_major("25-ea"), Some(25));
        assert_eq!(parse_java_major(""), None);
    }

    #[test]
    fn maps_platforms_to_adoptium_names() {
        assert_eq!(adoptium_os_for("windows").expect("windows"), "windows");
        assert_eq!(adoptium_os_for("macos").expect("macos"), "mac");
        assert_eq!(adoptium_os_for("linux").expect("linux"), "linux");
        assert!(adoptium_os_for("plan9").is_err());

        assert_eq!(adoptium_arch_for("x86_64").expect("x64"), "x64");
        assert_eq!(adoptium_arch_for("x86").expect("x86"), "x86");
        assert_eq!(adoptium_arch_for("aarch64").expect("arm64"), "aarch64");
        assert!(adoptium_arch_for("sparc").is_err());
    }

    #[test]
    fn archive_file_names_are_sanitized() {
        assert_eq!(
            sanitize_file_name("OpenJDK21U-jre_x64_windows_hotspot_21.0.5_11.zip"),
            "OpenJDK21U-jre_x64_windows_hotspot_21.0.5_11.zip"
        );
        assert_eq!(sanitize_file_name("../evil/name.zip"), ".._evil_name.zip");
    }

    #[test]
    fn extracts_zip_runtime_into_final_directory() {
        use std::io::Write;

        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("temurin.zip");
        let executable = format!("jdk-21.0.5+11-jre/bin/{}", java_executable_name());

        let file = File::create(&archive).expect("create zip");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file(&executable, options).expect("java entry");
        writer.write_all(b"binary").expect("write");
        writer
            .start_file("jdk-21.0.5+11-jre/release", options)
            .expect("release entry");
        writer.write_all(b"JAVA_VERSION=21.0.5").expect("write");
        writer.finish().expect("finish zip");

        let final_dir = dir.path().join("runtimes").join("temurin-21");
        let result = extract_runtime_archive(&archive, &final_dir, 21).expect("extract");

        assert_eq!(result, final_dir.join("bin").join(java_executable_name()));
        assert!(result.is_file());
        assert!(final_dir.join("release").is_file());
        // Staging directory is cleaned up.
        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join("runtimes"))
            .expect("read runtimes")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".staging-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn extracts_tar_gz_runtime_into_final_directory() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("temurin.tar.gz");

        {
            let file = File::create(&archive).expect("create archive");
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            let payload = b"#!/bin/sh\necho java\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(
                    &mut header,
                    format!("jdk-21.0.5+11-jre/bin/{}", java_executable_name()),
                    &payload[..],
                )
                .expect("append");
            builder
                .into_inner()
                .expect("finish tar")
                .finish()
                .expect("finish gz");
        }

        let final_dir = dir.path().join("runtimes").join("temurin-21");
        let result = extract_runtime_archive(&archive, &final_dir, 21).expect("extract");

        assert!(result.is_file());
        assert_eq!(
            std::fs::read(&result).expect("read"),
            b"#!/bin/sh\necho java\n"
        );
    }

    #[test]
    fn archive_without_java_executable_is_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("broken.zip");
        {
            let file = File::create(&archive).expect("create zip");
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("jdk/README.txt", zip::write::SimpleFileOptions::default())
                .expect("entry");
            writer.finish().expect("finish");
        }

        let final_dir = dir.path().join("runtimes").join("temurin-21");
        assert!(extract_runtime_archive(&archive, &final_dir, 21).is_err());
        assert!(!final_dir.exists());
    }
}
