use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::util::MIN_MEMORY_MB;
use crate::error::{AppError, AppResult};

pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_VERSION_CHARS: usize = 64;
pub const MAX_JVM_ARGS: usize = 64;
pub const MAX_JVM_ARG_CHARS: usize = 512;

/// Supported mod loaders. Serialized as lowercase identifiers that match the
/// frontend `LoaderId` union (`vanilla`, `fabric`, `quilt`, `forge`, `neoforge`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    #[default]
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl LoaderKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "Vanilla",
            Self::Fabric => "Fabric",
            Self::Quilt => "Quilt",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
        }
    }

    /// Vanilla has no loader artifact, every other loader requires a version.
    pub fn requires_loader_version(self) -> bool {
        !matches!(self, Self::Vanilla)
    }
}

impl fmt::Display for LoaderKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// An isolated game instance stored in `instances/<uuid>/instance.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub id: Uuid,
    pub name: String,
    pub mc_version: String,
    #[serde(default)]
    pub loader: LoaderKind,
    #[serde(default)]
    pub loader_version: String,
    pub memory_mb: u32,
    #[serde(default)]
    pub jvm_args: Vec<String>,
    /// Creation time, milliseconds since the Unix epoch.
    #[serde(default)]
    pub created_at: u64,
    /// Last launch time, milliseconds since the Unix epoch.
    #[serde(default)]
    pub last_launched_at: Option<u64>,
    /// Number of enabled mod files in `.minecraft/mods`. Computed at runtime
    /// from the filesystem; `instance.json` is written through `InstanceManifest`,
    /// which leaves this field out (see `model.rs`).
    #[serde(default)]
    pub mods_count: usize,
    /// Whether a launch profile (`version.json`) has been installed for this
    /// instance. Computed at runtime and not persisted to `instance.json`.
    #[serde(default)]
    pub installed: bool,
}

/// On-disk representation stored in `instances/<uuid>/instance.json`.
/// Runtime-only fields such as `mods_count` are intentionally absent so that
/// IPC responses keep them while manifests stay free of derived data.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InstanceManifest {
    id: Uuid,
    name: String,
    mc_version: String,
    #[serde(default)]
    loader: LoaderKind,
    #[serde(default)]
    loader_version: String,
    memory_mb: u32,
    #[serde(default)]
    jvm_args: Vec<String>,
    #[serde(default)]
    created_at: u64,
    #[serde(default)]
    last_launched_at: Option<u64>,
}

impl From<&Instance> for InstanceManifest {
    fn from(instance: &Instance) -> Self {
        Self {
            id: instance.id,
            name: instance.name.clone(),
            mc_version: instance.mc_version.clone(),
            loader: instance.loader,
            loader_version: instance.loader_version.clone(),
            memory_mb: instance.memory_mb,
            jvm_args: instance.jvm_args.clone(),
            created_at: instance.created_at,
            last_launched_at: instance.last_launched_at,
        }
    }
}

impl From<InstanceManifest> for Instance {
    fn from(manifest: InstanceManifest) -> Self {
        Self {
            id: manifest.id,
            name: manifest.name,
            mc_version: manifest.mc_version,
            loader: manifest.loader,
            loader_version: manifest.loader_version,
            memory_mb: manifest.memory_mb,
            jvm_args: manifest.jvm_args,
            created_at: manifest.created_at,
            last_launched_at: manifest.last_launched_at,
            mods_count: 0,
            installed: false,
        }
    }
}

impl Instance {
    /// Trims and clamps values loaded from disk. Returns `true` when something
    /// changed and the manifest should be rewritten.
    pub fn sanitize(&mut self, max_memory_mb: u32) -> bool {
        let mut changed = false;

        let trimmed_name = self.name.trim().to_owned();
        if trimmed_name.is_empty() && !self.name.is_empty() {
            self.name = "Unnamed instance".to_owned();
            changed = true;
        } else if trimmed_name != self.name {
            self.name = trimmed_name;
            changed = true;
        }

        let memory = self
            .memory_mb
            .clamp(MIN_MEMORY_MB, max_memory_mb.max(MIN_MEMORY_MB));
        if memory != self.memory_mb {
            self.memory_mb = memory;
            changed = true;
        }

        if !self.loader.requires_loader_version() && !self.loader_version.is_empty() {
            self.loader_version.clear();
            changed = true;
        }

        let normalized_args = normalize_jvm_args(self.jvm_args.clone()).unwrap_or_default();
        if normalized_args != self.jvm_args {
            self.jvm_args = normalized_args;
            changed = true;
        }

        changed
    }
}

/// Payload for creating an instance (from the Versions tab in phase 3, or the
/// Tauri command directly). `memory_mb` falls back to the default setting.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInstanceInput {
    pub name: String,
    pub mc_version: String,
    #[serde(default)]
    pub loader: LoaderKind,
    #[serde(default)]
    pub loader_version: String,
    #[serde(default)]
    pub memory_mb: Option<u32>,
    #[serde(default)]
    pub jvm_args: Vec<String>,
}

/// Editable fields of an existing instance. Omitted fields stay untouched.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstanceInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub memory_mb: Option<u32>,
    #[serde(default)]
    pub jvm_args: Option<Vec<String>>,
}

