use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use crate::core::download::{self, DownloadItem, DEFAULT_CONCURRENCY};
use crate::core::events::{EventSink, ProgressStage};
use crate::core::fs::write_json_atomic;
use crate::core::instances::{Instance, LoaderKind, LAUNCH_PROFILE_FILE};
use crate::core::java::JavaManager;
use crate::core::launch_profile::{
    LaunchLogging, LaunchProfile, LAUNCH_PROFILE_SCHEMA, NATIVES_DIR_RELATIVE,
};
use crate::core::loaders::{self, LoaderInstallContext, LoaderInstallResult};
use crate::core::manifest::{
    asset_download_items, extract_natives, legacy_asset_mappings, resolve_libraries, AssetIndex,
    AssetIndexInfo, Environment, LibraryKind, ManifestService, ResolvedLibrary, VersionArguments,
    VersionJson, VANILLA_LIBRARIES_URL,
};
use crate::core::paths::AppPaths;
use crate::core::progress::ProgressReporter;
use crate::core::util::now_ms;
use crate::error::{AppError, AppResult};

const SHARED_LIBRARIES_ROOT: &str = "libraries";
const LOG_CONFIGS_SUBDIR: &str = "assets/log_configs";
const LEGACY_RESOURCES_DIR: &str = "resources";

/// Orchestrates instance installation: vanilla metadata, client jar, libraries,
/// natives, assets, logging config, Java runtime and the loader (if any), then
/// writes the resolved `version.json` launch profile into the instance folder.
pub struct Installer {
    paths: AppPaths,
    manifest: Arc<ManifestService>,
    java: Arc<JavaManager>,
    events: Arc<dyn EventSink>,
    /// Instances with an installation currently in flight.
    active: Mutex<HashSet<Uuid>>,
    /// Serializes installer-based loaders (Forge / NeoForge).
    loader_installer_lock: AsyncMutex<()>,
}

/// Removes the instance from the active set even on early returns.
struct InstallGuard<'a> {
    active: &'a Mutex<HashSet<Uuid>>,
    id: Uuid,
}

impl Drop for InstallGuard<'_> {
    fn drop(&mut self) {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active.remove(&self.id);
    }
}

