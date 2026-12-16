mod args;

pub use args::{
    join_relative, offline_uuid, prepare_launch, JvmInjector, LaunchAccount, PreparedLaunch,
    DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, LAUNCHER_NAME,
};

use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use uuid::Uuid;

use crate::core::events::{
    EventSink, GameLogEvent, GameState, GameStatusEvent, LogStream, ProgressStage,
};
use crate::core::instances::Instance;
use crate::core::java::JavaManager;
use crate::core::launch_profile::{LaunchProfile, LAUNCH_PROFILE_SCHEMA};
use crate::core::paths::AppPaths;
use crate::core::progress::ProgressReporter;
use crate::core::util::now_ms;
use crate::error::{AppError, AppResult};

/// Windows process creation flag: no console window for `java.exe`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Environment variables that inject extra JVM options; stripped so the
/// launcher's own command line is what actually runs.
const STRIPPED_JAVA_ENV: [&str; 3] = ["_JAVA_OPTIONS", "JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS"];

/// Returned by `launch_instance` once the process has been spawned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchStarted {
    pub instance_id: Uuid,
    pub pid: u32,
}

struct RunningGame {
    pid: u32,
}

#[derive(Default)]
struct LauncherState {
    /// Instances whose launch is being prepared (profile validation, Java, spawn).
    launching: HashSet<Uuid>,
    /// Instances with a live game process.
    running: HashMap<Uuid, RunningGame>,
}

/// Spawns game processes, streams their output and broadcasts lifecycle events.
pub struct Launcher {
    paths: AppPaths,
    java: Arc<JavaManager>,
    events: Arc<dyn EventSink>,
    state: Arc<Mutex<LauncherState>>,
}

/// Removes the instance from `launching` when the launch attempt finishes
/// (successfully or not).
struct LaunchGuard<'a> {
    state: &'a Mutex<LauncherState>,
    id: Uuid,
}

impl Drop for LaunchGuard<'_> {
    fn drop(&mut self) {
        lock_state(self.state).launching.remove(&self.id);
    }
}

