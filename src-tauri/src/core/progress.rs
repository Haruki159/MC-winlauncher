use std::sync::Arc;

use uuid::Uuid;

use crate::core::events::{EventSink, ProgressStage, ProgressUpdate};

/// Emits `launcher://progress` updates for one long-running task (install,
/// verification, launch). Every method is cheap and synchronous; the event
/// sink forwards the update to all webviews.
#[derive(Clone)]
pub struct ProgressReporter {
    events: Arc<dyn EventSink>,
    task_id: String,
    instance_id: Option<Uuid>,
}

impl ProgressReporter {
    pub fn new(
        events: Arc<dyn EventSink>,
        task_id: impl Into<String>,
        instance_id: Option<Uuid>,
    ) -> Self {
        Self {
            events,
            task_id: task_id.into(),
            instance_id,
        }
    }

    fn build(&self, stage: ProgressStage) -> ProgressUpdate {
        let mut update = ProgressUpdate::new(self.task_id.clone(), stage);
        if let Some(instance_id) = self.instance_id {
            update = update.for_instance(instance_id);
        }
        update
    }

    /// Reports a determinate (`current` / `total`) or indeterminate (`None`) update.
    pub fn update(
        &self,
        stage: ProgressStage,
        current: u64,
        total: Option<u64>,
        message: Option<&str>,
    ) {
        let mut update = self.build(stage).with_current(current);
        if let Some(total) = total {
            update = update.with_total(total);
        }
        if let Some(message) = message {
            update = update.with_message(message);
        }
        self.events.progress(&update);
    }

    /// Starts a new stage with indeterminate progress and a status message.
    pub fn start(&self, stage: ProgressStage, message: Option<&str>) {
        self.update(stage, 0, None, message);
    }

    /// Marks the whole task as finished; the frontend hides the progress strip.
    pub fn finish(&self, stage: ProgressStage, message: Option<&str>) {
        let mut update = self.build(stage).with_current(1).with_total(1).complete();
        if let Some(message) = message {
            update = update.with_message(message);
        }
        self.events.progress(&update);
    }

    /// Marks the task as failed. The command itself also returns the error.
    pub fn fail(&self, stage: ProgressStage, message: &str) {
        let update = self.build(stage).with_message(message).complete();
        self.events.progress(&update);
    }
}
