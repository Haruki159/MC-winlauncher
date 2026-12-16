use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::rules::{rules_allow, Environment, Rule};
use super::version::DownloadInfo;

/// Default Maven repository for Mojang libraries.
pub const VANILLA_LIBRARIES_URL: &str = "https://libraries.minecraft.net/";
/// Default exclusions when a native archive has no `extract` section.
pub const DEFAULT_NATIVE_EXCLUDES: [&str; 1] = ["META-INF/"];

/// Library entry as it appears in version JSONs (Mojang and loader profiles).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub name: String,
    /// Maven repository base URL for loader libraries that have no `downloads`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<LibraryDownloads>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<Rule>>,
    /// Legacy natives mapping: OS name -> classifier template (e.g. `natives-windows-${arch}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub natives: Option<HashMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract: Option<ExtractRules>,
    /// Checksum/size of the main artifact, provided by Fabric meta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryDownloads {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<DownloadInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classifiers: Option<HashMap<String, DownloadInfo>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractRules {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryKind {
    /// Regular jar that goes onto the launch classpath.
    Classpath,
    /// Native archive that is extracted into the natives directory.
    Native { excludes: Vec<String> },
}

impl LibraryKind {
    pub fn is_native(&self) -> bool {
        matches!(self, Self::Native { .. })
    }
}

/// A library after rule evaluation for the current platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLibrary {
    /// Original (or native-qualified) library name, useful for diagnostics.
    pub name: String,
    /// Maven-relative path, e.g. `org/ow2/asm/asm/9.10.1/asm-9.10.1.jar`.
    pub path: String,
    /// Absolute download URL when known.
    pub url: Option<String>,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub kind: LibraryKind,
    /// Whether the jar must also be placed on the launch classpath.
    /// Regular libraries and modern `natives-<platform>` jars (which LWJGL 3
    /// loads from classpath resources) are on the classpath; legacy native
    /// classifiers (LWJGL 2, jinput, ...) are only extracted.
    pub on_classpath: bool,
}

/// Parsed Maven coordinate: `group:artifact:version[:classifier][@extension]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MavenCoordinate {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub classifier: Option<String>,
    pub extension: String,
}

impl MavenCoordinate {
    pub fn parse(name: &str) -> Option<Self> {
        let (coordinates, extension) = match name.split_once('@') {
            Some((coordinates, extension)) => (coordinates, extension.to_owned()),
            None => (name, "jar".to_owned()),
        };

        let mut parts = coordinates.split(':');
        let group = parts.next()?.trim();
        let artifact = parts.next()?.trim();
        let version = parts.next()?.trim();
        let classifier = parts
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if group.is_empty() || artifact.is_empty() || version.is_empty() || parts.next().is_some() {
            return None;
        }

        Some(Self {
            group: group.to_owned(),
            artifact: artifact.to_owned(),
            version: version.to_owned(),
            classifier: classifier.map(str::to_owned),
            extension,
        })
    }

    /// Relative path inside a Maven repository / `libraries` directory.
    pub fn path(&self) -> String {
        let mut path = format!(
            "{}/{}/{}/{}-{}",
            self.group.replace('.', "/"),
            self.artifact,
            self.version,
            self.artifact,
            self.version
        );
        if let Some(classifier) = &self.classifier {
            path.push('-');
            path.push_str(classifier);
        }
        path.push('.');
        path.push_str(&self.extension);
        path
    }
}

