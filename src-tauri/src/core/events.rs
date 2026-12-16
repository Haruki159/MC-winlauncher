use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use super::accounts::AccountsSnapshot;
use super::instances::Instance;
use super::settings::Settings;

pub const EVENT_INSTANCES_CHANGED: &str = "launcher://instances-changed";
pub const EVENT_SETTINGS_CHANGED: &str = "launcher://settings-changed";
pub const EVENT_PROGRESS: &str = "launcher://progress";
pub const EVENT_GAME_STATUS: &str = "launcher://game-status";
pub const EVENT_GAME_LOG: &str = "launcher://game-log";
pub const EVENT_ACCOUNTS_CHANGED: &str = "launcher://accounts-changed";

/// Progress stages emitted while preparing and running the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProgressStage {
    CheckingFiles,
    DownloadingVersion,
    DownloadingLibraries,
    DownloadingAssets,
    DownloadingLoader,
    DownloadingJava,
    Launching,
    Running,
    Exited,
    Error,
}

/// A single progress tick for a background task (install, verify, launch).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressUpdate {
    pub task_id: String,
    pub stage: ProgressStage,
    #[serde(default)]
    pub instance_id: Option<Uuid>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub current: u64,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub finished: bool,
}

impl ProgressUpdate {
    pub fn new(task_id: impl Into<String>, stage: ProgressStage) -> Self {
        Self {
            task_id: task_id.into(),
            stage,
            instance_id: None,
            message: None,
            current: 0,
            total: None,
            finished: false,
        }
    }

    pub fn for_instance(mut self, instance_id: Uuid) -> Self {
        self.instance_id = Some(instance_id);
        self
    }

    pub fn with_total(mut self, total: u64) -> Self {
        self.total = Some(total);
        self
    }

    pub fn with_current(mut self, current: u64) -> Self {
        self.current = current;
        self
    }

    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Marks the task as finished; the frontend hides the progress bar.
    pub fn complete(mut self) -> Self {
        self.finished = true;
        self
    }

    /// Completion ratio in `0.0..=1.0` when a total is known.
    pub fn fraction(&self) -> Option<f32> {
        self.total
            .filter(|total| *total > 0)
            .map(|total| (self.current as f32 / total as f32).clamp(0.0, 1.0))
    }
}

/// Lifecycle of a launched game process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameState {
    /// Preparing files, Java and arguments; the process is not started yet.
    Launching,
    /// The process is running (has a PID).
    Running,
    /// The process exited with code 0.
    Exited,
    /// The process exited with a non-zero code or could not be supervised.
    Crashed,
}

/// Broadcast on `launcher://game-status` when a game process changes state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStatusEvent {
    pub instance_id: Uuid,
    pub state: GameState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl GameStatusEvent {
    pub fn new(instance_id: Uuid, state: GameState) -> Self {
        Self {
            instance_id,
            state,
            pid: None,
            exit_code: None,
            duration_ms: None,
            message: None,
        }
    }

    pub fn with_pid(mut self, pid: u32) -> Self {
        self.pid = Some(pid);
        self
    }

    pub fn with_exit_code(mut self, exit_code: i32) -> Self {
        self.exit_code = Some(exit_code);
        self
    }

    pub fn with_duration(mut self, duration_ms: u64) -> Self {
        self.duration_ms = Some(duration_ms);
        self
    }

    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }
}

/// Which output stream a game log line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogStream {
    Stdout,
    Stderr,
}

/// Broadcast on `launcher://game-log` for every line the game prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameLogEvent {
    pub instance_id: Uuid,
    pub stream: LogStream,
    pub line: String,
    /// Epoch milliseconds when the line was read.
    pub timestamp: u64,
}

/// Destination for launcher events. Core logic talks to this trait, which
/// keeps the workspace testable without a running Tauri application.
pub trait EventSink: Send + Sync {
    fn instances_changed(&self, instances: &[Instance]);
    fn settings_changed(&self, settings: &Settings);
    fn progress(&self, update: &ProgressUpdate);
    fn game_status(&self, status: &GameStatusEvent);
    fn game_log(&self, log: &GameLogEvent);
    fn accounts_changed(&self, snapshot: &AccountsSnapshot);
}

/// Emits events to every webview through Tauri's event system.
pub struct TauriEvents {
    app: AppHandle,
}

impl TauriEvents {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }

    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) {
        if let Err(error) = self.app.emit(event, payload) {
            tracing::warn!(%error, event, "failed to emit launcher event");
        }
    }
}