impl Installer {
    pub fn new(
        paths: AppPaths,
        manifest: Arc<ManifestService>,
        java: Arc<JavaManager>,
        events: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            paths,
            manifest,
            java,
            events,
            active: Mutex::new(HashSet::new()),
            loader_installer_lock: AsyncMutex::new(()),
        }
    }

    fn claim(&self, id: Uuid) -> AppResult<InstallGuard<'_>> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !active.insert(id) {
            return Err(AppError::invalid_input(
                "this instance is already being installed",
            ));
        }
        Ok(InstallGuard {
            active: &self.active,
            id,
        })
    }

    /// Installs everything the instance needs to launch and writes its
    /// `version.json`. Emits `launcher://progress` updates throughout.
    pub async fn install(&self, instance: &Instance) -> AppResult<LaunchProfile> {
        let _guard = self.claim(instance.id)?;
        let reporter = ProgressReporter::new(
            self.events.clone(),
            format!("install-{}", instance.id),
            Some(instance.id),
        );

        match self.run(instance, &reporter).await {
            Ok(profile) => {
                reporter.finish(ProgressStage::CheckingFiles, Some("Instance installed"));
                Ok(profile)
            }
            Err(error) => {
                tracing::warn!(instance = %instance.id, error = %error, "instance installation failed");
                reporter.fail(ProgressStage::Error, &error.to_string());
                Err(error)
            }
        }
    }

    async fn run(
        &self,
        instance: &Instance,
        reporter: &ProgressReporter,
    ) -> AppResult<LaunchProfile> {
        let mc_version = instance.mc_version.as_str();
        let instance_dir = self.paths.instances_dir().join(instance.id.to_string());
        let game_dir = instance_dir.join(".minecraft");

        // 1. Vanilla version metadata (manifest + SHA-1 verified version JSON).
        reporter.start(
            ProgressStage::CheckingFiles,
            Some("Resolving Minecraft version"),
        );
        let vanilla = self.manifest.version_json(mc_version).await?;
        if let Some(parent) = &vanilla.inherits_from {
            return Err(AppError::Other(format!(
                "Version {mc_version} inherits from {parent}, which is not supported for vanilla profiles"
            )));
        }
        let java_major = resolve_java_major(&vanilla);

        let environment = Environment::current();
        let vanilla_libraries =
            resolve_libraries(&vanilla.libraries, &environment, VANILLA_LIBRARIES_URL);

        // 2. Client jar.
        let client = vanilla
            .downloads
            .as_ref()
            .and_then(|downloads| downloads.client.as_ref())
            .ok_or_else(|| {
                AppError::Other(format!("Version {mc_version} has no client download"))
            })?;
        let client_relative = format!("versions/{mc_version}/{mc_version}.jar");
        let client_destination = self
            .paths
            .versions_dir()
            .join(mc_version)
            .join(format!("{mc_version}.jar"));
        let version_message = format!("Minecraft {mc_version}");
        reporter.update(
            ProgressStage::DownloadingVersion,
            0,
            Some(1),
            Some(&version_message),
        );
        download::fetch_many(
            vec![DownloadItem {
                url: client.url.clone(),
                destination: client_destination,
                sha1: client.sha1.clone(),
                size: client.size,
            }],
            1,
            |progress| {
                reporter.update(
                    ProgressStage::DownloadingVersion,
                    progress.completed,
                    Some(progress.total),
                    Some(&version_message),
                );
            },
        )
        .await?;

        // 3. Vanilla libraries (classpath jars and native archives).
        //    Modern native jars are both extracted and put on the classpath, so
        //    the same destination can appear twice; download each file once.
        let mut seen_destinations = std::collections::HashSet::new();
        let library_items: Vec<DownloadItem> = vanilla_libraries
            .iter()
            .filter_map(|library| self.library_item(library))
            .filter(|item| seen_destinations.insert(item.destination.clone()))
            .collect();
        let library_total = library_items.len() as u64;
        reporter.update(
            ProgressStage::DownloadingLibraries,
            0,
            Some(library_total),
            None,
        );
        download::fetch_many(library_items, DEFAULT_CONCURRENCY, |progress| {
            reporter.update(
                ProgressStage::DownloadingLibraries,
                progress.completed,
                Some(progress.total),
                None,
            );
        })
        .await?;

        // 4. Natives: always start from a clean directory for the fresh install.
        let natives_dir = instance_dir.join(NATIVES_DIR_RELATIVE);
        if natives_dir.exists() {
            let natives_clone = natives_dir.clone();
            tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&natives_clone))
                .await
                .map_err(join_error)??;
        }
        let vanilla_natives: Vec<ResolvedLibrary> = vanilla_libraries
            .iter()
            .filter(|library| library.kind.is_native())
            .cloned()
            .collect();
        if !vanilla_natives.is_empty() {
            reporter.update(
                ProgressStage::DownloadingLibraries,
                library_total,
                Some(library_total.max(1)),
                Some("Extracting native libraries"),
            );
            self.extract_native_libraries(
                &vanilla_natives,
                &[self.paths.libraries_dir()],
                &natives_dir,
            )
            .await?;
        }

        // 5. Assets.
        let mut legacy_assets_unpacked = false;
        if let Some(asset_index) = &vanilla.asset_index {
            legacy_assets_unpacked = self
                .install_assets(asset_index, &game_dir, reporter)
                .await?;
        }

        // 6. Logging configuration (referenced by the launch profile).
        let logging = self.install_logging(&vanilla).await?;

        // 7. Java runtime: required for the loader installer and later for launch.
        self.java.ensure(java_major, reporter).await?;

        // 8. Loader installation (skipped for vanilla).
        let loader_result = if instance.loader == LoaderKind::Vanilla {
            None
        } else {
            let provider = loaders::provider(instance.loader);
            let context = LoaderInstallContext {
                mc_version,
                loader_version: &instance.loader_version,
                java_major,
                paths: &self.paths,
                java: &self.java,
                reporter,
                installer_lock: &self.loader_installer_lock,
            };
            Some(provider.install(&context).await?)
        };

        // 9. Loader-provided natives, if any (installed libraries live in the loader root).
        if let Some(result) = &loader_result {
            let loader_natives: Vec<ResolvedLibrary> = result
                .libraries
                .iter()
                .filter(|library| library.kind.is_native())
                .cloned()
                .collect();
            if !loader_natives.is_empty() {
                let mut roots = Vec::new();
                if let Some(root) = &result.library_root {
                    roots.push(self.paths.shared_dir().join(root));
                }
                roots.push(self.paths.libraries_dir());
                self.extract_native_libraries(&loader_natives, &roots, &natives_dir)
                    .await?;
            }
        }

        // 10. Merge everything into the launch profile and persist it.
        let profile = self.build_profile(
            instance,
            &vanilla,
            java_major,
            vanilla_libraries,
            &client_relative,
            loader_result,
            logging,
            legacy_assets_unpacked,
        );
        write_json_atomic(&instance_dir.join(LAUNCH_PROFILE_FILE), &profile)?;

        tracing::info!(
            instance = %instance.id,
            mc = %instance.mc_version,
            loader = %instance.loader,
            loader_version = %instance.loader_version,
            classpath = profile.classpath.len(),
            "instance installed"
        );
        Ok(profile)
    }

    async fn install_assets(
        &self,
        info: &AssetIndexInfo,
        game_dir: &Path,
        reporter: &ProgressReporter,
    ) -> AppResult<bool> {
        if !loaders::is_safe_component(&info.id) {
            return Err(AppError::invalid_input(format!(
                "invalid asset index id \"{}\"",
                info.id
            )));
        }

        let index_path = self
            .paths
            .assets_indexes_dir()
            .join(format!("{}.json", info.id));
        reporter.update(
            ProgressStage::DownloadingAssets,
            0,
            None,
            Some("Asset index"),
        );
        download::fetch_many(
            vec![DownloadItem {
                url: info.url.clone(),
                destination: index_path.clone(),
                sha1: info.sha1.clone(),
                size: info.size,
            }],
            1,
            |_| {},
        )
        .await?;

        let raw = tokio::fs::read(&index_path).await?;
        let index: AssetIndex = serde_json::from_slice(&raw).map_err(|error| {
            AppError::Other(format!("Invalid asset index {}: {error}", info.id))
        })?;

        let items = asset_download_items(&index, &self.paths.assets_objects_dir());
        reporter.update(
            ProgressStage::DownloadingAssets,
            0,
            Some(items.len() as u64),
            None,
        );
        download::fetch_many(items, DEFAULT_CONCURRENCY, |progress| {
            reporter.update(
                ProgressStage::DownloadingAssets,
                progress.completed,
                Some(progress.total),
                None,
            );
        })
        .await?;

        let unpack_legacy = index.virtual_assets || index.map_to_resources;
        if unpack_legacy {
            let mappings = legacy_asset_mappings(&index, &self.paths.assets_objects_dir());
            let resources_dir = game_dir.join(LEGACY_RESOURCES_DIR);
            tokio::task::spawn_blocking(move || -> AppResult<()> {
                if resources_dir.exists() {
                    std::fs::remove_dir_all(&resources_dir)?;
                }
                std::fs::create_dir_all(&resources_dir)?;
                for (source, relative) in mappings {
                    let destination = resources_dir.join(relative);
                    if let Some(parent) = destination.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::copy(&source, &destination)?;
                }
                Ok(())
            })
            .await
            .map_err(join_error)??;
            tracing::debug!(index = %info.id, "legacy assets unpacked into .minecraft/resources");
        }

        Ok(unpack_legacy)
    }

    async fn install_logging(&self, vanilla: &VersionJson) -> AppResult<Option<LaunchLogging>> {
        let Some(client) = vanilla
            .logging
            .as_ref()
            .and_then(|logging| logging.client.as_ref())
        else {
            return Ok(None);
        };
        let Some(file_name) = Path::new(&client.file.id)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| loaders::is_safe_component(name))
        else {
            tracing::warn!(id = %client.file.id, "skipping log config with an unsafe file name");
            return Ok(None);
        };

        let destination = self.paths.log_configs_dir().join(file_name);
        download::fetch_many(
            vec![DownloadItem {
                url: client.file.url.clone(),
                destination,
                sha1: client.file.sha1.clone(),
                size: client.file.size,
            }],
            1,
            |_| {},
        )
        .await?;

        Ok(Some(LaunchLogging {
            argument: client.argument.clone(),
            file: format!("{LOG_CONFIGS_SUBDIR}/{file_name}"),
        }))
    }

    fn library_item(&self, library: &ResolvedLibrary) -> Option<DownloadItem> {
        let url = library.url.clone()?;
        Some(DownloadItem {
            url,
            destination: self.paths.libraries_dir().join(&library.path),
            sha1: library.sha1.clone(),
            size: library.size,
        })
    }

    /// Extracts native archives into `natives_dir`, looking each archive up in
    /// `roots` in order.
    async fn extract_native_libraries(
        &self,
        libraries: &[ResolvedLibrary],
        roots: &[PathBuf],
        natives_dir: &Path,
    ) -> AppResult<()> {
        let libraries = libraries.to_vec();
        let roots = roots.to_vec();
        let natives_dir = natives_dir.to_path_buf();

        tokio::task::spawn_blocking(move || -> AppResult<()> {
            std::fs::create_dir_all(&natives_dir)?;
            for library in &libraries {
                let LibraryKind::Native { excludes } = &library.kind else {
                    continue;
                };
                let Some(archive) = roots
                    .iter()
                    .map(|root| root.join(&library.path))
                    .find(|path| path.is_file())
                else {
                    return Err(AppError::Other(format!(
                        "Native library {} was not found in the library roots",
                        library.path
                    )));
                };
                let extracted = extract_natives(&archive, &natives_dir, excludes)?;
                tracing::debug!(library = %library.name, extracted, "native library extracted");
            }
            Ok(())
        })
        .await
        .map_err(join_error)?
    }

    #[allow(clippy::too_many_arguments)]
    fn build_profile(
        &self,
        instance: &Instance,
        vanilla: &VersionJson,
        java_major: u32,
        vanilla_libraries: Vec<ResolvedLibrary>,
        client_jar: &str,
        loader: Option<LoaderInstallResult>,
        logging: Option<LaunchLogging>,
        legacy_assets_unpacked: bool,
    ) -> LaunchProfile {
        let mut library_roots = vec![SHARED_LIBRARIES_ROOT.to_owned()];
        let mut classpath: Vec<String> = Vec::new();
        let mut client_jars: Vec<String> = Vec::new();

        let mut main_class = vanilla.main_class.clone();
        let mut required_java = java_major;
        let mut arguments = vanilla.arguments.clone();
        let mut minecraft_arguments = vanilla.minecraft_arguments.clone();

        // Loader overlay first: its libraries take precedence over vanilla ones.
        if let Some(loader) = loader {
            if !loader.main_class.is_empty() {
                main_class = loader.main_class;
            }
            if let Some(root) = loader.library_root {
                if !library_roots.contains(&root) {
                    library_roots.push(root);
                }
            }
            for jar in loader.client_jars {
                push_unique(&mut client_jars, jar);
            }
            if let Some(loader_java) = loader.java_major {
                required_java = required_java.max(loader_java);
            }
            for library in &loader.libraries {
                if library.on_classpath {
                    push_unique(&mut classpath, library.path.clone());
                }
            }
            if let Some(loader_arguments) = loader.arguments {
                let merged = arguments.get_or_insert_with(VersionArguments::default);
                merged.game.extend(loader_arguments.game);
                merged.jvm.extend(loader_arguments.jvm);
            }
            // Legacy Forge profiles ship their own complete argument string
            // (including the vanilla arguments plus tweak classes).
            if loader.minecraft_arguments.is_some() {
                minecraft_arguments = loader.minecraft_arguments;
            }
        }

        // Vanilla libraries fill in the rest; duplicates are skipped.
        for library in &vanilla_libraries {
            if library.on_classpath {
                push_unique(&mut classpath, library.path.clone());
            }
        }
        push_unique(&mut client_jars, client_jar.to_owned());

        LaunchProfile {
            schema_version: LAUNCH_PROFILE_SCHEMA,
            instance_id: instance.id,
            mc_version: instance.mc_version.clone(),
            loader: instance.loader,
            loader_version: instance.loader_version.clone(),
            version_type: vanilla.kind.clone(),
            main_class,
            java_major: required_java,
            asset_index: vanilla.asset_index.clone(),
            arguments: arguments.filter(|args| !args.is_empty()),
            minecraft_arguments,
            classpath,
            library_roots,
            client_jars,
            natives_dir: NATIVES_DIR_RELATIVE.to_owned(),
            logging,
            legacy_assets_unpacked,
            installed_at: now_ms(),
        }
    }
}