fn join_maven_url(base: &str, path: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

fn native_excludes(library: &Library) -> Vec<String> {
    match &library.extract {
        Some(extract) if !extract.exclude.is_empty() => extract.exclude.clone(),
        _ => DEFAULT_NATIVE_EXCLUDES
            .iter()
            .map(|prefix| (*prefix).to_owned())
            .collect(),
    }
}

/// Evaluates rules and flattens libraries into concrete classpath and native
/// entries for `env`. Handles all three formats found in the wild:
///
/// 1. vanilla libraries with `downloads.artifact` / `downloads.classifiers`,
/// 2. legacy native libraries with a `natives` map and `natives-*` classifiers,
/// 3. modern per-platform native libraries whose classifier is part of the
///    library name (`...:natives-windows`, `...:natives-windows-arm64`, ...),
/// 4. Maven-only loader libraries (`name` + optional `url`, no `downloads`).
pub fn resolve_libraries(
    libraries: &[Library],
    env: &Environment,
    default_maven: &str,
) -> Vec<ResolvedLibrary> {
    let mut resolved = Vec::new();
    let platform_native = env.native_classifier();

    for library in libraries {
        if !rules_allow(library.rules.as_deref(), env) {
            continue;
        }

        let coordinate = MavenCoordinate::parse(&library.name);
        let downloads = library.downloads.as_ref();
        let classifier = coordinate
            .as_ref()
            .and_then(|coord| coord.classifier.as_deref());

        // Modern native libraries: `group:artifact:version:natives-<platform>[-arch]`.
        // The manifest rules only filter by OS, so the classifier itself is
        // matched against the platform classifier here.
        if let Some(classifier) = classifier.filter(|value| value.starts_with("natives-")) {
            if classifier != platform_native {
                continue;
            }
            if let Some(artifact) = downloads.and_then(|value| value.artifact.as_ref()) {
                if let Some(path) = artifact
                    .path
                    .clone()
                    .or_else(|| coordinate.as_ref().map(MavenCoordinate::path))
                {
                    resolved.push(ResolvedLibrary {
                        name: library.name.clone(),
                        path,
                        url: Some(artifact.url.clone()),
                        sha1: artifact.sha1.clone(),
                        size: artifact.size,
                        kind: LibraryKind::Native {
                            excludes: native_excludes(library),
                        },
                        // LWJGL 3 loads its native library from this jar on
                        // the classpath (extracting it into the natives dir).
                        on_classpath: true,
                    });
                }
            }
            continue;
        }

        // Regular classpath entry: explicit artifact or a Maven coordinate.
        match downloads.and_then(|value| value.artifact.as_ref()) {
            Some(artifact) => {
                if let Some(path) = artifact
                    .path
                    .clone()
                    .or_else(|| coordinate.as_ref().map(MavenCoordinate::path))
                {
                    resolved.push(ResolvedLibrary {
                        name: library.name.clone(),
                        path,
                        url: Some(artifact.url.clone()),
                        sha1: artifact.sha1.clone(),
                        size: artifact.size,
                        kind: LibraryKind::Classpath,
                        on_classpath: true,
                    });
                }
            }
            None if downloads
                .and_then(|value| value.classifiers.as_ref())
                .is_none() =>
            {
                // Maven-only loader library (Fabric / Quilt / Forge metadata).
                if let Some(coordinate) = &coordinate {
                    let path = coordinate.path();
                    let base = library.url.as_deref().unwrap_or(default_maven);
                    resolved.push(ResolvedLibrary {
                        name: library.name.clone(),
                        path: path.clone(),
                        url: Some(join_maven_url(base, &path)),
                        sha1: library.sha1.clone(),
                        size: library.size,
                        kind: LibraryKind::Classpath,
                        on_classpath: true,
                    });
                }
            }
            None => {}
        }

        // Legacy natives mapping with classifiers (Minecraft <= 1.18 era).
        if let (Some(natives), Some(classifiers)) = (
            &library.natives,
            downloads.and_then(|value| value.classifiers.as_ref()),
        ) {
            if let Some(template) = natives.get(&env.os_name) {
                let native_classifier = template.replace("${arch}", env.arch_bits());
                if let Some(artifact) = classifiers.get(&native_classifier) {
                    let path = artifact.path.clone().or_else(|| {
                        coordinate.as_ref().map(|coord| {
                            MavenCoordinate {
                                classifier: Some(native_classifier.clone()),
                                ..coord.clone()
                            }
                            .path()
                        })
                    });
                    if let Some(path) = path {
                        resolved.push(ResolvedLibrary {
                            name: format!("{}:{}", library.name, native_classifier),
                            path,
                            url: Some(artifact.url.clone()),
                            sha1: artifact.sha1.clone(),
                            size: artifact.size,
                            kind: LibraryKind::Native {
                                excludes: native_excludes(library),
                            },
                            on_classpath: false,
                        });
                    }
                }
            }
        }
    }

    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_libraries(json: &str) -> Vec<Library> {
        serde_json::from_str(json).expect("valid libraries")
    }

    #[test]
    fn maven_coordinates_parse_and_build_paths() {
        let coord = MavenCoordinate::parse("org.ow2.asm:asm:9.10.1").expect("coord");
        assert_eq!(coord.path(), "org/ow2/asm/asm/9.10.1/asm-9.10.1.jar");

        let native =
            MavenCoordinate::parse("org.lwjgl:lwjgl:3.3.3:natives-windows").expect("coord");
        assert_eq!(native.classifier.as_deref(), Some("natives-windows"));
        assert_eq!(
            native.path(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"
        );

        let custom = MavenCoordinate::parse("net.minecraftforge:forge:1.20.1-47.2.0:universal@zip");
        let custom = custom.expect("coord");
        assert_eq!(custom.extension, "zip");
        assert_eq!(
            custom.path(),
            "net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-universal.zip"
        );

        assert!(MavenCoordinate::parse("broken").is_none());
        assert!(MavenCoordinate::parse("a:b:c:d:e").is_none());
    }

    #[test]
    fn artifact_libraries_respect_os_rules() {
        let libraries = parse_libraries(
            r#"[
                {"name":"com.example:common:1.0","downloads":{"artifact":{"path":"com/example/common/1.0/common-1.0.jar","sha1":"aa","size":10,"url":"https://libraries.minecraft.net/com/example/common/1.0/common-1.0.jar"}}},
                {"name":"com.example:win:1.0","downloads":{"artifact":{"path":"com/example/win/1.0/win-1.0.jar","sha1":"bb","size":20,"url":"https://libraries.minecraft.net/com/example/win/1.0/win-1.0.jar"}},"rules":[{"action":"allow","os":{"name":"windows"}}]}
            ]"#,
        );

        let windows = resolve_libraries(
            &libraries,
            &Environment::for_tests("windows", "x86_64"),
            VANILLA_LIBRARIES_URL,
        );
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[1].path, "com/example/win/1.0/win-1.0.jar");
        assert_eq!(windows[1].sha1.as_deref(), Some("bb"));
        assert_eq!(windows[1].kind, LibraryKind::Classpath);

        let linux = resolve_libraries(
            &libraries,
            &Environment::for_tests("linux", "x86_64"),
            VANILLA_LIBRARIES_URL,
        );
        assert_eq!(linux.len(), 1);
        assert_eq!(linux[0].name, "com.example:common:1.0");
    }

    #[test]
    fn modern_native_libraries_select_exact_platform_classifier() {
        let libraries = parse_libraries(
            r#"[
                {"name":"org.lwjgl:lwjgl:3.3.3","downloads":{"artifact":{"path":"org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar","sha1":"base","url":"https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar"}}},
                {"name":"org.lwjgl:lwjgl:3.3.3:natives-windows","downloads":{"artifact":{"path":"org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar","sha1":"win","url":"https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"}},"rules":[{"action":"allow","os":{"name":"windows"}}]},
                {"name":"org.lwjgl:lwjgl:3.3.3:natives-windows-arm64","downloads":{"artifact":{"path":"org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-arm64.jar","sha1":"arm","url":"https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-arm64.jar"}},"rules":[{"action":"allow","os":{"name":"windows"}}]},
                {"name":"org.lwjgl:lwjgl:3.3.3:natives-windows-x86","downloads":{"artifact":{"path":"org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-x86.jar","sha1":"x86","url":"https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-x86.jar"}},"rules":[{"action":"allow","os":{"name":"windows"}}]},
                {"name":"org.lwjgl:lwjgl:3.3.3:natives-macos","downloads":{"artifact":{"path":"org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-macos.jar","sha1":"mac","url":"https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-macos.jar"}},"rules":[{"action":"allow","os":{"name":"osx"}}]}
            ]"#,
        );

        let resolved = resolve_libraries(
            &libraries,
            &Environment::for_tests("windows", "x86_64"),
            VANILLA_LIBRARIES_URL,
        );
        let native_paths: Vec<&str> = resolved
            .iter()
            .filter(|lib| lib.kind.is_native())
            .map(|lib| lib.path.as_str())
            .collect();
        assert_eq!(
            native_paths,
            vec!["org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"]
        );
        // Native jars of modern versions stay on the classpath so LWJGL 3 can
        // load (and extract) its native library from the jar.
        let classpath: Vec<&str> = resolved
            .iter()
            .filter(|lib| lib.on_classpath)
            .map(|lib| lib.path.as_str())
            .collect();
        assert_eq!(
            classpath,
            vec![
                "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar",
                "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar",
            ]
        );
        assert!(
            resolved
                .iter()
                .find(|lib| lib.kind.is_native())
                .expect("native entry")
                .on_classpath
        );

        let arm = resolve_libraries(
            &libraries,
            &Environment::for_tests("windows", "aarch64"),
            VANILLA_LIBRARIES_URL,
        );
        assert!(arm
            .iter()
            .any(|lib| lib.kind.is_native() && lib.name.ends_with("natives-windows-arm64")));

        let mac = resolve_libraries(
            &libraries,
            &Environment::for_tests("osx", "x86_64"),
            VANILLA_LIBRARIES_URL,
        );
        assert!(mac
            .iter()
            .any(|lib| lib.kind.is_native() && lib.name.ends_with("natives-macos")));
        assert_eq!(
            mac.iter().filter(|lib| lib.kind.is_native()).count(),
            1,
            "only the x64 macOS natives archive is selected"
        );
    }

    #[test]
    fn legacy_natives_map_uses_classifier_template() {
        let libraries = parse_libraries(
            r#"[
                {"name":"org.lwjgl.lwjgl:lwjgl-platform:2.9.4","natives":{"linux":"natives-linux","windows":"natives-windows-${arch}"},"extract":{"exclude":["META-INF/"]},"downloads":{"artifact":{"path":"org/lwjgl/lwjgl/lwjgl-platform/2.9.4/lwjgl-platform-2.9.4.jar","size":22,"url":"https://libraries.minecraft.net/x.jar"},"classifiers":{"natives-windows-64":{"path":"org/lwjgl/lwjgl/lwjgl-platform/2.9.4/lwjgl-platform-2.9.4-natives-windows-64.jar","sha1":"win64","size":600,"url":"https://libraries.minecraft.net/win64.jar"},"natives-windows-32":{"path":"org/lwjgl/lwjgl/lwjgl-platform/2.9.4/lwjgl-platform-2.9.4-natives-windows-32.jar","sha1":"win32","size":500,"url":"https://libraries.minecraft.net/win32.jar"},"natives-linux":{"path":"org/lwjgl/lwjgl/lwjgl-platform/2.9.4/lwjgl-platform-2.9.4-natives-linux.jar","sha1":"linux","size":400,"url":"https://libraries.minecraft.net/linux.jar"}}}}
            ]"#,
        );

        let windows64 = resolve_libraries(
            &libraries,
            &Environment::for_tests("windows", "x86_64"),
            VANILLA_LIBRARIES_URL,
        );
        assert_eq!(windows64.len(), 2, "artifact + native classifier");
        let native = windows64
            .iter()
            .find(|lib| lib.kind.is_native())
            .expect("native");
        assert_eq!(
            native.path,
            "org/lwjgl/lwjgl/lwjgl-platform/2.9.4/lwjgl-platform-2.9.4-natives-windows-64.jar"
        );
        assert_eq!(
            native.kind,
            LibraryKind::Native {
                excludes: vec!["META-INF/".into()]
            }
        );
        assert!(
            !native.on_classpath,
            "legacy native classifiers are only extracted to the natives directory"
        );

        let windows32 = resolve_libraries(
            &libraries,
            &Environment::for_tests("windows", "x86"),
            VANILLA_LIBRARIES_URL,
        );
        let native32 = windows32
            .iter()
            .find(|lib| lib.kind.is_native())
            .expect("native 32");
        assert!(native32.path.ends_with("natives-windows-32.jar"));

        let linux = resolve_libraries(
            &libraries,
            &Environment::for_tests("linux", "x86_64"),
            VANILLA_LIBRARIES_URL,
        );
        assert!(linux
            .iter()
            .any(|lib| lib.kind.is_native() && lib.name.ends_with(":natives-linux")));
    }

    #[test]
    fn loader_maven_libraries_without_downloads_are_resolved() {
        let libraries = parse_libraries(
            r#"[
                {"name":"org.ow2.asm:asm:9.10.1","url":"https://maven.fabricmc.net/","sha1":"ada2141c0cc52ee8f5c48cd5fa4ce0e794f22236","size":126151},
                {"name":"net.fabricmc:intermediary:1.21.4","url":"https://maven.fabricmc.net"},
                {"name":"com.example:no-base:1.0"}
            ]"#,
        );

        let resolved = resolve_libraries(
            &libraries,
            &Environment::for_tests("windows", "x86_64"),
            "https://maven.fabricmc.net/",
        );
        assert_eq!(resolved.len(), 3);

        assert_eq!(resolved[0].path, "org/ow2/asm/asm/9.10.1/asm-9.10.1.jar");
        assert_eq!(
            resolved[0].url.as_deref(),
            Some("https://maven.fabricmc.net/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar")
        );
        assert_eq!(
            resolved[0].sha1.as_deref(),
            Some("ada2141c0cc52ee8f5c48cd5fa4ce0e794f22236")
        );
        assert_eq!(resolved[0].size, Some(126151));

        assert_eq!(resolved[1].url.as_deref(), Some("https://maven.fabricmc.net/net/fabricmc/intermediary/1.21.4/intermediary-1.21.4.jar"));

        // Falls back to the provided default Maven base.
        assert_eq!(
            resolved[2].url.as_deref(),
            Some("https://maven.fabricmc.net/com/example/no-base/1.0/no-base-1.0.jar")
        );
    }
}