impl EventSink for TauriEvents {
    fn instances_changed(&self, instances: &[Instance]) {
        self.emit(EVENT_INSTANCES_CHANGED, instances);
    }

    fn settings_changed(&self, settings: &Settings) {
        self.emit(EVENT_SETTINGS_CHANGED, settings);
    }

    fn progress(&self, update: &ProgressUpdate) {
        self.emit(EVENT_PROGRESS, update);
    }

    fn game_status(&self, status: &GameStatusEvent) {
        self.emit(EVENT_GAME_STATUS, status);
    }

    fn game_log(&self, log: &GameLogEvent) {
        self.emit(EVENT_GAME_LOG, log);
    }

    fn accounts_changed(&self, snapshot: &AccountsSnapshot) {
        self.emit(EVENT_ACCOUNTS_CHANGED, snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_update_serializes_in_camel_case() {
        let instance_id = Uuid::new_v4();
        let update = ProgressUpdate::new("install-1", ProgressStage::DownloadingAssets)
            .for_instance(instance_id)
            .with_total(200)
            .with_current(50)
            .with_message("libraries");

        let value = serde_json::to_value(&update).expect("serializes");

        assert_eq!(value["taskId"], "install-1");
        assert_eq!(value["stage"], "downloadingAssets");
        assert_eq!(value["instanceId"], instance_id.to_string());
        assert_eq!(value["current"], 50);
        assert_eq!(value["total"], 200);
        assert_eq!(value["message"], "libraries");
        assert_eq!(value["finished"], false);
        assert_eq!(update.fraction(), Some(0.25));
    }

    #[test]
    fn progress_update_roundtrips_through_json() {
        let update = ProgressUpdate::new("launch-1", ProgressStage::Running)
            .with_current(3)
            .with_total(3)
            .complete();

        let json = serde_json::to_string(&update).expect("serializes");
        let restored: ProgressUpdate = serde_json::from_str(&json).expect("deserializes");

        assert_eq!(restored, update);
        assert!(restored.finished);
        assert_eq!(restored.fraction(), Some(1.0));
    }

    #[test]
    fn progress_stage_uses_camel_case_names() {
        let value = serde_json::to_value(ProgressStage::CheckingFiles).expect("serializes");
        assert_eq!(value, "checkingFiles");
        let value = serde_json::to_value(ProgressStage::DownloadingLoader).expect("serializes");
        assert_eq!(value, "downloadingLoader");
    }

    #[test]
    fn fraction_is_none_without_a_positive_total() {
        assert_eq!(
            ProgressUpdate::new("x", ProgressStage::CheckingFiles).fraction(),
            None
        );
        assert_eq!(
            ProgressUpdate::new("x", ProgressStage::CheckingFiles)
                .with_total(0)
                .with_current(5)
                .fraction(),
            None
        );
    }

    #[test]
    fn game_status_event_serializes_in_camel_case() {
        let instance_id = Uuid::new_v4();
        let status = GameStatusEvent::new(instance_id, GameState::Crashed)
            .with_pid(1234)
            .with_exit_code(-1)
            .with_duration(2500)
            .with_message("boom");

        let value = serde_json::to_value(&status).expect("serializes");
        assert_eq!(value["instanceId"], instance_id.to_string());
        assert_eq!(value["state"], "crashed");
        assert_eq!(value["pid"], 1234);
        assert_eq!(value["exitCode"], -1);
        assert_eq!(value["durationMs"], 2500);
        assert_eq!(value["message"], "boom");

        let restored: GameStatusEvent = serde_json::from_value(value).expect("roundtrip");
        assert_eq!(restored, status);

        // Optional fields are omitted when unset.
        let minimal = serde_json::to_value(GameStatusEvent::new(instance_id, GameState::Running))
            .expect("serializes");
        assert_eq!(minimal["state"], "running");
        assert!(minimal.get("pid").is_none());
        assert!(minimal.get("exitCode").is_none());
    }

    #[test]
    fn game_log_event_roundtrips() {
        let log = GameLogEvent {
            instance_id: Uuid::new_v4(),
            stream: LogStream::Stderr,
            line: "[Render thread/WARN]: something".into(),
            timestamp: 42,
        };
        let value = serde_json::to_value(&log).expect("serializes");
        assert_eq!(value["stream"], "stderr");
        assert_eq!(value["line"], "[Render thread/WARN]: something");
        assert_eq!(value["timestamp"], 42);
        let restored: GameLogEvent = serde_json::from_value(value).expect("roundtrip");
        assert_eq!(restored, log);
    }
}
