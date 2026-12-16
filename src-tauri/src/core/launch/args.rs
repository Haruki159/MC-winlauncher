use std::collections::HashMap;
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::core::instances::Instance;
use crate::core::launch_profile::LaunchProfile;
use crate::core::manifest::{rules_allow, ArgumentValue, ArgumentValues, Environment};
use crate::core::paths::AppPaths;
use crate::core::util::hex_encode;
use crate::error::{AppError, AppResult};

pub const LAUNCHER_NAME: &str = "WinLauncher";
/// Values used for `${resolution_width}` / `${resolution_height}` when a
/// version references them. The `has_custom_resolution` feature is off, so
/// vanilla only expands those arguments when the feature is enabled.
pub const DEFAULT_WINDOW_WIDTH: u32 = 854;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 480;

/// Account data substituted into the game arguments.
///
/// Phase 4 only has an offline-style placeholder account; the account module
/// (phase 5) fills the same structure from Microsoft / Ely.by sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchAccount {
    pub username: String,
    /// UUID in the canonical dashed form.
    pub uuid: String,
    pub access_token: String,
    /// `msa` for Microsoft accounts, `legacy` for offline/legacy ones.
    pub user_type: String,
    pub xuid: Option<String>,
    pub client_id: Option<String>,
}

impl LaunchAccount {
    /// Offline-style account: deterministic offline UUID, dummy token. Enough
    /// to start the game and play in singleplayer until phase 5 adds real auth.
    pub fn offline(username: &str) -> Self {
        Self {
            username: username.to_owned(),
            uuid: offline_uuid(username),
            access_token: "0".to_owned(),
            user_type: "legacy".to_owned(),
            xuid: None,
            client_id: None,
        }
    }

    /// UUID without dashes, as the game expects it in `${auth_uuid}`.
    pub fn undashed_uuid(&self) -> String {
        self.uuid.replace('-', "")
    }
}