pub fn validate_name(raw: &str) -> AppResult<String> {
    let name = raw.trim();
    let length = name.chars().count();

    if length == 0 {
        return Err(AppError::invalid_input("instance name must not be empty"));
    }
    if length > MAX_NAME_CHARS {
        return Err(AppError::invalid_input(format!(
            "instance name must be at most {MAX_NAME_CHARS} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(AppError::invalid_input(
            "instance name must not contain control characters",
        ));
    }

    Ok(name.to_owned())
}

pub fn validate_mc_version(raw: &str) -> AppResult<String> {
    validate_version_token(raw, "Minecraft version")
}

pub fn normalize_loader_version(loader: LoaderKind, raw: &str) -> AppResult<String> {
    if loader.requires_loader_version() {
        validate_version_token(raw, "loader version")
    } else {
        Ok(String::new())
    }
}

/// Memory is clamped to the host limit; values below the minimum are rejected
/// instead of silently producing an unusable instance.
pub fn validate_memory(memory_mb: u32, max_memory_mb: u32) -> AppResult<u32> {
    if memory_mb < MIN_MEMORY_MB {
        return Err(AppError::invalid_input(format!(
            "memory must be at least {MIN_MEMORY_MB} MB"
        )));
    }
    Ok(memory_mb.min(max_memory_mb.max(MIN_MEMORY_MB)))
}

pub fn normalize_jvm_args(args: Vec<String>) -> AppResult<Vec<String>> {
    let mut normalized = Vec::with_capacity(args.len());

    for arg in args {
        let trimmed = arg.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > MAX_JVM_ARG_CHARS {
            return Err(AppError::invalid_input(format!(
                "a JVM argument exceeds {MAX_JVM_ARG_CHARS} characters"
            )));
        }
        if trimmed.chars().any(char::is_control) {
            return Err(AppError::invalid_input(
                "JVM arguments must not contain control characters",
            ));
        }
        if normalized.len() == MAX_JVM_ARGS {
            return Err(AppError::invalid_input(format!(
                "at most {MAX_JVM_ARGS} JVM arguments are allowed"
            )));
        }
        normalized.push(trimmed.to_owned());
    }

    Ok(normalized)
}

fn validate_version_token(raw: &str, what: &str) -> AppResult<String> {
    let value = raw.trim();

    if value.is_empty() {
        return Err(AppError::invalid_input(format!("{what} must not be empty")));
    }
    if value.chars().count() > MAX_VERSION_CHARS {
        return Err(AppError::invalid_input(format!(
            "{what} must be at most {MAX_VERSION_CHARS} characters"
        )));
    }
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::invalid_input(format!("{what} is invalid")));
    }

    Ok(value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_kind_serializes_lowercase() {
        assert_eq!(
            serde_json::to_value(LoaderKind::Vanilla).unwrap(),
            "vanilla"
        );
        assert_eq!(
            serde_json::to_value(LoaderKind::NeoForge).unwrap(),
            "neoforge"
        );
    }

    #[test]
    fn name_is_trimmed_and_validated() {
        assert_eq!(validate_name("  My world  ").unwrap(), "My world");
        assert!(matches!(
            validate_name("   "),
            Err(AppError::InvalidInput(_))
        ));
        assert!(matches!(
            validate_name(&"a".repeat(MAX_NAME_CHARS + 1)),
            Err(AppError::InvalidInput(_))
        ));
        assert!(matches!(
            validate_name("bad\nname"),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn loader_version_rules_depend_on_loader() {
        assert_eq!(
            normalize_loader_version(LoaderKind::Vanilla, "ignored").unwrap(),
            ""
        );
        assert_eq!(
            normalize_loader_version(LoaderKind::Fabric, " 0.16.9 ").unwrap(),
            "0.16.9"
        );
        assert!(matches!(
            normalize_loader_version(LoaderKind::Forge, "  "),
            Err(AppError::InvalidInput(_))
        ));
        assert!(matches!(
            normalize_loader_version(LoaderKind::Fabric, "1.0 beta"),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn memory_is_bounded() {
        assert_eq!(validate_memory(4096, 16_384).unwrap(), 4096);
        assert_eq!(validate_memory(65_536, 16_384).unwrap(), 16_384);
        assert_eq!(validate_memory(65_536, 128).unwrap(), MIN_MEMORY_MB);
        assert!(matches!(
            validate_memory(MIN_MEMORY_MB - 1, 16_384),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn jvm_args_are_trimmed_and_bounded() {
        let args = normalize_jvm_args(vec![
            "  -XX:+UseG1GC ".into(),
            "".into(),
            "   ".into(),
            "-Xss1M".into(),
        ])
        .unwrap();
        assert_eq!(args, vec!["-XX:+UseG1GC".to_string(), "-Xss1M".to_string()]);

        let too_many = vec!["-Xmx1G".to_string(); MAX_JVM_ARGS + 1];
        assert!(matches!(
            normalize_jvm_args(too_many),
            Err(AppError::InvalidInput(_))
        ));

        let too_long = vec![format!("-Dx={}", "a".repeat(MAX_JVM_ARG_CHARS))];
        assert!(matches!(
            normalize_jvm_args(too_long),
            Err(AppError::InvalidInput(_))
        ));

        assert!(matches!(
            normalize_jvm_args(vec!["bad\narg".into()]),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn sanitize_repairs_out_of_range_values() {
        let mut instance = Instance {
            id: Uuid::new_v4(),
            name: "  Padded  ".into(),
            mc_version: "1.21.4".into(),
            loader: LoaderKind::Vanilla,
            loader_version: "stale".into(),
            memory_mb: 1,
            jvm_args: vec![" -Xmx2G ".into(), "".into()],
            created_at: 1,
            last_launched_at: None,
            mods_count: 0,
            installed: false,
        };

        assert!(instance.sanitize(16_384));
        assert_eq!(instance.name, "Padded");
        assert_eq!(instance.loader_version, "");
        assert_eq!(instance.memory_mb, MIN_MEMORY_MB);
        assert_eq!(instance.jvm_args, vec!["-Xmx2G".to_string()]);
        assert!(!instance.sanitize(16_384));
    }
}
