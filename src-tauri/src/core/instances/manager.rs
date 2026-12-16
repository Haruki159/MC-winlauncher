use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use uuid::Uuid;

use crate::core::fs::write_json_atomic;
use crate::core::util::{now_ms, MIN_MEMORY_MB};
use crate::error::{AppError, AppResult};

use super::model::{
    normalize_jvm_args, normalize_loader_version, validate_mc_version, validate_memory,
    validate_name, CreateInstanceInput, Instance, InstanceManifest, UpdateInstanceInput,
};

/// Manifest file stored inside every instance directory.
pub const INSTANCE_FILE: &str = "instance.json";
/// Launch profile written by the version installer and read by the launcher.
pub const LAUNCH_PROFILE_FILE: &str = "version.json";
/// Isolated game directory inside an instance (`instances/<uuid>/.minecraft`).
pub const GAME_DIR: &str = ".minecraft";
/// Folders pre-created for every new instance.
pub const GAME_SUBDIRS: [&str; 4] = ["mods", "saves", "config", "resourcepacks"];

struct Cache {
    instances: HashMap<Uuid, Instance>,
}

/// Owns the `instances/` directory. The in-memory cache is kept in sync with
/// `instance.json` manifests through atomic writes, while the filesystem stays
/// the source of truth across restarts.
pub struct InstanceManager {
    root: PathBuf,
    max_memory_mb: u32,
    cache: RwLock<Cache>,
}

