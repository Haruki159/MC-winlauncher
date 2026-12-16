use std::sync::Arc;

use serde::Serialize;
use uuid::Uuid;

use crate::core::events::EventSink;
use crate::core::instances::{CreateInstanceInput, Instance, InstanceManager, UpdateInstanceInput};
use crate::core::paths::AppPaths;
use crate::core::settings::{Settings, SettingsPatch, SettingsStore};
use crate::core::system;
use crate::error::AppResult;

/// Everything the frontend needs to render the launcher in one payload.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSnapshot {
    pub instances: Vec<Instance>,
    pub settings: Settings,
}

/// High-level coordinator for instances and settings. Every mutation is
/// persisted first and then broadcast through the event sink, so all views
/// stay in sync with the on-disk state.
pub struct Workspace {
    instances: InstanceManager,
    settings: SettingsStore,
    events: Arc<dyn EventSink>,
}

impl Workspace {
    /// Builds the workspace from the data directory layout.
    pub fn initialize(paths: &AppPaths, events: Arc<dyn EventSink>) -> AppResult<Self> {
        let instances = InstanceManager::load(paths.instances_dir(), system::total_memory_mb())?;
        let settings = SettingsStore::load(paths.settings_file());
        Self::new(instances, settings, events)
    }

    pub fn new(
        instances: InstanceManager,
        settings: SettingsStore,
        events: Arc<dyn EventSink>,
    ) -> AppResult<Self> {
        let workspace = Self {
            instances,
            settings,
            events,
        };
        workspace.reconcile_active_instance()?;
        Ok(workspace)
    }

    /// Guarantees that `settings.active_instance_id` points to an existing
    /// instance (or falls back to the first one / `None`).
    fn reconcile_active_instance(&self) -> AppResult<()> {
        let current = self.settings.get();
        let resolved = current
            .active_instance_id
            .filter(|id| self.instances.contains(*id))
            .or_else(|| self.instances.list().first().map(|instance| instance.id));

        if resolved != current.active_instance_id {
            self.settings.set_active_instance(resolved)?;
        }
        Ok(())
    }