/// Deterministic offline-mode UUID: RFC 4122 version 3 (MD5) of
/// `OfflinePlayer:<username>`, identical to what vanilla servers compute.
pub fn offline_uuid(username: &str) -> String {
    let digest = Md5::digest(format!("OfflinePlayer:{username}").as_bytes());
    let mut bytes: [u8; 16] = digest.into();
    bytes[6] = (bytes[6] & 0x0f) | 0x30; // version 3
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
    let hex = hex_encode(&bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Complete command line for the game process, ready to be spawned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLaunch {
    /// Java executable (console launcher; the caller hides the console window).
    pub program: PathBuf,
    /// JVM options, main class and game arguments.
    pub args: Vec<String>,
    /// Instance `.minecraft` directory.
    pub working_dir: PathBuf,
}

/// Extra JVM agent injected before the main class. authlib-injector is used
/// for accounts on custom Yggdrasil servers (Ely.by).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JvmInjector {
    /// Path to the verified `authlib-injector.jar`.
    pub jar: PathBuf,
    /// API root passed to authlib-injector (`ely.by` is resolved via ALI).
    pub api_root: String,
    /// Base64-encoded Yggdrasil API metadata for prefetching.
    pub prefetched_metadata_base64: String,
}

/// Builds the launch command line from an installed instance.
///
/// * resolves every classpath library across `library_roots` and the client
///   jar(s) against the shared directory, failing with a readable error when
///   files are missing;
/// * injects `-Xmx` from the instance memory setting, the user's extra JVM
///   arguments and the log4j configuration argument;
/// * evaluates Mojang argument rules for the current OS and appends the
///   loader's arguments (loader arguments come last);
/// * substitutes `${...}` placeholders (account, paths, classpath, versions),
///   including legacy `minecraftArguments` strings.
pub fn prepare_launch(
    instance: &Instance,
    profile: &LaunchProfile,
    paths: &AppPaths,
    account: &LaunchAccount,
    java_executable: &Path,
    injector: Option<&JvmInjector>,
) -> AppResult<PreparedLaunch> {
    let instance_dir = paths.instances_dir().join(instance.id.to_string());
    let game_dir = instance_dir.join(".minecraft");
    let shared = paths.shared_dir();
    let natives_dir = join_relative(&instance_dir, &profile.natives_dir);
    let assets_root = shared.join("assets");

    // Classpath: loader/vanilla libraries first, then the client jar(s).
    let library_roots: Vec<PathBuf> = if profile.library_roots.is_empty() {
        vec![shared.join("libraries")]
    } else {
        profile
            .library_roots
            .iter()
            .map(|root| shared.join(root))
            .collect()
    };
    let mut missing: Vec<String> = Vec::new();
    let mut classpath_files: Vec<PathBuf> = Vec::new();
    for entry in &profile.classpath {
        match library_roots
            .iter()
            .map(|root| root.join(entry))
            .find(|candidate| candidate.is_file())
        {
            Some(found) => classpath_files.push(found),
            None => missing.push(entry.clone()),
        }
    }
    for entry in &profile.client_jars {
        let candidate = shared.join(entry);
        if candidate.is_file() {
            classpath_files.push(candidate);
        } else {
            missing.push(entry.clone());
        }
    }
    if !missing.is_empty() {
        let examples = missing
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        return Err(AppError::Other(format!(
            "The instance files are incomplete ({} missing). Delete and recreate the instance from the Versions tab. Missing: {examples}",
            missing.len()
        )));
    }

    let classpath_separator = if cfg!(windows) { ";" } else { ":" };
    let classpath = classpath_files
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(classpath_separator);

    // Forge/NeoForge profiles expand `${library_directory}` to their own
    // installer libraries root (the last root), Fabric/vanilla to `libraries`.
    let library_directory = library_roots
        .last()
        .cloned()
        .unwrap_or_else(|| shared.join("libraries"));
    let game_assets = if profile.legacy_assets_unpacked {
        game_dir.join("resources")
    } else {
        assets_root.clone()
    };

    let environment = Environment::current();
    let mut jvm_args: Vec<String> = Vec::new();

    // 1. Memory from the instance settings.
    jvm_args.push(format!("-Xmx{}M", instance.memory_mb.max(512)));
    // 2. User-provided extra JVM arguments come before version arguments so
    //    they can override JVM defaults.
    jvm_args.extend(instance.jvm_args.iter().cloned());
    // 3. Log4j configuration from the version JSON (if the file was installed).
    if let Some(logging) = &profile.logging {
        let log_path = shared.join(&logging.file);
        if log_path.is_file() {
            jvm_args.push(
                logging
                    .argument
                    .replace("${path}", &log_path.to_string_lossy()),
            );
        } else {
            tracing::warn!(path = %log_path.display(), "log config is missing; launching without it");
        }
    }
    // 3b. authlib-injector (Ely.by): the agent must appear before the main class.
    if let Some(injector) = injector {
        jvm_args.push(format!(
            "-javaagent:{}={}",
            injector.jar.to_string_lossy(),
            injector.api_root
        ));
        jvm_args.push(format!(
            "-Dauthlibinjector.yggdrasil.prefetched={}",
            injector.prefetched_metadata_base64
        ));
    }
    // 4. Version + loader JVM arguments (rules evaluated for the current OS).
    //    Legacy versions (<= 1.12.2 and old Forge profiles) have no
    //    `arguments.jvm`: the launcher itself must supply the natives path
    //    and the classpath for them.
    let version_jvm = profile
        .arguments
        .as_ref()
        .map(|arguments| evaluate_arguments(&arguments.jvm, &environment))
        .unwrap_or_default();
    let has_classpath = version_jvm
        .iter()
        .any(|arg| arg == "-cp" || arg == "-classpath" || arg.contains("${classpath}"));
    let has_natives = version_jvm
        .iter()
        .any(|arg| arg.contains("java.library.path"));
    if !has_natives {
        jvm_args.push("-Djava.library.path=${natives_directory}".to_owned());
    }
    if !has_classpath {
        jvm_args.push("-cp".to_owned());
        jvm_args.push("${classpath}".to_owned());
    }
    jvm_args.extend(version_jvm);

    // 5. Game arguments: modern `arguments.game` or legacy `minecraftArguments`.
    let mut game_args: Vec<String> = Vec::new();
    match &profile.minecraft_arguments {
        Some(legacy) if legacy.trim().is_empty() => {}
        Some(legacy) => {
            game_args.extend(legacy.split_whitespace().map(str::to_owned));
        }
        None => {
            if let Some(arguments) = &profile.arguments {
                game_args.extend(evaluate_arguments(&arguments.game, &environment));
            }
        }
    }

    // 6. Placeholder substitution for JVM options, main class and game arguments.
    let values = placeholder_values(
        instance,
        profile,
        account,
        &Paths {
            game_directory: &game_dir,
            assets_root: &assets_root,
            game_assets: &game_assets,
            assets_index_name: profile
                .asset_index
                .as_ref()
                .map(|index| index.id.as_str())
                .unwrap_or(""),
            natives_directory: &natives_dir,
            library_directory: &library_directory,
            classpath: &classpath,
            classpath_separator,
        },
    );

    let mut args: Vec<String> = Vec::with_capacity(jvm_args.len() + game_args.len() + 1);
    args.extend(substitute_all(jvm_args, &values));
    args.push(substitute(&profile.main_class, &values));
    args.extend(substitute_all(game_args, &values));

    warn_about_unknown_placeholders(&args);

    Ok(PreparedLaunch {
        program: java_executable.to_path_buf(),
        args,
        working_dir: game_dir,
    })
}

/// Joins a `/`-separated relative path onto `base` component by component so
/// the result uses the platform separator consistently.
pub fn join_relative(base: &Path, relative: &str) -> PathBuf {
    relative
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

/// Evaluates a Mojang argument list: plain strings always pass, conditional
/// entries only when their rules allow the current environment.
fn evaluate_arguments(values: &[ArgumentValue], environment: &Environment) -> Vec<String> {
    let mut result = Vec::new();
    for value in values {
        match value {
            ArgumentValue::Plain(text) => result.push(text.clone()),
            ArgumentValue::Conditional { rules, value } => {
                if rules_allow(Some(rules), environment) {
                    match value {
                        ArgumentValues::One(text) => result.push(text.clone()),
                        ArgumentValues::Many(items) => result.extend(items.iter().cloned()),
                    }
                }
            }
        }
    }
    result
}

struct Paths<'a> {
    game_directory: &'a Path,
    assets_root: &'a Path,
    game_assets: &'a Path,
    assets_index_name: &'a str,
    natives_directory: &'a Path,
    library_directory: &'a Path,
    classpath: &'a str,
    classpath_separator: &'a str,
}

fn placeholder_values(
    instance: &Instance,
    profile: &LaunchProfile,
    account: &LaunchAccount,
    paths: &Paths<'_>,
) -> HashMap<&'static str, String> {
    let undashed_uuid = account.undashed_uuid();
    let mut values: HashMap<&'static str, String> = HashMap::new();

    // Account
    values.insert("auth_player_name", account.username.clone());
    values.insert("auth_uuid", undashed_uuid.clone());
    values.insert("auth_access_token", account.access_token.clone());
    values.insert(
        "auth_session",
        format!("token:{}:{undashed_uuid}", account.access_token),
    );
    values.insert("auth_xuid", account.xuid.clone().unwrap_or_default());
    values.insert("clientid", account.client_id.clone().unwrap_or_default());
    values.insert("user_type", account.user_type.clone());
    values.insert("user_properties", "{}".to_owned());

    // Version
    values.insert("version_name", instance.mc_version.clone());
    values.insert(
        "version_type",
        profile
            .version_type
            .clone()
            .unwrap_or_else(|| "release".to_owned()),
    );
    values.insert("assets_index_name", paths.assets_index_name.to_owned());

    // Paths
    values.insert(
        "game_directory",
        paths.game_directory.to_string_lossy().into_owned(),
    );
    values.insert(
        "assets_root",
        paths.assets_root.to_string_lossy().into_owned(),
    );
    values.insert(
        "game_assets",
        paths.game_assets.to_string_lossy().into_owned(),
    );
    values.insert(
        "natives_directory",
        paths.natives_directory.to_string_lossy().into_owned(),
    );
    values.insert(
        "library_directory",
        paths.library_directory.to_string_lossy().into_owned(),
    );
    values.insert("classpath", paths.classpath.to_owned());
    values.insert("classpath_separator", paths.classpath_separator.to_owned());

    // Launcher
    values.insert("launcher_name", LAUNCHER_NAME.to_owned());
    values.insert("launcher_version", env!("CARGO_PKG_VERSION").to_owned());

    // Features are disabled, but keep deterministic values for the placeholders.
    values.insert("resolution_width", DEFAULT_WINDOW_WIDTH.to_string());
    values.insert("resolution_height", DEFAULT_WINDOW_HEIGHT.to_string());

    values
}