impl InstanceManager {
    /// Scans `root` and loads every valid instance. Broken manifests and
    /// unrelated folders are logged and skipped instead of failing the launch.
    pub fn load(root: impl Into<PathBuf>, max_memory_mb: u32) -> AppResult<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root)?;

        let mut instances = HashMap::new();
        for entry in std::fs::read_dir(&root)? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    tracing::warn!(%error, "failed to read an instances directory entry");
                    continue;
                }
            };

            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(folder) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Ok(id) = Uuid::parse_str(folder) else {
                tracing::debug!(folder, "ignoring a non-instance directory");
                continue;
            };

            let manifest = path.join(INSTANCE_FILE);
            match read_instance(&manifest) {
                Ok(mut instance) => {
                    let mut changed = instance.sanitize(max_memory_mb);
                    if instance.id != id {
                        // The folder name is canonical: it is what path lookups use.
                        tracing::warn!(
                            folder,
                            stored = %instance.id,
                            "instance id does not match its folder; using the folder id"
                        );
                        instance.id = id;
                        changed = true;
                    }
                    if changed {
                        if let Err(error) = write_manifest(&manifest, &instance) {
                            tracing::warn!(%error, path = %manifest.display(), "failed to persist normalized instance manifest");
                        }
                    }
                    instances.insert(id, instance);
                }
                Err(error) => {
                    tracing::warn!(%error, path = %manifest.display(), "skipping unreadable instance");
                }
            }
        }

        tracing::debug!(count = instances.len(), root = %root.display(), "instances loaded");
        Ok(Self {
            root,
            max_memory_mb: max_memory_mb.max(MIN_MEMORY_MB),
            cache: RwLock::new(Cache { instances }),
        })
    }

    /// All instances sorted by name (case-insensitive), then by creation time.
    /// Runtime fields (mod count, install status) are refreshed on every call.
    pub fn list(&self) -> Vec<Instance> {
        let cache = self.read_cache();
        let mut list: Vec<Instance> = cache
            .instances
            .values()
            .map(|instance| self.with_runtime_fields(instance.clone()))
            .collect();
        list.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.created_at.cmp(&b.created_at))
        });
        list
    }

    pub fn get(&self, id: Uuid) -> AppResult<Instance> {
        let instance = self
            .read_cache()
            .instances
            .get(&id)
            .cloned()
            .ok_or_else(|| instance_not_found(id))?;
        Ok(self.with_runtime_fields(instance))
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.read_cache().instances.contains_key(&id)
    }

    /// Number of enabled mod files (`.jar` / `.zip`) in the instance mods folder.
    pub fn mods_count(&self, id: Uuid) -> usize {
        count_mod_files(&self.mods_dir(id))
    }

    fn with_runtime_fields(&self, mut instance: Instance) -> Instance {
        let directory = self.instance_dir(instance.id);
        instance.mods_count = count_mod_files(&self.mods_dir(instance.id));
        instance.installed = directory.join(LAUNCH_PROFILE_FILE).is_file();
        instance
    }

    /// Validates the input, creates the isolated directory layout and writes
    /// `instance.json`. Any failure rolls the partial directory back.
    pub fn create(
        &self,
        input: CreateInstanceInput,
        default_memory_mb: u32,
    ) -> AppResult<Instance> {
        let name = validate_name(&input.name)?;
        let mc_version = validate_mc_version(&input.mc_version)?;
        let loader_version = normalize_loader_version(input.loader, &input.loader_version)?;
        let memory_mb = validate_memory(
            input.memory_mb.unwrap_or(default_memory_mb),
            self.max_memory_mb,
        )?;
        let jvm_args = normalize_jvm_args(input.jvm_args)?;

        let mut cache = self.write_cache();
        ensure_unique_name(&cache, &name, None)?;

        let id = Uuid::new_v4();
        let instance = Instance {
            id,
            name,
            mc_version,
            loader: input.loader,
            loader_version,
            memory_mb,
            jvm_args,
            created_at: now_ms(),
            last_launched_at: None,
            mods_count: 0,
            installed: false,
        };

        let directory = self.instance_dir(id);
        if let Err(error) = create_instance_layout(&directory) {
            let _ = std::fs::remove_dir_all(&directory);
            return Err(error);
        }
        if let Err(error) = write_manifest(&directory.join(INSTANCE_FILE), &instance) {
            let _ = std::fs::remove_dir_all(&directory);
            return Err(error);
        }

        tracing::info!(
            %id,
            name = %instance.name,
            mc_version = %instance.mc_version,
            loader = %instance.loader,
            "instance created"
        );
        cache.instances.insert(id, instance.clone());
        Ok(instance)
    }

    /// Applies a partial update. A no-op patch returns the current instance
    /// without touching the disk.
    pub fn update(&self, id: Uuid, patch: UpdateInstanceInput) -> AppResult<Instance> {
        let mut cache = self.write_cache();
        let current = cache
            .instances
            .get(&id)
            .cloned()
            .ok_or_else(|| instance_not_found(id))?;
        let mut next = current.clone();

        if let Some(name) = patch.name {
            let name = validate_name(&name)?;
            ensure_unique_name(&cache, &name, Some(id))?;
            next.name = name;
        }
        if let Some(memory_mb) = patch.memory_mb {
            next.memory_mb = validate_memory(memory_mb, self.max_memory_mb)?;
        }
        if let Some(jvm_args) = patch.jvm_args {
            next.jvm_args = normalize_jvm_args(jvm_args)?;
        }

        if next == current {
            return Ok(current);
        }

        let next = self.with_runtime_fields(next);
        write_manifest(&self.instance_dir(id).join(INSTANCE_FILE), &next)?;
        cache.instances.insert(id, next.clone());
        tracing::debug!(%id, name = %next.name, "instance updated");
        Ok(next)
    }

    /// Records that the instance was just launched (used by the launch command).
    pub fn mark_launched(&self, id: Uuid) -> AppResult<Instance> {
        let mut cache = self.write_cache();
        let mut next = cache
            .instances
            .get(&id)
            .cloned()
            .ok_or_else(|| instance_not_found(id))?;
        next.last_launched_at = Some(now_ms());
        let next = self.with_runtime_fields(next);
        write_manifest(&self.instance_dir(id).join(INSTANCE_FILE), &next)?;
        cache.instances.insert(id, next.clone());
        tracing::debug!(%id, "instance marked as launched");
        Ok(next)
    }

    /// Removes the instance directory and its manifest from the cache.
    pub fn delete(&self, id: Uuid) -> AppResult<()> {
        let mut cache = self.write_cache();
        if !cache.instances.contains_key(&id) {
            return Err(instance_not_found(id));
        }

        let directory = self.instance_dir(id);
        if directory.exists() {
            std::fs::remove_dir_all(&directory)?;
        }
        cache.instances.remove(&id);
        tracing::info!(%id, "instance deleted");
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn instance_dir(&self, id: Uuid) -> PathBuf {
        self.root.join(id.to_string())
    }

    pub fn game_dir(&self, id: Uuid) -> PathBuf {
        self.instance_dir(id).join(GAME_DIR)
    }

    pub fn mods_dir(&self, id: Uuid) -> PathBuf {
        self.game_dir(id).join("mods")
    }

    fn read_cache(&self) -> RwLockReadGuard<'_, Cache> {
        self.cache
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_cache(&self) -> RwLockWriteGuard<'_, Cache> {
        self.cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn read_instance(path: &Path) -> AppResult<Instance> {
    let raw = std::fs::read_to_string(path)?;
    let manifest: InstanceManifest = serde_json::from_str(&raw)?;
    Ok(manifest.into())
}

/// Writes `instance.json` without runtime-only fields such as `modsCount`.
fn write_manifest(path: &Path, instance: &Instance) -> AppResult<()> {
    write_json_atomic(path, &InstanceManifest::from(instance))
}

fn create_instance_layout(directory: &Path) -> AppResult<()> {
    let game_dir = directory.join(GAME_DIR);
    std::fs::create_dir_all(&game_dir)?;
    for subdirectory in GAME_SUBDIRS {
        std::fs::create_dir_all(game_dir.join(subdirectory))?;
    }
    Ok(())
}

fn instance_not_found(id: Uuid) -> AppError {
    AppError::not_found(format!("instance {id} was not found"))
}

/// Counts enabled mod archives directly inside `mods_dir`. Disabled files
/// (`*.jar.disabled`) and unrelated files are ignored.
fn count_mod_files(mods_dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return 0;
    };

    entries
        .flatten()
        .filter(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return false;
            }
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("jar") || extension.eq_ignore_ascii_case("zip")
                })
        })
        .count()
}