/// Java major required by a vanilla version descriptor (<= 1.16.5 descriptors
/// carry `javaVersion.majorVersion = 8`; missing values default to 8).
pub fn resolve_java_major(vanilla: &VersionJson) -> u32 {
    vanilla
        .java_version
        .as_ref()
        .map(|java| java.major_version)
        .filter(|major| *major > 0)
        .unwrap_or(8)
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.contains(&value) {
        list.push(value);
    }
}

fn join_error(error: tokio::task::JoinError) -> AppError {
    AppError::Other(format!("Background task failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::accounts::AccountsSnapshot;
    use crate::core::events::{GameLogEvent, GameStatusEvent, ProgressUpdate};
    use crate::core::manifest::{ArgumentValue, Library};
    use crate::core::settings::Settings;
    use uuid::Uuid;

    struct NullSink;

    impl EventSink for NullSink {
        fn instances_changed(&self, _instances: &[Instance]) {}
        fn settings_changed(&self, _settings: &Settings) {}
        fn progress(&self, _update: &ProgressUpdate) {}
        fn game_status(&self, _status: &GameStatusEvent) {}
        fn game_log(&self, _log: &GameLogEvent) {}
        fn accounts_changed(&self, _snapshot: &AccountsSnapshot) {}
    }

    fn installer(paths: &AppPaths) -> Installer {
        Installer::new(
            paths.clone(),
            Arc::new(ManifestService::new(paths)),
            Arc::new(JavaManager::new(paths.runtimes_dir())),
            Arc::new(NullSink),
        )
    }

    fn sample_instance(loader: LoaderKind, loader_version: &str) -> Instance {
        Instance {
            id: Uuid::new_v4(),
            name: "Test".into(),
            mc_version: "1.21.4".into(),
            loader,
            loader_version: loader_version.into(),
            memory_mb: 4096,
            jvm_args: Vec::new(),
            mods_count: 0,
            installed: false,
            created_at: 1,
            last_launched_at: None,
        }
    }

    fn vanilla_json(libraries: &str) -> VersionJson {
        let json = format!(
            r#"{{
                "id": "1.21.4",
                "mainClass": "net.minecraft.client.main.Main",
                "javaVersion": {{ "majorVersion": 21 }},
                "assetIndex": {{ "id": "19", "url": "https://example.invalid/19.json", "sha1": "idx" }},
                "arguments": {{ "game": ["--username"], "jvm": ["-cp", "${{classpath}}"] }},
                "libraries": {libraries}
            }}"#
        );
        serde_json::from_str(&json).expect("valid vanilla json")
    }

    fn resolved(name: &str, path: &str, kind: LibraryKind) -> ResolvedLibrary {
        let on_classpath = !kind.is_native();
        ResolvedLibrary {
            name: name.into(),
            path: path.into(),
            url: None,
            sha1: None,
            size: None,
            kind,
            on_classpath,
        }
    }

    #[test]
    fn java_major_defaults_to_eight_without_java_version() {
        let vanilla: VersionJson = serde_json::from_str(
            r#"{"id":"b1.7.3","mainClass":"net.minecraft.launchwrapper.Launch"}"#,
        )
        .expect("valid");
        assert_eq!(resolve_java_major(&vanilla), 8);

        let modern = vanilla_json("[]");
        assert_eq!(resolve_java_major(&modern), 21);
    }

    #[test]
    fn vanilla_profile_keeps_arguments_and_skips_natives_in_classpath() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let tool = installer(&paths);
        let instance = sample_instance(LoaderKind::Vanilla, "");
        let vanilla = vanilla_json("[]");

        let vanilla_libraries = vec![
            resolved(
                "com.example:lib:1.0",
                "com/example/lib/1.0/lib-1.0.jar",
                LibraryKind::Classpath,
            ),
            resolved(
                "com.example:native:1.0:natives-windows",
                "com/example/native/1.0/native-1.0-natives-windows.jar",
                LibraryKind::Native {
                    excludes: vec!["META-INF/".into()],
                },
            ),
        ];

        let profile = tool.build_profile(
            &instance,
            &vanilla,
            21,
            vanilla_libraries,
            "versions/1.21.4/1.21.4.jar",
            None,
            None,
            false,
        );

        assert_eq!(profile.main_class, "net.minecraft.client.main.Main");
        assert_eq!(profile.java_major, 21);
        assert_eq!(profile.classpath, vec!["com/example/lib/1.0/lib-1.0.jar"]);
        assert_eq!(profile.library_roots, vec!["libraries"]);
        assert_eq!(profile.client_jars, vec!["versions/1.21.4/1.21.4.jar"]);
        assert_eq!(profile.natives_dir, ".minecraft/natives");
        assert_eq!(profile.loader, LoaderKind::Vanilla);
        let arguments = profile.arguments.expect("arguments");
        assert_eq!(arguments.game.len(), 1);
        assert_eq!(arguments.jvm.len(), 2);
        assert_eq!(profile.asset_index.expect("asset index").id, "19");
    }

    #[test]
    fn loader_overlay_precedes_vanilla_libraries_and_appends_arguments() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let tool = installer(&paths);
        let instance = sample_instance(LoaderKind::Forge, "1.21.4-54.1.22");
        let vanilla = vanilla_json("[]");

        let vanilla_libraries = vec![
            resolved(
                "com.example:shared:1.0",
                "com/example/shared/1.0/shared-1.0.jar",
                LibraryKind::Classpath,
            ),
            resolved(
                "com.example:vanilla-only:1.0",
                "com/example/vanilla-only/1.0/vanilla-only-1.0.jar",
                LibraryKind::Classpath,
            ),
        ];

        let loader = LoaderInstallResult {
            main_class: "cpw.mods.bootstraplauncher.BootstrapLauncher".into(),
            arguments: Some(VersionArguments {
                game: vec![ArgumentValue::Plain("--launchTarget".into()), ArgumentValue::Plain("forgeclient".into())],
                jvm: vec![ArgumentValue::Plain("-Dforge.jvm=1".into())],
            }),
            minecraft_arguments: None,
            libraries: vec![
                resolved("net.minecraftforge:forge:1.21.4-54.1.22:universal", "net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-universal.jar", LibraryKind::Classpath),
                resolved("com.example:shared:1.0", "com/example/shared/1.0/shared-1.0.jar", LibraryKind::Classpath),
                resolved("com.example:loader-native:1.0:natives-windows", "com/example/loader-native/1.0/loader-native-1.0-natives-windows.jar", LibraryKind::Native { excludes: vec!["META-INF/".into()] }),
            ],
            library_root: Some("loaders/forge/1.21.4-54.1.22/libraries".into()),
            client_jars: vec!["loaders/forge/1.21.4-54.1.22/versions/1.21.4-forge-54.1.22/1.21.4-forge-54.1.22.jar".into()],
            java_major: Some(17),
        };

        let profile = tool.build_profile(
            &instance,
            &vanilla,
            21,
            vanilla_libraries,
            "versions/1.21.4/1.21.4.jar",
            Some(loader),
            None,
            false,
        );

        assert_eq!(
            profile.main_class,
            "cpw.mods.bootstraplauncher.BootstrapLauncher"
        );
        assert_eq!(profile.java_major, 21, "max(vanilla 21, loader 17)");
        assert_eq!(
            profile.classpath,
            vec![
                "net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-universal.jar",
                "com/example/shared/1.0/shared-1.0.jar",
                "com/example/vanilla-only/1.0/vanilla-only-1.0.jar",
            ],
            "loader libraries first, duplicates and natives skipped"
        );
        assert_eq!(
            profile.library_roots,
            vec!["libraries", "loaders/forge/1.21.4-54.1.22/libraries"]
        );
        assert_eq!(
            profile.client_jars,
            vec![
                "loaders/forge/1.21.4-54.1.22/versions/1.21.4-forge-54.1.22/1.21.4-forge-54.1.22.jar",
                "versions/1.21.4/1.21.4.jar",
            ],
            "loader client jar precedes the vanilla jar"
        );

        let arguments = profile.arguments.expect("arguments");
        let game: Vec<&str> = arguments
            .game
            .iter()
            .map(|value| match value {
                ArgumentValue::Plain(value) => value.as_str(),
                _ => "<conditional>",
            })
            .collect();
        assert_eq!(game, vec!["--username", "--launchTarget", "forgeclient"]);
        let jvm: Vec<&str> = arguments
            .jvm
            .iter()
            .map(|value| match value {
                ArgumentValue::Plain(value) => value.as_str(),
                _ => "<conditional>",
            })
            .collect();
        assert_eq!(jvm, vec!["-cp", "${classpath}", "-Dforge.jvm=1"]);
    }

    #[test]
    fn legacy_loader_minecraft_arguments_replace_vanilla_string() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let tool = installer(&paths);
        let instance = sample_instance(LoaderKind::Forge, "1.12.2-14.23.5.2860");

        let vanilla: VersionJson = serde_json::from_str(
            r#"{"id":"1.12.2","mainClass":"net.minecraft.client.main.Main","minecraftArguments":"--username ${auth_player_name}","libraries":[]}"#,
        )
        .expect("valid vanilla");
        let loader = LoaderInstallResult {
            main_class: "net.minecraft.launchwrapper.Launch".into(),
            arguments: None,
            minecraft_arguments: Some("--username ${auth_player_name} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker".into()),
            libraries: vec![resolved("net.minecraftforge:forge:1.12.2-14.23.5.2860", "net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860.jar", LibraryKind::Classpath)],
            library_root: Some("loaders/forge/1.12.2-14.23.5.2860/libraries".into()),
            client_jars: vec!["loaders/forge/1.12.2-14.23.5.2860/versions/1.12.2-forge-14.23.5.2860/1.12.2-forge-14.23.5.2860.jar".into()],
            java_major: None,
        };

        let profile = tool.build_profile(
            &instance,
            &vanilla,
            8,
            Vec::new(),
            "versions/1.12.2/1.12.2.jar",
            Some(loader),
            None,
            false,
        );

        assert_eq!(profile.main_class, "net.minecraft.launchwrapper.Launch");
        assert!(profile.arguments.is_none(), "no modern arguments section");
        let legacy = profile.minecraft_arguments.expect("legacy args");
        assert!(legacy.contains("--tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker"));
        assert_eq!(
            profile.client_jars,
            vec![
                "loaders/forge/1.12.2-14.23.5.2860/versions/1.12.2-forge-14.23.5.2860/1.12.2-forge-14.23.5.2860.jar",
                "versions/1.12.2/1.12.2.jar",
            ]
        );
    }

    #[test]
    fn library_rule_filtering_is_applied_before_profile_merge() {
        // Ensures the Library model used by the installer round-trips through
        // the same resolver that runtime metadata uses.
        let libraries: Vec<Library> = serde_json::from_str(
            r#"[{"name":"com.example:win:1.0","url":"https://example.invalid/","rules":[{"action":"allow","os":{"name":"windows"}}]}]"#,
        )
        .expect("libraries");
        let resolved = resolve_libraries(
            &libraries,
            &Environment::current(),
            "https://example.invalid/",
        );
        if Environment::current().os_name == "windows" {
            assert_eq!(resolved.len(), 1);
        } else {
            assert!(resolved.is_empty());
        }
    }
}