/// Replaces `${name}` placeholders in a single pass, so substituted values
/// that happen to contain `${` are never expanded again. Unknown placeholders
/// are left intact and reported by [`warn_about_unknown_placeholders`].
fn substitute(input: &str, values: &HashMap<&'static str, String>) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find("${") {
        result.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                match values.get(name) {
                    Some(value) => result.push_str(value),
                    None => {
                        result.push_str(&rest[start..start + 2 + end + 1]);
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                result.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    result.push_str(rest);
    result
}

fn substitute_all(
    values: Vec<String>,
    replacements: &HashMap<&'static str, String>,
) -> Vec<String> {
    values
        .iter()
        .map(|value| substitute(value, replacements))
        .collect()
}

/// Logs a warning when a version profile references a placeholder the launcher
/// does not provide (helps diagnosing loader updates that introduce new ones).
fn warn_about_unknown_placeholders(args: &[String]) {
    let mut unknown: Vec<String> = Vec::new();
    for arg in args {
        let mut rest = arg.as_str();
        while let Some(start) = rest.find("${") {
            let after = &rest[start + 2..];
            let Some(end) = after.find('}') else {
                break;
            };
            let name = &after[..end];
            let token = format!("${{{name}}}");
            if !unknown.contains(&token) {
                unknown.push(token);
            }
            rest = &after[end + 1..];
        }
    }
    if !unknown.is_empty() {
        tracing::warn!(
            placeholders = %unknown.join(", "),
            "unresolved placeholders in the launch command; the game may not start correctly"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::instances::LoaderKind;
    use crate::core::launch_profile::{LAUNCH_PROFILE_SCHEMA, NATIVES_DIR_RELATIVE};
    use crate::core::manifest::{AssetIndexInfo, VersionArguments};
    use uuid::Uuid;

    fn test_instance(memory_mb: u32, extra_jvm: &[&str]) -> Instance {
        Instance {
            id: Uuid::new_v4(),
            name: "Test".into(),
            mc_version: "1.21.4".into(),
            loader: LoaderKind::Fabric,
            loader_version: "0.20.1".into(),
            memory_mb,
            jvm_args: extra_jvm.iter().map(|value| (*value).to_owned()).collect(),
            mods_count: 0,
            installed: true,
            created_at: 1,
            last_launched_at: None,
        }
    }

    fn test_profile(arguments: Option<VersionArguments>, legacy: Option<&str>) -> LaunchProfile {
        LaunchProfile {
            schema_version: LAUNCH_PROFILE_SCHEMA,
            instance_id: Uuid::nil(),
            mc_version: "1.21.4".into(),
            loader: LoaderKind::Fabric,
            loader_version: "0.20.1".into(),
            version_type: Some("release".into()),
            main_class: "net.fabricmc.loader.impl.launch.knot.KnotClient".into(),
            java_major: 21,
            asset_index: Some(AssetIndexInfo {
                id: "19".into(),
                sha1: None,
                size: None,
                total_size: None,
                url: "https://example.invalid/19.json".into(),
            }),
            arguments,
            minecraft_arguments: legacy.map(str::to_owned),
            classpath: vec!["com/example/lib/1.0/lib-1.0.jar".into()],
            library_roots: vec!["libraries".into()],
            client_jars: vec!["versions/1.21.4/1.21.4.jar".into()],
            natives_dir: NATIVES_DIR_RELATIVE.into(),
            logging: None,
            legacy_assets_unpacked: false,
            installed_at: 1,
        }
    }

    /// Creates `shared/...` files that `prepare_launch` validates.
    fn install_fake_files(paths: &AppPaths, profile: &LaunchProfile, instance_id: Uuid) {
        let shared = paths.shared_dir();
        for root in &profile.library_roots {
            for entry in &profile.classpath {
                let file = shared.join(root).join(entry);
                std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
                std::fs::write(file, b"jar").expect("write");
            }
        }
        for entry in &profile.client_jars {
            let file = shared.join(entry);
            std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
            std::fs::write(file, b"jar").expect("write");
        }
        let _ = instance_id;
    }

    fn arg_index(args: &[String], value: &str) -> Option<usize> {
        args.iter().position(|arg| arg == value)
    }

    #[test]
    fn offline_uuid_is_deterministic_and_well_formed() {
        let uuid = offline_uuid("Steve");
        // Reference value for java.util.UUID.nameUUIDFromBytes("OfflinePlayer:Steve").
        assert_eq!(uuid, "5627dd98-e6be-3c21-b8a8-e92344183641");
        assert_eq!(offline_uuid("Steve"), uuid);
        assert_ne!(offline_uuid("Alex"), uuid);
        assert_eq!(uuid.len(), 36);
        assert_eq!(uuid.chars().filter(|c| *c == '-').count(), 4);

        let account = LaunchAccount::offline("Steve");
        assert_eq!(account.user_type, "legacy");
        assert_eq!(account.undashed_uuid(), "5627dd98e6be3c21b8a8e92344183641");
    }

    #[test]
    fn modern_arguments_are_substituted_and_rules_evaluated() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let instance = test_instance(4096, &["-XX:+UseG1GC"]);
        let arguments: VersionArguments = serde_json::from_str(
            r#"{
                "game": [
                    "--username", "${auth_player_name}",
                    "--uuid", "${auth_uuid}",
                    "--accessToken", "${auth_access_token}",
                    "--userType", "${user_type}",
                    "--version", "${version_name}",
                    "--gameDir", "${game_directory}",
                    "--assetsDir", "${assets_root}",
                    "--assetIndex", "${assets_index_name}",
                    {"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"--demo"},
                    {"rules":[{"action":"allow","features":{"has_custom_resolution":true}}],"value":["--width","${resolution_width}"]}
                ],
                "jvm": [
                    "-Djava.library.path=${natives_directory}",
                    "-Dminecraft.launcher.brand=${launcher_name}",
                    "-Dminecraft.launcher.version=${launcher_version}",
                    "-cp", "${classpath}",
                    {"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"-Ddemo=true"},
                    {"rules":[{"action":"allow","os":{"name":"osx"}}],"value":"-XstartOnFirstThread"}
                ]
            }"#,
        )
        .expect("valid arguments");
        let profile = test_profile(Some(arguments), None);
        install_fake_files(&paths, &profile, instance.id);
        let account = LaunchAccount::offline("Steve");
        let java = Path::new("/opt/java/bin/java");

        let prepared =
            prepare_launch(&instance, &profile, &paths, &account, java, None).expect("prepared");
        let args = prepared.args;

        // Memory + user arguments come first.
        assert_eq!(args[0], "-Xmx4096M");
        assert_eq!(args[1], "-XX:+UseG1GC");
        assert_eq!(prepared.program, java);
        assert_eq!(
            prepared.working_dir,
            paths
                .instances_dir()
                .join(instance.id.to_string())
                .join(".minecraft")
        );

        // JVM arguments substituted; feature-gated and foreign-OS arguments dropped.
        let expected_lib = paths
            .shared_dir()
            .join("libraries")
            .join("com/example/lib/1.0/lib-1.0.jar");
        let expected_client = paths.shared_dir().join("versions/1.21.4/1.21.4.jar");
        let separator = if cfg!(windows) { ";" } else { ":" };
        let expected_classpath = format!(
            "{}{separator}{}",
            expected_lib.to_string_lossy(),
            expected_client.to_string_lossy()
        );
        let cp_index = arg_index(&args, "-cp").expect("-cp present");
        assert_eq!(args[cp_index + 1], expected_classpath);
        assert_eq!(
            args.iter().filter(|arg| arg.as_str() == "-cp").count(),
            1,
            "vanilla arguments already provide the classpath; no fallback -cp is added"
        );
        assert!(args.contains(&format!(
            "-Djava.library.path={}",
            paths
                .instances_dir()
                .join(instance.id.to_string())
                .join(".minecraft")
                .join("natives")
                .to_string_lossy()
        )));
        assert!(args.contains(&"-Dminecraft.launcher.brand=WinLauncher".to_owned()));
        assert!(args.contains(&format!(
            "-Dminecraft.launcher.version={}",
            env!("CARGO_PKG_VERSION")
        )));
        assert!(!args.iter().any(|arg| arg.contains("demo")));
        if Environment::current().os_name != "osx" {
            assert!(!args.contains(&"-XstartOnFirstThread".to_owned()));
        }

        // Main class sits between JVM options and game arguments.
        let main_index = arg_index(&args, "net.fabricmc.loader.impl.launch.knot.KnotClient")
            .expect("main class");
        assert!(main_index > cp_index + 1);
        let game_args = &args[main_index + 1..];
        assert_eq!(
            game_args[..8],
            [
                "--username",
                "Steve",
                "--uuid",
                "5627dd98e6be3c21b8a8e92344183641",
                "--accessToken",
                "0",
                "--userType",
                "legacy",
            ]
        );
        assert!(game_args.contains(&"--version".to_owned()));
        assert!(game_args.contains(&"1.21.4".to_owned()));
        assert!(game_args.contains(&"--assetsDir".to_owned()));
        assert!(game_args.contains(
            &paths
                .shared_dir()
                .join("assets")
                .to_string_lossy()
                .into_owned()
        ));
        assert!(game_args.contains(&"19".to_owned()));
        assert!(!game_args.contains(&"--demo".to_owned()));
        assert!(!game_args.contains(&"--width".to_owned()));
    }

    #[test]
    fn legacy_minecraft_arguments_are_split_and_substituted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let instance = test_instance(1024, &[]);
        let profile = test_profile(
            None,
            Some("--username ${auth_player_name} --session ${auth_session} --gameDir ${game_directory} --assetsDir ${game_assets} --userProperties ${user_properties}"),
        );
        install_fake_files(&paths, &profile, instance.id);
        let account = LaunchAccount::offline("Steve");

        let prepared = prepare_launch(
            &instance,
            &profile,
            &paths,
            &account,
            Path::new("java"),
            None,
        )
        .expect("prepared");
        let args = &prepared.args;

        // Legacy profiles get the JVM arguments every launcher has to supply.
        let separator = if cfg!(windows) { ";" } else { ":" };
        let expected_classpath = format!(
            "{}{separator}{}",
            paths
                .shared_dir()
                .join("libraries")
                .join("com/example/lib/1.0/lib-1.0.jar")
                .to_string_lossy(),
            paths
                .shared_dir()
                .join("versions/1.21.4/1.21.4.jar")
                .to_string_lossy()
        );
        let expected_natives = paths
            .instances_dir()
            .join(instance.id.to_string())
            .join(".minecraft")
            .join("natives");
        assert_eq!(args[0], "-Xmx1024M");
        assert_eq!(
            args[1],
            format!("-Djava.library.path={}", expected_natives.to_string_lossy())
        );
        assert_eq!(args[2], "-cp");
        assert_eq!(args[3], expected_classpath);

        let main_index =
            arg_index(args, "net.fabricmc.loader.impl.launch.knot.KnotClient").expect("main class");
        assert_eq!(main_index, 4, "legacy JVM arguments precede the main class");
        let game = &args[main_index + 1..];
        assert_eq!(game[0], "--username");
        assert_eq!(game[1], "Steve");
        assert_eq!(game[2], "--session");
        assert_eq!(game[3], "token:0:5627dd98e6be3c21b8a8e92344183641");
        assert_eq!(game[4], "--gameDir");
        assert_eq!(
            game[5],
            paths
                .instances_dir()
                .join(instance.id.to_string())
                .join(".minecraft")
                .to_string_lossy()
        );
        assert_eq!(game[6], "--assetsDir");
        // Not a legacy asset index: the shared assets directory is passed.
        assert_eq!(game[7], paths.shared_dir().join("assets").to_string_lossy());
        assert_eq!(game[8], "--userProperties");
        assert_eq!(game[9], "{}");
    }

    #[test]
    fn forge_style_profiles_use_loader_root_for_library_directory() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let instance = test_instance(6144, &[]);
        let arguments: VersionArguments = serde_json::from_str(
            r#"{
                "game": ["--launchTarget", "forgeclient", "--fml.forgeVersion", "54.1.22"],
                "jvm": [
                    "-DlibraryDirectory=${library_directory}",
                    "-p", "${library_directory}/cpw/mods/bootstraplauncher/2.1.8/bootstraplauncher-2.1.8.jar${classpath_separator}${library_directory}/cpw/mods/securejarhandler/3.0.8/securejarhandler-3.0.8.jar",
                    "--add-modules", "ALL-MODULE-PATH",
                    "-cp", "${classpath}"
                ]
            }"#,
        )
        .expect("valid arguments");
        let mut profile = test_profile(Some(arguments), None);
        profile.loader = LoaderKind::Forge;
        profile.library_roots = vec![
            "libraries".into(),
            "loaders/forge/1.21.4-54.1.22/libraries".into(),
        ];
        profile.classpath = vec![
            "net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-universal.jar".into(),
            "com/example/lib/1.0/lib-1.0.jar".into(),
        ];
        // Forge libraries live only in the loader's own libraries root;
        // vanilla libraries live in the shared root.
        let shared = paths.shared_dir();
        for relative in [
            "loaders/forge/1.21.4-54.1.22/libraries/net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-universal.jar",
            "libraries/com/example/lib/1.0/lib-1.0.jar",
            "versions/1.21.4/1.21.4.jar",
        ] {
            let file = shared.join(relative);
            std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
            std::fs::write(file, b"jar").expect("write");
        }
        let account = LaunchAccount::offline("Steve");

        let prepared = prepare_launch(
            &instance,
            &profile,
            &paths,
            &account,
            Path::new("java"),
            None,
        )
        .expect("prepared");
        let args = &prepared.args;

        let forge_root = paths
            .shared_dir()
            .join("loaders/forge/1.21.4-54.1.22/libraries");
        assert!(args.contains(&format!(
            "-DlibraryDirectory={}",
            forge_root.to_string_lossy()
        )));

        let separator = if cfg!(windows) { ";" } else { ":" };
        let module_path = format!(
            "{root}/cpw/mods/bootstraplauncher/2.1.8/bootstraplauncher-2.1.8.jar{separator}{root}/cpw/mods/securejarhandler/3.0.8/securejarhandler-3.0.8.jar",
            root = forge_root.to_string_lossy()
        );
        let p_index = arg_index(args, "-p").expect("-p present");
        assert_eq!(args[p_index + 1], module_path);

        // Classpath resolves across both roots, loader libraries first.
        let cp_index = arg_index(args, "-cp").expect("-cp present");
        let classpath = &args[cp_index + 1];
        let expected_first = paths
            .shared_dir()
            .join("loaders/forge/1.21.4-54.1.22/libraries")
            .join("net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-universal.jar");
        assert!(
            classpath.starts_with(&expected_first.to_string_lossy().into_owned()),
            "classpath: {classpath}"
        );
        assert!(classpath.contains(
            &paths
                .shared_dir()
                .join("libraries")
                .join("com/example/lib/1.0/lib-1.0.jar")
                .to_string_lossy()
                .into_owned()
        ));

        // Loader arguments are appended after vanilla ones.
        let main_index =
            arg_index(args, "net.fabricmc.loader.impl.launch.knot.KnotClient").expect("main class");
        assert_eq!(args[main_index + 1], "--launchTarget");
        assert_eq!(args[main_index + 2], "forgeclient");
    }

    #[test]
    fn logging_argument_uses_the_installed_config_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let instance = test_instance(2048, &[]);
        let mut profile = test_profile(None, Some("--username ${auth_player_name}"));
        profile.logging = Some(crate::core::launch_profile::LaunchLogging {
            argument: "-Dlog4j.configurationFile=${path}".into(),
            file: "assets/log_configs/client-1.21.2.xml".into(),
        });
        install_fake_files(&paths, &profile, instance.id);
        let log_file = paths
            .shared_dir()
            .join("assets/log_configs/client-1.21.2.xml");
        std::fs::create_dir_all(log_file.parent().expect("parent")).expect("mkdir");
        std::fs::write(&log_file, b"<Configuration/>").expect("write log config");
        let account = LaunchAccount::offline("Steve");

        let prepared = prepare_launch(
            &instance,
            &profile,
            &paths,
            &account,
            Path::new("java"),
            None,
        )
        .expect("prepared");
        assert_eq!(prepared.args[0], "-Xmx2048M");
        assert_eq!(
            prepared.args[1],
            format!("-Dlog4j.configurationFile={}", log_file.to_string_lossy())
        );
        // Legacy fallback JVM arguments follow the logging option.
        assert!(prepared.args[2].starts_with("-Djava.library.path="));
        assert_eq!(prepared.args[3], "-cp");
    }

    #[test]
    fn missing_libraries_are_reported_with_a_helpful_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let instance = test_instance(2048, &[]);
        let profile = test_profile(None, Some("--username ${auth_player_name}"));
        let account = LaunchAccount::offline("Steve");

        let error = prepare_launch(
            &instance,
            &profile,
            &paths,
            &account,
            Path::new("java"),
            None,
        )
        .expect_err("missing files must fail");
        let message = error.to_string();
        assert!(message.contains("incomplete"), "unexpected: {message}");
        assert!(message.contains("2 missing"), "unexpected: {message}");
        assert!(message.contains("lib-1.0.jar"), "unexpected: {message}");
    }

    #[test]
    fn elyby_injector_adds_javaagent_and_prefetched_before_main_class() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        let instance = test_instance(2048, &[]);
        let profile = test_profile(None, Some("--username ${auth_player_name}"));
        install_fake_files(&paths, &profile, instance.id);
        let account = LaunchAccount::offline("Steve");
        let injector = JvmInjector {
            jar: paths
                .shared_dir()
                .join("authlib-injector/authlib-injector.jar"),
            api_root: "ely.by".into(),
            prefetched_metadata_base64: "eyJza2luRG9tYWlucyI6W119".into(),
        };

        let prepared = prepare_launch(
            &instance,
            &profile,
            &paths,
            &account,
            Path::new("java"),
            Some(&injector),
        )
        .expect("prepared");
        let args = &prepared.args;

        let javaagent = args
            .iter()
            .find(|arg| arg.starts_with("-javaagent:"))
            .expect("javaagent present");
        assert_eq!(
            *javaagent,
            format!("-javaagent:{}={}", injector.jar.to_string_lossy(), "ely.by")
        );
        let prefetched = args
            .iter()
            .find(|arg| arg.starts_with("-Dauthlibinjector.yggdrasil.prefetched="))
            .expect("prefetched metadata present");
        assert_eq!(
            prefetched,
            "-Dauthlibinjector.yggdrasil.prefetched=eyJza2luRG9tYWlucyI6W119"
        );

        let agent_index = arg_index(args, javaagent).expect("javaagent index");
        let main_index =
            arg_index(args, "net.fabricmc.loader.impl.launch.knot.KnotClient").expect("main class");
        assert!(
            agent_index < main_index,
            "javaagent must precede the main class"
        );
    }

    #[test]
    fn unknown_placeholders_are_left_intact() {
        let values: HashMap<&'static str, String> =
            [("known", "value".to_owned())].into_iter().collect();
        assert_eq!(
            substitute("--a=${known} --b=${unknown} --c=${known}", &values),
            "--a=value --b=${unknown} --c=value"
        );
        // Values containing "${" are never expanded again.
        let nested: HashMap<&'static str, String> =
            [("a", "${b}".to_owned()), ("b", "boom".to_owned())]
                .into_iter()
                .collect();
        assert_eq!(substitute("${a}", &nested), "${b}");
        assert_eq!(substitute("no placeholders", &values), "no placeholders");
        assert_eq!(substitute("broken ${", &values), "broken ${");
    }
}