fn ensure_unique_name(cache: &Cache, name: &str, except: Option<Uuid>) -> AppResult<()> {
    let wanted = name.to_lowercase();
    let duplicate = cache
        .instances
        .values()
        .any(|instance| Some(instance.id) != except && instance.name.to_lowercase() == wanted);
    if duplicate {
        return Err(AppError::invalid_input(format!(
            "an instance named \"{name}\" already exists"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::instances::model::LoaderKind;

    const TEST_MAX_MEMORY_MB: u32 = 16 * 1024;

    fn open_manager(root: &Path) -> InstanceManager {
        InstanceManager::load(root.to_path_buf(), TEST_MAX_MEMORY_MB).expect("manager loads")
    }

    fn create_input(name: &str) -> CreateInstanceInput {
        CreateInstanceInput {
            name: name.to_owned(),
            mc_version: "1.21.4".to_owned(),
            loader: LoaderKind::Fabric,
            loader_version: "0.16.9".to_owned(),
            memory_mb: None,
            jvm_args: Vec::new(),
        }
    }

    #[test]
    fn create_builds_isolated_layout_and_persists_manifest() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());

        let instance = manager
            .create(create_input("Fabric 1.21.4"), 4096)
            .expect("created");

        assert!(!instance.id.is_nil());
        assert_eq!(instance.name, "Fabric 1.21.4");
        assert_eq!(instance.loader, LoaderKind::Fabric);
        assert_eq!(instance.loader_version, "0.16.9");
        assert_eq!(instance.memory_mb, 4096);
        assert!(instance.created_at > 0);
        assert_eq!(instance.last_launched_at, None);

        let instance_root = dir.path().join(instance.id.to_string());
        let game_dir = instance_root.join(".minecraft");
        for subdirectory in GAME_SUBDIRS {
            assert!(
                game_dir.join(subdirectory).is_dir(),
                "missing .minecraft/{subdirectory}"
            );
        }

        let manifest = instance_root.join("instance.json");
        let raw_manifest = std::fs::read_to_string(&manifest).expect("manifest exists");
        assert!(
            !raw_manifest.contains("modsCount"),
            "runtime-only modsCount must not be persisted"
        );
        let stored: Instance = serde_json::from_str(&raw_manifest).expect("manifest is valid json");
        assert_eq!(stored, instance);

        let reloaded = open_manager(dir.path());
        assert_eq!(reloaded.list(), vec![instance]);
    }

    #[test]
    fn create_validates_input_and_normalizes_values() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());

        assert!(matches!(
            manager.create(create_input("   "), 4096),
            Err(AppError::InvalidInput(_))
        ));

        let mut vanilla = create_input("  Trimmed  ");
        vanilla.loader = LoaderKind::Vanilla;
        vanilla.loader_version = "ignored".into();
        vanilla.jvm_args = vec!["  -Xmx2G ".into(), "".into(), "   ".into()];
        vanilla.memory_mb = Some(1024);
        let instance = manager.create(vanilla, 4096).expect("created");

        assert_eq!(instance.name, "Trimmed");
        assert_eq!(instance.loader_version, "");
        assert_eq!(instance.jvm_args, vec!["-Xmx2G".to_string()]);
        assert_eq!(instance.memory_mb, 1024);

        let mut missing_loader_version = create_input("No loader version");
        missing_loader_version.loader_version = "  ".into();
        assert!(matches!(
            manager.create(missing_loader_version, 4096),
            Err(AppError::InvalidInput(_))
        ));

        let mut too_little_memory = create_input("Too little memory");
        too_little_memory.memory_mb = Some(64);
        assert!(matches!(
            manager.create(too_little_memory, 4096),
            Err(AppError::InvalidInput(_))
        ));

        let mut huge_memory = create_input("Huge memory");
        huge_memory.memory_mb = Some(1024 * 1024);
        let clamped = manager.create(huge_memory, 4096).expect("clamped");
        assert_eq!(clamped.memory_mb, TEST_MAX_MEMORY_MB);

        // Names are unique regardless of case.
        assert!(matches!(
            manager.create(create_input("trimmed"), 4096),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn update_persists_changes_and_rejects_conflicts() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());
        let first = manager.create(create_input("First"), 4096).expect("first");
        let second = manager
            .create(create_input("Second"), 4096)
            .expect("second");

        let updated = manager
            .update(
                first.id,
                UpdateInstanceInput {
                    name: Some("Renamed".into()),
                    memory_mb: Some(6144),
                    jvm_args: Some(vec!["-XX:+UseG1GC".into(), " ".into()]),
                },
            )
            .expect("updated");
        assert_eq!(updated.name, "Renamed");
        assert_eq!(updated.memory_mb, 6144);
        assert_eq!(updated.jvm_args, vec!["-XX:+UseG1GC".to_string()]);
        assert_eq!(updated.created_at, first.created_at);

        let reloaded = open_manager(dir.path());
        assert_eq!(reloaded.get(first.id).expect("reloaded"), updated);

        let conflict = reloaded.update(
            first.id,
            UpdateInstanceInput {
                name: Some("second".into()),
                ..UpdateInstanceInput::default()
            },
        );
        assert!(matches!(conflict, Err(AppError::InvalidInput(_))));

        let missing = reloaded.update(Uuid::new_v4(), UpdateInstanceInput::default());
        assert!(matches!(missing, Err(AppError::NotFound(_))));

        // Case-only rename of the same instance is allowed.
        let renamed = reloaded
            .update(
                second.id,
                UpdateInstanceInput {
                    name: Some("SECOND".into()),
                    ..UpdateInstanceInput::default()
                },
            )
            .expect("case-only rename");
        assert_eq!(renamed.name, "SECOND");

        let noop = reloaded
            .update(second.id, UpdateInstanceInput::default())
            .expect("noop update");
        assert_eq!(noop, renamed);
    }

    #[test]
    fn mark_launched_sets_timestamp_and_persists() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());
        let instance = manager
            .create(create_input("Launched"), 4096)
            .expect("created");
        assert_eq!(instance.last_launched_at, None);

        let marked = manager.mark_launched(instance.id).expect("marked");
        let timestamp = marked.last_launched_at.expect("timestamp set");
        assert!(timestamp >= instance.created_at);
        assert!(
            !marked.installed,
            "marking launched does not install the instance"
        );
        assert!(matches!(
            manager.mark_launched(Uuid::new_v4()),
            Err(AppError::NotFound(_))
        ));

        let reloaded = open_manager(dir.path());
        assert_eq!(
            reloaded
                .get(instance.id)
                .expect("reloaded")
                .last_launched_at,
            Some(timestamp)
        );
        let raw =
            std::fs::read_to_string(dir.path().join(instance.id.to_string()).join(INSTANCE_FILE))
                .expect("manifest");
        assert!(raw.contains("lastLaunchedAt"));
    }

    #[test]
    fn delete_removes_directory_and_cache_entry() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());
        let instance = manager
            .create(create_input("Doomed"), 4096)
            .expect("created");
        let instance_dir = dir.path().join(instance.id.to_string());
        assert!(instance_dir.is_dir());

        manager.delete(instance.id).expect("deleted");

        assert!(!instance_dir.exists());
        assert!(manager.list().is_empty());
        assert!(matches!(
            manager.get(instance.id),
            Err(AppError::NotFound(_))
        ));
        assert!(matches!(
            manager.delete(instance.id),
            Err(AppError::NotFound(_))
        ));
        assert!(open_manager(dir.path()).list().is_empty());
    }

    #[test]
    fn list_is_sorted_by_name_case_insensitively() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());

        for name in ["zeta", "Alpha", "beta"] {
            manager.create(create_input(name), 4096).expect("created");
        }

        let names: Vec<String> = manager.list().into_iter().map(|i| i.name).collect();
        assert_eq!(names, vec!["Alpha", "beta", "zeta"]);
    }

    #[test]
    fn mods_count_reflects_mod_files_and_is_not_persisted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());
        let instance = manager
            .create(create_input("Modded"), 4096)
            .expect("created");
        assert_eq!(instance.mods_count, 0);

        let mods_dir = manager.mods_dir(instance.id);
        std::fs::write(mods_dir.join("sodium.jar"), b"jar").expect("write");
        std::fs::write(mods_dir.join("lithium.JAR"), b"jar").expect("write");
        std::fs::write(mods_dir.join("modpack.zip"), b"zip").expect("write");
        std::fs::write(mods_dir.join("disabled.jar.disabled"), b"jar").expect("write");
        std::fs::write(mods_dir.join("readme.txt"), b"text").expect("write");
        std::fs::create_dir_all(mods_dir.join("folder.jar")).expect("mkdir");

        assert_eq!(manager.get(instance.id).expect("get").mods_count, 3);
        assert_eq!(manager.mods_count(instance.id), 3);
        assert_eq!(manager.list()[0].mods_count, 3);

        let manifest =
            std::fs::read_to_string(manager.instance_dir(instance.id).join(INSTANCE_FILE))
                .expect("read manifest");
        assert!(
            !manifest.contains("modsCount"),
            "mods count must stay out of instance.json"
        );

        // IPC serialization keeps the field so the UI can show the mod count.
        let ipc = serde_json::to_value(manager.get(instance.id).expect("get")).expect("to_value");
        assert_eq!(ipc["modsCount"], 3);
        let reloaded = open_manager(dir.path());
        assert_eq!(reloaded.list()[0].mods_count, 3);
    }

    #[test]
    fn load_skips_invalid_entries_and_repairs_foreign_ids() {
        let dir = tempfile::tempdir().expect("temp dir");
        let manager = open_manager(dir.path());
        let valid = manager.create(create_input("Valid"), 4096).expect("valid");

        // Unrelated directory.
        std::fs::create_dir_all(dir.path().join("not-an-instance")).expect("mkdir");

        // Folder that looks like an instance but holds a corrupt manifest.
        let broken_id = Uuid::new_v4();
        let broken_dir = dir.path().join(broken_id.to_string());
        std::fs::create_dir_all(&broken_dir).expect("mkdir");
        std::fs::write(broken_dir.join(INSTANCE_FILE), "{oops").expect("write");

        // Manifest copied into a folder with a different id.
        let moved_id = Uuid::new_v4();
        let moved_dir = dir.path().join(moved_id.to_string());
        std::fs::create_dir_all(&moved_dir).expect("mkdir");
        let mut foreign = valid.clone();
        foreign.id = Uuid::new_v4();
        foreign.name = "Foreign".into();
        std::fs::write(
            moved_dir.join(INSTANCE_FILE),
            serde_json::to_vec(&foreign).expect("serialize"),
        )
        .expect("write");

        let reloaded = open_manager(dir.path());
        let names: Vec<String> = reloaded.list().into_iter().map(|i| i.name).collect();
        assert_eq!(names, vec!["Foreign", "Valid"]);

        let repaired = reloaded.get(moved_id).expect("foreign manifest is kept");
        assert_eq!(repaired.id, moved_id);

        let stored: Instance = serde_json::from_str(
            &std::fs::read_to_string(moved_dir.join(INSTANCE_FILE)).expect("read"),
        )
        .expect("valid json");
        assert_eq!(stored.id, moved_id);
    }
}