    pub fn snapshot(&self) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            instances: self.instances.list(),
            settings: self.settings.get(),
        }
    }

    pub fn list_instances(&self) -> Vec<Instance> {
        self.instances.list()
    }

    pub fn get_instance(&self, id: Uuid) -> AppResult<Instance> {
        self.instances.get(id)
    }

    pub fn settings(&self) -> Settings {
        self.settings.get()
    }

    /// Creates an instance and makes it active if none is selected yet.
    pub fn create_instance(&self, input: CreateInstanceInput) -> AppResult<Instance> {
        let default_memory_mb = self.settings.get().default_memory_mb;
        let instance = self.instances.create(input, default_memory_mb)?;
        self.events.instances_changed(&self.instances.list());

        if self.settings.get().active_instance_id.is_none() {
            match self.settings.set_active_instance(Some(instance.id)) {
                Ok(settings) => self.events.settings_changed(&settings),
                // The instance itself exists; failing to auto-select it must not
                // turn a successful creation into an error.
                Err(error) => tracing::warn!(%error, "failed to auto-activate the new instance"),
            }
        }

        Ok(instance)
    }

    pub fn update_instance(&self, id: Uuid, patch: UpdateInstanceInput) -> AppResult<Instance> {
        let updated = self.instances.update(id, patch)?;
        self.events.instances_changed(&self.instances.list());
        Ok(updated)
    }

    /// Deletes an instance. If it was active, the first remaining instance
    /// (alphabetically) becomes active, or `None` when the list is now empty.
    pub fn delete_instance(&self, id: Uuid) -> AppResult<()> {
        self.instances.delete(id)?;
        let remaining = self.instances.list();

        if self.settings.get().active_instance_id == Some(id) {
            let next = remaining.first().map(|instance| instance.id);
            match self.settings.set_active_instance(next) {
                Ok(settings) => self.events.settings_changed(&settings),
                Err(error) => tracing::warn!(%error, "failed to choose a new active instance"),
            }
        }

        self.events.instances_changed(&remaining);
        Ok(())
    }

    /// Switches the active instance. `None` clears the selection.
    pub fn set_active_instance(&self, id: Option<Uuid>) -> AppResult<Settings> {
        if let Some(instance_id) = id {
            // Surfacing NotFound here keeps the stored id valid at all times.
            self.instances.get(instance_id)?;
        }
        let settings = self.settings.set_active_instance(id)?;
        self.events.settings_changed(&settings);
        Ok(settings)
    }

    /// Sets `last_launched_at` after a successful launch start and broadcasts
    /// the refreshed instance list (the Home "Last launched" card reads it).
    pub fn mark_launched(&self, id: Uuid) -> AppResult<Instance> {
        let updated = self.instances.mark_launched(id)?;
        self.events.instances_changed(&self.instances.list());
        Ok(updated)
    }

    pub fn update_settings(&self, patch: SettingsPatch) -> AppResult<Settings> {
        let settings = self.settings.apply_patch(patch)?;
        self.events.settings_changed(&settings);
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::core::accounts::AccountsSnapshot;
    use crate::core::events::{GameLogEvent, GameStatusEvent, ProgressUpdate};
    use crate::core::instances::LoaderKind;
    use crate::error::AppError;

    #[derive(Default)]
    struct RecordingSink {
        instances: Mutex<Vec<Vec<Instance>>>,
        settings: Mutex<Vec<Settings>>,
        progress: Mutex<Vec<ProgressUpdate>>,
    }

    impl RecordingSink {
        fn instances_events(&self) -> Vec<Vec<Instance>> {
            self.instances.lock().expect("lock").clone()
        }

        fn settings_events(&self) -> Vec<Settings> {
            self.settings.lock().expect("lock").clone()
        }
    }

    impl EventSink for RecordingSink {
        fn instances_changed(&self, instances: &[Instance]) {
            self.instances
                .lock()
                .expect("lock")
                .push(instances.to_vec());
        }

        fn settings_changed(&self, settings: &Settings) {
            self.settings.lock().expect("lock").push(settings.clone());
        }

        fn progress(&self, update: &ProgressUpdate) {
            self.progress.lock().expect("lock").push(update.clone());
        }

        fn game_status(&self, _status: &GameStatusEvent) {}

        fn game_log(&self, _log: &GameLogEvent) {}

        fn accounts_changed(&self, _snapshot: &AccountsSnapshot) {}
    }

    fn setup() -> (tempfile::TempDir, Arc<RecordingSink>, Workspace) {
        let dir = tempfile::tempdir().expect("temp dir");
        let sink = Arc::new(RecordingSink::default());
        let instances =
            InstanceManager::load(dir.path().join("instances"), 16 * 1024).expect("manager");
        let settings = SettingsStore::load(dir.path().join("settings.json"));
        let workspace = Workspace::new(instances, settings, sink.clone()).expect("workspace");
        (dir, sink, workspace)
    }

    fn input(name: &str) -> CreateInstanceInput {
        CreateInstanceInput {
            name: name.to_owned(),
            mc_version: "1.21.4".to_owned(),
            loader: LoaderKind::Vanilla,
            loader_version: String::new(),
            memory_mb: None,
            jvm_args: Vec::new(),
        }
    }

    #[test]
    fn first_instance_becomes_active_and_events_are_emitted() {
        let (_dir, sink, workspace) = setup();

        let instance = workspace.create_instance(input("First")).expect("created");

        assert_eq!(workspace.settings().active_instance_id, Some(instance.id));
        assert_eq!(sink.instances_events(), vec![vec![instance.clone()]]);
        let settings_events = sink.settings_events();
        assert_eq!(settings_events.len(), 1);
        assert_eq!(settings_events[0].active_instance_id, Some(instance.id));
    }

    #[test]
    fn second_instance_keeps_the_current_active_one() {
        let (_dir, sink, workspace) = setup();

        let first = workspace.create_instance(input("First")).expect("first");
        let second = workspace.create_instance(input("Second")).expect("second");

        assert_ne!(first.id, second.id);
        assert_eq!(workspace.settings().active_instance_id, Some(first.id));
        // Only the first creation changed the settings.
        assert_eq!(sink.settings_events().len(), 1);
        assert_eq!(sink.instances_events().len(), 2);
    }

    #[test]
    fn update_instance_persists_and_emits() {
        let (_dir, sink, workspace) = setup();
        let instance = workspace.create_instance(input("Player")).expect("created");

        let updated = workspace
            .update_instance(
                instance.id,
                UpdateInstanceInput {
                    name: Some("Renamed".into()),
                    memory_mb: Some(3072),
                    jvm_args: None,
                },
            )
            .expect("updated");

        assert_eq!(updated.name, "Renamed");
        assert_eq!(updated.memory_mb, 3072);

        let events = sink.instances_events();
        assert_eq!(events.len(), 2);
        assert_eq!(events.last().expect("event")[0].name, "Renamed");
    }

    #[test]
    fn set_active_validates_and_persists() {
        let (_dir, sink, workspace) = setup();
        let _first = workspace.create_instance(input("First")).expect("first");
        let second = workspace.create_instance(input("Second")).expect("second");

        let settings = workspace
            .set_active_instance(Some(second.id))
            .expect("activated");
        assert_eq!(settings.active_instance_id, Some(second.id));
        assert_eq!(
            sink.settings_events()
                .last()
                .expect("event")
                .active_instance_id,
            Some(second.id)
        );

        let missing = workspace.set_active_instance(Some(Uuid::new_v4()));
        assert!(matches!(missing, Err(AppError::NotFound(_))));
        assert_eq!(workspace.settings().active_instance_id, Some(second.id));

        let cleared = workspace.set_active_instance(None).expect("cleared");
        assert_eq!(cleared.active_instance_id, None);
    }

    #[test]
    fn deleting_active_instance_selects_the_next_one() {
        let (_dir, sink, workspace) = setup();
        let first = workspace.create_instance(input("Alpha")).expect("alpha");
        let second = workspace.create_instance(input("Beta")).expect("beta");
        assert_eq!(workspace.settings().active_instance_id, Some(first.id));

        workspace.delete_instance(first.id).expect("deleted first");
        assert_eq!(workspace.settings().active_instance_id, Some(second.id));
        assert_eq!(
            sink.settings_events()
                .last()
                .expect("event")
                .active_instance_id,
            Some(second.id)
        );
        assert_eq!(
            sink.instances_events().last().expect("event").len(),
            1,
            "remaining list is broadcast"
        );

        workspace
            .delete_instance(second.id)
            .expect("deleted second");
        assert_eq!(workspace.settings().active_instance_id, None);
        assert!(workspace.list_instances().is_empty());
    }

    #[test]
    fn deleting_an_inactive_instance_keeps_the_active_one() {
        let (_dir, sink, workspace) = setup();
        let first = workspace.create_instance(input("Alpha")).expect("alpha");
        let second = workspace.create_instance(input("Beta")).expect("beta");
        let settings_events_before = sink.settings_events().len();

        workspace
            .delete_instance(second.id)
            .expect("deleted second");

        assert_eq!(workspace.settings().active_instance_id, Some(first.id));
        assert_eq!(sink.settings_events().len(), settings_events_before);
    }

    #[test]
    fn mark_launched_updates_instance_and_emits() {
        let (_dir, sink, workspace) = setup();
        let instance = workspace.create_instance(input("Player")).expect("created");
        assert_eq!(instance.last_launched_at, None);
        let events_before = sink.instances_events().len();

        let marked = workspace.mark_launched(instance.id).expect("marked");
        let timestamp = marked.last_launched_at.expect("timestamp set");

        let events = sink.instances_events();
        assert_eq!(events.len(), events_before + 1);
        assert_eq!(
            events.last().expect("event")[0].last_launched_at,
            Some(timestamp)
        );
        assert_eq!(
            workspace
                .get_instance(instance.id)
                .expect("get")
                .last_launched_at,
            Some(timestamp)
        );
        assert!(matches!(
            workspace.mark_launched(Uuid::new_v4()),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn settings_update_clamps_memory_and_new_instances_use_it() {
        let (_dir, sink, workspace) = setup();

        let settings = workspace
            .update_settings(SettingsPatch {
                default_memory_mb: Some(10),
            })
            .expect("updated");
        assert_eq!(settings.default_memory_mb, 512);
        assert_eq!(sink.settings_events().len(), 1);

        let instance = workspace
            .create_instance(input("Default memory"))
            .expect("created");
        assert_eq!(instance.memory_mb, 512);
    }

    #[test]
    fn startup_repairs_dangling_or_missing_active_instance() {
        let dir = tempfile::tempdir().expect("temp dir");
        let sink = Arc::new(RecordingSink::default());
        let instances_dir = dir.path().join("instances");
        let settings_path = dir.path().join("settings.json");

        let existing = {
            let manager = InstanceManager::load(&instances_dir, 16 * 1024).expect("manager");
            manager.create(input("Existing"), 4096).expect("created")
        };

        // Active id points to a deleted instance -> first existing one is chosen.
        let store = SettingsStore::load(&settings_path);
        store
            .set_active_instance(Some(Uuid::new_v4()))
            .expect("dangling active id");
        let workspace = Workspace::new(
            InstanceManager::load(&instances_dir, 16 * 1024).expect("manager"),
            store,
            sink.clone(),
        )
        .expect("workspace");
        assert_eq!(workspace.settings().active_instance_id, Some(existing.id));
        assert_eq!(
            SettingsStore::load(&settings_path).get().active_instance_id,
            Some(existing.id),
            "repair is persisted"
        );

        // No instances at all -> active is cleared.
        let empty_dir = tempfile::tempdir().expect("temp dir");
        let empty_settings_path = empty_dir.path().join("settings.json");
        let empty_store = SettingsStore::load(&empty_settings_path);
        empty_store
            .set_active_instance(Some(Uuid::new_v4()))
            .expect("dangling active id");
        let empty_workspace = Workspace::new(
            InstanceManager::load(empty_dir.path().join("instances"), 16 * 1024).expect("manager"),
            empty_store,
            sink,
        )
        .expect("workspace");
        assert_eq!(empty_workspace.settings().active_instance_id, None);
    }

    #[test]
    fn snapshot_contains_sorted_instances_and_settings() {
        let (_dir, _sink, workspace) = setup();
        workspace.create_instance(input("Beta")).expect("beta");
        workspace.create_instance(input("Alpha")).expect("alpha");

        let snapshot = workspace.snapshot();
        let names: Vec<String> = snapshot.instances.into_iter().map(|i| i.name).collect();
        assert_eq!(names, vec!["Alpha", "Beta"]);
        assert_eq!(snapshot.settings, workspace.settings());
    }
}