fn lock_state(state: &Mutex<LauncherState>) -> MutexGuard<'_, LauncherState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Launcher {
    pub fn new(paths: AppPaths, java: Arc<JavaManager>, events: Arc<dyn EventSink>) -> Self {
        Self {
            paths,
            java,
            events,
            state: Arc::new(Mutex::new(LauncherState::default())),
        }
    }

    fn claim(&self, id: Uuid) -> AppResult<LaunchGuard<'_>> {
        let mut state = lock_state(&self.state);
        if state.launching.contains(&id) || state.running.contains_key(&id) {
            return Err(AppError::invalid_input("this instance is already running"));
        }
        state.launching.insert(id);
        Ok(LaunchGuard {
            state: &self.state,
            id,
        })
    }

    /// Launches an installed instance. Returns as soon as the process has been
    /// spawned; output streaming and exit reporting continue in the background
    /// through `launcher://game-log` and `launcher://game-status` events.
    ///
    /// `injector` adds an authlib-injector JVM agent (Ely.by accounts).
    pub async fn launch(
        &self,
        instance: &Instance,
        account: &LaunchAccount,
        injector: Option<&JvmInjector>,
    ) -> AppResult<LaunchStarted> {
        let _guard = self.claim(instance.id)?;
        let reporter = ProgressReporter::new(
            self.events.clone(),
            format!("launch-{}", instance.id),
            Some(instance.id),
        );

        match self
            .launch_inner(instance, account, injector, &reporter)
            .await
        {
            Ok(started) => Ok(started),
            Err(error) => {
                tracing::warn!(instance = %instance.id, %error, "failed to launch the game");
                reporter.fail(ProgressStage::Error, &error.to_string());
                Err(error)
            }
        }
    }

    async fn launch_inner(
        &self,
        instance: &Instance,
        account: &LaunchAccount,
        injector: Option<&JvmInjector>,
        reporter: &ProgressReporter,
    ) -> AppResult<LaunchStarted> {
        let instance_dir = self.paths.instances_dir().join(instance.id.to_string());

        // 1. The launch profile must exist and be readable.
        let profile = match LaunchProfile::read(&instance_dir) {
            Ok(profile) => profile,
            Err(AppError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(AppError::Other(format!(
                    "Instance \"{}\" is not installed yet. Create and install it from the Versions tab first.",
                    instance.name
                )));
            }
            Err(AppError::Io(error)) => {
                return Err(AppError::Other(format!(
                    "Cannot read the launch profile of \"{}\": {error}",
                    instance.name
                )));
            }
            Err(error) => return Err(error),
        };
        if profile.schema_version != LAUNCH_PROFILE_SCHEMA {
            return Err(AppError::Other(format!(
                "Instance \"{}\" uses an unsupported launch profile (schema {}). Delete and recreate it from the Versions tab.",
                instance.name, profile.schema_version
            )));
        }

        // No custom message: the frontend localizes the stage label itself.
        reporter.start(ProgressStage::Launching, None);
        self.events
            .game_status(&GameStatusEvent::new(instance.id, GameState::Launching));

        // 2. Java runtime of the required major version (downloaded if missing).
        let java = self.java.ensure(profile.java_major, reporter).await?;

        // 3. Validate files and build the command line.
        let prepared = prepare_launch(
            instance,
            &profile,
            &self.paths,
            account,
            &java.path,
            injector,
        )?;

        // Natives directory must exist for `-Djava.library.path` even when a
        // version ships no native archives.
        let natives_dir = join_relative(&instance_dir, &profile.natives_dir);
        std::fs::create_dir_all(&natives_dir)?;

        // 4. Spawn `java.exe` without a console window on Windows.
        let mut std_command = std::process::Command::new(&prepared.program);
        std_command
            .args(&prepared.args)
            .current_dir(&prepared.working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for variable in STRIPPED_JAVA_ENV {
            std_command.env_remove(variable);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            std_command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = Command::from(std_command).spawn().map_err(|error| {
            AppError::Other(format!(
                "Failed to start Java ({}): {error}",
                prepared.program.display()
            ))
        })?;
        let pid = child.id().ok_or_else(|| {
            AppError::Other("The game process exited immediately after it was started".to_owned())
        })?;

        // 5. Register the running process and announce that it is up.
        let started_at_ms = now_ms();
        {
            let mut state = lock_state(&self.state);
            state.running.insert(instance.id, RunningGame { pid });
        }
        reporter.finish(ProgressStage::Running, Some("Game is running"));
        self.events
            .game_status(&GameStatusEvent::new(instance.id, GameState::Running).with_pid(pid));
        tracing::info!(
            instance = %instance.id,
            pid,
            "game process started"
        );

        // 6. Stream output and exit status in the background.
        let events = self.events.clone();
        let reporter = reporter.clone();
        let state = self.state.clone();
        let instance_id = instance.id;
        tokio::spawn(async move {
            let outcome = supervise(&mut child, instance_id, &events).await;
            let duration_ms = now_ms().saturating_sub(started_at_ms);
            let finished = lock_state(&state).running.remove(&instance_id);
            let pid = finished.map(|game| game.pid);

            match outcome {
                Ok(exit_code) => {
                    let success = exit_code == Some(0);
                    let mut status = GameStatusEvent::new(
                        instance_id,
                        if success {
                            GameState::Exited
                        } else {
                            GameState::Crashed
                        },
                    )
                    .with_duration(duration_ms);
                    if let Some(code) = exit_code {
                        status = status.with_exit_code(code);
                    }

                    if success {
                        reporter.finish(ProgressStage::Exited, Some("Game exited"));
                    } else {
                        reporter.fail(
                            ProgressStage::Error,
                            "The game process exited with an error",
                        );
                    }
                    events.game_status(&status);
                    tracing::info!(
                        instance = %instance_id,
                        pid = ?pid,
                        exit_code = ?exit_code,
                        duration_ms,
                        "game process exited"
                    );
                }
                Err(error) => {
                    reporter.fail(ProgressStage::Error, &error.to_string());
                    events.game_status(
                        &GameStatusEvent::new(instance_id, GameState::Crashed)
                            .with_duration(duration_ms)
                            .with_message(error.to_string()),
                    );
                    tracing::warn!(instance = %instance_id, pid = ?pid, %error, "failed to supervise the game process");
                }
            }
        });

        Ok(LaunchStarted {
            instance_id: instance.id,
            pid,
        })
    }
}

/// Forwards every stdout/stderr line as a `GameLogEvent`, then waits for the
/// process and returns its exit code.
async fn supervise(
    child: &mut Child,
    instance_id: Uuid,
    events: &Arc<dyn EventSink>,
) -> AppResult<Option<i32>> {
    let stdout_task = child.stdout.take().map(|stream| {
        tokio::spawn(stream_lines(
            stream,
            LogStream::Stdout,
            instance_id,
            events.clone(),
        ))
    });
    let stderr_task = child.stderr.take().map(|stream| {
        tokio::spawn(stream_lines(
            stream,
            LogStream::Stderr,
            instance_id,
            events.clone(),
        ))
    });

    let status = child.wait().await.map_err(|error| {
        AppError::Other(format!("Failed to wait for the game process: {error}"))
    })?;

    // Drain remaining buffered output before the exit event is reported.
    if let Some(task) = stdout_task {
        let _ = task.await;
    }
    if let Some(task) = stderr_task {
        let _ = task.await;
    }

    Ok(status.code())
}

async fn stream_lines<R: AsyncRead + Unpin>(
    reader: R,
    stream: LogStream,
    instance_id: Uuid,
    events: Arc<dyn EventSink>,
) {
    let mut reader = BufReader::new(reader);
    let mut buffer: Vec<u8> = Vec::with_capacity(512);

    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer).await {
            Ok(0) => break,
            Ok(_) => {
                while matches!(buffer.last(), Some(b'\n' | b'\r')) {
                    buffer.pop();
                }
                let line = String::from_utf8_lossy(&buffer).into_owned();
                events.game_log(&GameLogEvent {
                    instance_id,
                    stream,
                    line,
                    timestamp: now_ms(),
                });
            }
            Err(error) => {
                tracing::debug!(%error, "failed to read game output stream");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::accounts::AccountsSnapshot;
    use crate::core::instances::{Instance, LoaderKind};
    use crate::core::settings::Settings;

    #[derive(Default)]
    struct RecordingSink {
        statuses: Mutex<Vec<GameStatusEvent>>,
        logs: Mutex<Vec<GameLogEvent>>,
        progress: Mutex<Vec<crate::core::events::ProgressUpdate>>,
    }

    impl EventSink for RecordingSink {
        fn instances_changed(&self, _instances: &[Instance]) {}
        fn settings_changed(&self, _settings: &Settings) {}
        fn progress(&self, update: &crate::core::events::ProgressUpdate) {
            self.progress.lock().expect("lock").push(update.clone());
        }
        fn game_status(&self, status: &GameStatusEvent) {
            self.statuses.lock().expect("lock").push(status.clone());
        }
        fn game_log(&self, log: &GameLogEvent) {
            self.logs.lock().expect("lock").push(log.clone());
        }
        fn accounts_changed(&self, _snapshot: &AccountsSnapshot) {}
    }

    fn shell_command(script_windows: &str, script_unix: &str) -> Command {
        if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", script_windows]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", script_unix]);
            command
        }
    }

    async fn run_supervised(windows: &str, unix: &str) -> (Arc<RecordingSink>, Option<i32>, Uuid) {
        let sink = Arc::new(RecordingSink::default());
        let events: Arc<dyn EventSink> = sink.clone();
        let instance_id = Uuid::new_v4();
        let mut command = shell_command(windows, unix);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("spawn test process");
        let exit_code = supervise(&mut child, instance_id, &events)
            .await
            .expect("supervision succeeds");
        (sink, exit_code, instance_id)
    }

    #[tokio::test]
    async fn supervise_streams_both_outputs_and_returns_the_exit_code() {
        let (sink, exit_code, instance_id) = run_supervised(
            "echo hello-out&echo hello-err>&2&exit /b 3",
            "echo hello-out; echo hello-err >&2; exit 3",
        )
        .await;

        assert_eq!(exit_code, Some(3));

        let logs = sink.logs.lock().expect("lock");
        assert!(
            logs.iter()
                .any(|log| log.stream == LogStream::Stdout && log.line == "hello-out"),
            "stdout line missing: {logs:?}"
        );
        assert!(
            logs.iter()
                .any(|log| log.stream == LogStream::Stderr && log.line == "hello-err"),
            "stderr line missing: {logs:?}"
        );
        assert!(logs
            .iter()
            .all(|log| log.instance_id == instance_id && log.timestamp > 0));
    }

    #[tokio::test]
    async fn supervise_returns_zero_for_a_successful_process() {
        let (sink, exit_code, _) = run_supervised("exit /b 0", "exit 0").await;
        assert_eq!(exit_code, Some(0));
        assert!(sink.logs.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn launching_an_uninstalled_instance_fails_with_a_clear_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::new(dir.path());
        paths.ensure_base_dirs().expect("base dirs");
        let sink = Arc::new(RecordingSink::default());
        let launcher = Launcher::new(
            paths.clone(),
            Arc::new(JavaManager::new(paths.runtimes_dir())),
            sink.clone(),
        );
        let instance = Instance {
            id: Uuid::new_v4(),
            name: "Not installed".into(),
            mc_version: "1.21.4".into(),
            loader: LoaderKind::Vanilla,
            loader_version: String::new(),
            memory_mb: 4096,
            jvm_args: Vec::new(),
            mods_count: 0,
            installed: false,
            created_at: 1,
            last_launched_at: None,
        };

        let error = launcher
            .launch(&instance, &LaunchAccount::offline("Steve"), None)
            .await
            .expect_err("uninstalled instance must not launch");
        assert!(
            error.to_string().contains("not installed yet"),
            "unexpected: {error}"
        );

        // No lifecycle events for an instance that failed before spawning.
        assert!(sink.statuses.lock().expect("lock").is_empty());
        assert!(sink.logs.lock().expect("lock").is_empty());

        // The failed attempt must not keep the instance claimed.
        assert!(lock_state(&launcher.state).launching.is_empty());
        assert!(lock_state(&launcher.state).running.is_empty());
    }
}
