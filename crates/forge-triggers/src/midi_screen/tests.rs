use super::Capture;
use super::mapping_store::{MIDI_KNOWN_DEVICES, load_mappings, save_mapping};
use super::selection::{follow_device, resolve_selection, visible_mappings};
use crate::midi_mapping_modal::MappingDraft;
use forge_types::{
    Action, ExecutionMode, PermissionRung, PlatformScope, QueueId, RecoverMutex, TriggerConfig,
    TriggerInstance, Variant,
};
use forge_ui_base::{ListStep, NavigableList};
use std::sync::Mutex;

use async_trait::async_trait;
use forge_storage::{ActionTelemetry, StorageError};
use time::OffsetDateTime;

use super::*;
use forge_midi::vocabulary::event_kinds::{CONTROL_CHANGE, NOTE_ON};
use rstest::rstest;

#[derive(Default)]
struct TriggerStore {
    instances: Vec<TriggerInstance>,
    links: Vec<(ActionId, TriggerInstanceId, i64)>,
    unlinks: usize,
    fail_save: bool,
}

#[derive(Default)]
struct FakeTriggerRepo {
    state: Mutex<TriggerStore>,
}

impl FakeTriggerRepo {
    fn seed(&self, instance: TriggerInstance) {
        self.lock().instances.push(instance);
    }

    fn seed_link(&self, action_id: ActionId, instance_id: TriggerInstanceId, position: i64) {
        self.lock().links.push((action_id, instance_id, position));
    }

    fn failing_save() -> Self {
        let repo = Self::default();
        repo.lock().fail_save = true;
        repo
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TriggerStore> {
        self.state.lock_recover()
    }

    fn instances(&self) -> Vec<TriggerInstance> {
        self.lock().instances.clone()
    }

    fn links(&self) -> Vec<(ActionId, TriggerInstanceId, i64)> {
        self.lock().links.clone()
    }

    fn unlinks(&self) -> usize {
        self.lock().unlinks
    }
}

#[async_trait]
impl TriggerInstanceRepo for FakeTriggerRepo {
    async fn list_all(&self) -> Result<Vec<TriggerInstance>, StorageError> {
        Ok(self.instances())
    }

    async fn list_user_defined(&self) -> Result<Vec<TriggerInstance>, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn list_for_action(
        &self,
        action_id: ActionId,
    ) -> Result<Vec<TriggerInstance>, StorageError> {
        let store = self.lock();
        Ok(store
            .links
            .iter()
            .filter(|(action, _, _)| *action == action_id)
            .filter_map(|(_, instance_id, _)| {
                store
                    .instances
                    .iter()
                    .find(|i| i.id == *instance_id)
                    .cloned()
            })
            .collect())
    }

    async fn actions_using(
        &self,
        instance_id: TriggerInstanceId,
    ) -> Result<Vec<ActionId>, StorageError> {
        Ok(self
            .lock()
            .links
            .iter()
            .filter(|(_, linked, _)| *linked == instance_id)
            .map(|(action, _, _)| *action)
            .collect())
    }

    async fn link_action(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
    ) -> Result<(), StorageError> {
        let mut store = self.lock();
        let position = store
            .links
            .iter()
            .filter(|(action, _, _)| *action == action_id)
            .count() as i64;
        store.links.push((action_id, instance_id, position));
        Ok(())
    }

    async fn link_action_at(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
        position: i64,
    ) -> Result<(), StorageError> {
        self.lock().links.push((action_id, instance_id, position));
        Ok(())
    }

    async fn unlink_action(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
    ) -> Result<bool, StorageError> {
        let mut store = self.lock();
        store.unlinks += 1;
        let before = store.links.len();
        store
            .links
            .retain(|(action, linked, _)| !(*action == action_id && *linked == instance_id));
        Ok(store.links.len() != before)
    }

    async fn get(&self, id: TriggerInstanceId) -> Result<Option<TriggerInstance>, StorageError> {
        Ok(self.lock().instances.iter().find(|i| i.id == id).cloned())
    }

    async fn save(&self, instance: &TriggerInstance) -> Result<(), StorageError> {
        let mut store = self.lock();
        if store.fail_save {
            return Err(StorageError::Connection {
                reason: "forced write failure".to_owned(),
            });
        }
        match store.instances.iter_mut().find(|i| i.id == instance.id) {
            Some(existing) => *existing = instance.clone(),
            None => store.instances.push(instance.clone()),
        }
        Ok(())
    }

    async fn delete(&self, _id: TriggerInstanceId) -> Result<bool, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn upsert_default(
        &self,
        _kind_id: &str,
        _name: &str,
    ) -> Result<TriggerInstanceId, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn set_enabled(
        &self,
        _id: TriggerInstanceId,
        _enabled: bool,
    ) -> Result<bool, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn count_of_kinds(
        &self,
        kind_ids: &[String],
    ) -> Result<usize, forge_storage::StorageError> {
        Ok(forge_storage::TriggerInstanceRepo::list_all(self)
            .await?
            .iter()
            .filter(|instance| kind_ids.contains(&instance.kind_id))
            .count())
    }

    async fn instances_by_action(
        &self,
    ) -> Result<
        std::collections::HashMap<forge_types::ActionId, Vec<forge_types::TriggerInstance>>,
        forge_storage::StorageError,
    > {
        Ok(Default::default())
    }

    async fn actions_by_instance(
        &self,
    ) -> Result<
        std::collections::HashMap<forge_types::TriggerInstanceId, Vec<forge_types::ActionId>>,
        forge_storage::StorageError,
    > {
        let mut links = std::collections::HashMap::new();
        for instance in self.list_all().await? {
            let actions = self.actions_using(instance.id).await?;
            if !actions.is_empty() {
                links.insert(instance.id, actions);
            }
        }
        Ok(links)
    }

    async fn apply_changes(
        &self,
        changes: &forge_storage::TriggerChanges,
    ) -> Result<(), forge_storage::StorageError> {
        for (action_id, instance_id) in &changes.unlinked {
            forge_storage::TriggerInstanceRepo::unlink_action(self, *action_id, *instance_id)
                .await?;
        }
        for instance in &changes.saved {
            forge_storage::TriggerInstanceRepo::save(self, instance).await?;
        }
        for (action_id, instance_id) in &changes.linked {
            forge_storage::TriggerInstanceRepo::link_action(self, *action_id, *instance_id).await?;
        }
        Ok(())
    }

    async fn commit_overlay_wiring(
        &self,
        _wiring: &forge_storage::TriggerWiring,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn set_all_enabled(
        &self,
        _ids: &[forge_types::TriggerInstanceId],
        _enabled: bool,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn toggle_enabled(
        &self,
        _id: forge_types::TriggerInstanceId,
    ) -> Result<Option<bool>, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn archive(
        &self,
        _id: forge_types::TriggerInstanceId,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn restore(
        &self,
        _id: forge_types::TriggerInstanceId,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn list_archived(
        &self,
    ) -> Result<Vec<forge_types::TriggerInstance>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

#[derive(Default)]
struct FakeActionRepo {
    actions: Mutex<Vec<Action>>,
}

impl FakeActionRepo {
    fn with(actions: Vec<Action>) -> Self {
        Self {
            actions: Mutex::new(actions),
        }
    }
}

#[async_trait]
impl ActionRepo for FakeActionRepo {
    async fn list(&self) -> Result<Vec<Action>, StorageError> {
        Ok(self.actions.lock_recover().clone())
    }

    async fn get(&self, id: ActionId) -> Result<Option<Action>, StorageError> {
        Ok(self
            .actions
            .lock_recover()
            .iter()
            .find(|a| a.id == id)
            .cloned())
    }

    async fn save(&self, _action: &Action) -> Result<(), StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }
    async fn telemetry(&self, _id: ActionId) -> Result<ActionTelemetry, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }
    async fn prune_executions_before(
        &self,
        _cutoff: OffsetDateTime,
        _chunk_rows: u32,
    ) -> Result<u64, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn count(&self) -> Result<usize, forge_storage::StorageError> {
        Ok(forge_storage::ActionRepo::list(self).await?.len())
    }

    async fn ids_named(
        &self,
        name: &str,
    ) -> Result<Vec<forge_types::ActionId>, forge_storage::StorageError> {
        Ok(forge_storage::ActionRepo::list(self)
            .await?
            .into_iter()
            .filter(|action| action.name == name)
            .map(|action| action.id)
            .collect())
    }

    async fn record_executions(
        &self,
        executions: &[forge_storage::ActionExecution],
    ) -> Result<(), forge_storage::StorageError> {
        if executions.is_empty() {
            return Ok(());
        }
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn set_enabled(
        &self,
        _id: forge_types::ActionId,
        _enabled: bool,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn toggle_enabled(
        &self,
        _id: forge_types::ActionId,
    ) -> Result<Option<bool>, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn duplicate(
        &self,
        _source_id: forge_types::ActionId,
        _new_id: forge_types::ActionId,
        _new_name: &str,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn archive_reporting_cancelled_runs(
        &self,
        _id: forge_types::ActionId,
    ) -> Result<Option<u64>, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn restore(
        &self,
        _id: forge_types::ActionId,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn list_archived(&self) -> Result<Vec<forge_types::Action>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

fn action(name: &str) -> Action {
    Action {
        id: ActionId::new(),
        name: name.to_owned(),
        group: None,
        queue_id: QueueId::new(),
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::default(),
        description: None,
        sub_actions: vec![],
    }
}

fn stored_instance(kind_id: &str) -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: kind_id.to_owned(),
        name: "Stored name".to_owned(),
        overrides: TriggerConfig::new(),
        enabled: false,
        user_defined: false,
        platform_scope: PlatformScope::Any,
        cooldown_secs: 45,
        cooldown_global: false,
        permission_rung: PermissionRung::Everyone,
    }
}

fn note_signal(selector: i64) -> MidiSignal {
    MidiSignal {
        kind_id: NOTE_ON.to_owned(),
        selector: Some(selector),
        channel: Some(3),
        device: Some("Keys".to_owned()),
    }
}

fn draft(
    instance_id: Option<TriggerInstanceId>,
    signal: MidiSignal,
    action_id: ActionId,
) -> MappingDraft {
    MappingDraft {
        instance_id,
        signal,
        action_id,
        name: "Draft name".to_owned(),
    }
}

fn mapping_row(name: &str, device: Option<&str>) -> MappingRow {
    MappingRow {
        id: TriggerInstanceId::new(),
        name: name.to_owned(),
        signal: MidiSignal {
            kind_id: NOTE_ON.to_owned(),
            selector: Some(60),
            channel: Some(1),
            device: device.map(str::to_owned),
        },
        action: None,
    }
}

fn devices(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

const STORED_DEVICES: &str = r#"["Keys B"]"#;
const KNOWN_PORT: &str = "Keys B";
const NEW_PORT: &str = "Pads A";

struct DeviceHarness {
    rt: tokio::runtime::Runtime,
    backend: Arc<crate::test_support::TestBackend>,
    writes: tokio::sync::mpsc::UnboundedReceiver<crate::test_support::SettingWrite>,
}

impl DeviceHarness {
    fn new(stored: &str, cx: &mut gpui::TestAppContext) -> Self {
        crate::test_support::install_presentation(cx);
        cx.update(|cx| cx.set_global(forge_components::Toasts::new()));
        let (backend, writes) = crate::test_support::test_backend();
        backend.seed_raw(&MIDI_KNOWN_DEVICES, stored);
        Self {
            rt: crate::test_support::runtime(),
            backend,
            writes,
        }
    }

    fn open(&self, cx: &mut gpui::TestAppContext) -> Entity<MidiScreenView> {
        let settings = self.backend.settings_repo();
        let bus = crate::test_support::quiet_bus(&self.rt);
        let handle = self.rt.handle().clone();
        let view = cx.update(|cx| {
            cx.new(|cx| {
                MidiScreenView::new(
                    SwitchableMidiSink::new(),
                    None,
                    Arc::new(FakeTriggerRepo::default()),
                    Arc::new(FakeActionRepo::with(Vec::new())),
                    settings,
                    bus,
                    handle,
                    cx,
                )
            })
        });
        self.settle(cx);
        view
    }

    fn settle(&self, cx: &mut gpui::TestAppContext) {
        crate::test_support::settle_runtime_work(cx, &self.rt);
    }

    fn device_writes(&mut self) -> Vec<Vec<String>> {
        crate::test_support::writes_to(&mut self.writes, MIDI_KNOWN_DEVICES.name())
            .iter()
            .map(|raw| serde_json::from_str(raw).unwrap())
            .collect()
    }
}

fn plug_in(view: &Entity<MidiScreenView>, cx: &mut gpui::TestAppContext) {
    view.update(cx, |view, cx| {
        view.live_ports = vec![NEW_PORT.to_owned()];
        view.remember_live_ports(cx);
    });
}

fn device_failure(view: &Entity<MidiScreenView>, cx: &mut gpui::TestAppContext) -> Option<String> {
    view.read_with(cx, |view, _| view.known_devices.failure())
}

fn merged() -> Vec<String> {
    vec![KNOWN_PORT.to_owned(), NEW_PORT.to_owned()]
}

mod save_mapping {
    use super::*;

    #[tokio::test]
    async fn creates_enabled_user_defined_instance_for_new_draft() {
        let triggers = FakeTriggerRepo::default();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);

        save_mapping(&triggers, &actions, draft(None, note_signal(60), target.id))
            .await
            .unwrap();

        let stored = triggers.instances();
        assert_eq!(stored.len(), 1);
        let created = &stored[0];
        assert!(created.enabled);
        assert!(created.user_defined);
        assert_eq!(created.name, "Draft name");
        assert_eq!(created.kind_id, NOTE_ON);
        assert_eq!(created.overrides.get("note"), Some(&Variant::Int(60)));
        assert_eq!(created.overrides.get("channel"), Some(&Variant::Int(3)));
        assert_eq!(
            created.overrides.get("device"),
            Some(&Variant::String("Keys".to_owned()))
        );
    }

    #[tokio::test]
    async fn links_new_mapping_to_drafted_action() {
        let triggers = FakeTriggerRepo::default();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);
        let existing = stored_instance("core.manual");
        triggers.seed_link(target.id, existing.id, 0);
        triggers.seed(existing);

        save_mapping(&triggers, &actions, draft(None, note_signal(60), target.id))
            .await
            .unwrap();

        let created = triggers.instances()[1].id;
        assert!(
            triggers
                .links()
                .iter()
                .any(|(action, instance, _)| *action == target.id && *instance == created)
        );
    }

    async fn edited_to_control_change() -> TriggerInstance {
        let triggers = FakeTriggerRepo::default();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);
        let existing = stored_instance(NOTE_ON);
        let existing_id = existing.id;
        triggers.seed(existing);
        let mut signal = note_signal(7);
        signal.kind_id = CONTROL_CHANGE.to_owned();

        save_mapping(
            &triggers,
            &actions,
            draft(Some(existing_id), signal, target.id),
        )
        .await
        .unwrap();

        triggers.instances().remove(0)
    }

    #[tokio::test]
    async fn edit_renames_from_draft() {
        assert_eq!(edited_to_control_change().await.name, "Draft name");
    }

    #[tokio::test]
    async fn edit_keeps_cooldowns() {
        let saved = edited_to_control_change().await;

        assert_eq!((saved.cooldown_secs, saved.cooldown_global), (45, false));
    }

    #[tokio::test]
    async fn edit_keeps_mapping_disabled() {
        assert!(!edited_to_control_change().await.enabled);
    }

    #[tokio::test]
    async fn edit_rewrites_kind_with_its_selector() {
        let saved = edited_to_control_change().await;

        assert_eq!(
            (saved.kind_id.as_str(), saved.overrides.get("controller")),
            (CONTROL_CHANGE, Some(&Variant::Int(7)))
        );
    }

    #[tokio::test]
    async fn keeps_link_when_action_unchanged() {
        let triggers = FakeTriggerRepo::default();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);
        let existing = stored_instance(NOTE_ON);
        let existing_id = existing.id;
        triggers.seed(existing);
        triggers.seed_link(target.id, existing_id, 4);

        save_mapping(
            &triggers,
            &actions,
            draft(Some(existing_id), note_signal(61), target.id),
        )
        .await
        .unwrap();

        assert_eq!(
            (triggers.unlinks(), triggers.links()),
            (0, vec![(target.id, existing_id, 4)])
        );
    }

    #[tokio::test]
    async fn moves_link_when_action_changes() {
        let triggers = FakeTriggerRepo::default();
        let previous = action("Old target");
        let next = action("New target");
        let actions = FakeActionRepo::with(vec![previous.clone(), next.clone()]);
        let existing = stored_instance(NOTE_ON);
        let existing_id = existing.id;
        triggers.seed(existing);
        triggers.seed_link(previous.id, existing_id, 0);

        save_mapping(
            &triggers,
            &actions,
            draft(Some(existing_id), note_signal(61), next.id),
        )
        .await
        .unwrap();

        assert_eq!(triggers.links(), vec![(next.id, existing_id, 0)]);
    }

    #[tokio::test]
    async fn returns_error_without_recreating_missing_instance() {
        let triggers = FakeTriggerRepo::default();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);

        let result = save_mapping(
            &triggers,
            &actions,
            draft(Some(TriggerInstanceId::new()), note_signal(60), target.id),
        )
        .await;

        assert!(result.is_err());
        assert!(triggers.instances().is_empty());
    }

    #[tokio::test]
    async fn returns_error_when_write_fails() {
        let triggers = FakeTriggerRepo::failing_save();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);

        let result =
            save_mapping(&triggers, &actions, draft(None, note_signal(60), target.id)).await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn links_nothing_when_write_fails() {
        let triggers = FakeTriggerRepo::failing_save();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);

        let _failed =
            save_mapping(&triggers, &actions, draft(None, note_signal(60), target.id)).await;

        assert!(triggers.links().is_empty());
    }
}

mod load_mappings {
    use super::*;

    async fn midi_and_chat_rows() -> (Vec<MappingRow>, TriggerInstanceId) {
        let triggers = FakeTriggerRepo::default();
        let target = action("Play sound");
        let actions = FakeActionRepo::with(vec![target.clone()]);
        triggers.seed(stored_instance("twitch.chat"));
        let midi = stored_instance(NOTE_ON);
        let midi_id = midi.id;
        triggers.seed(midi);
        triggers.seed_link(target.id, midi_id, 0);

        (load_mappings(&triggers, &actions).await.unwrap(), midi_id)
    }

    #[tokio::test]
    async fn returns_only_midi_rows() {
        let (rows, midi_id) = midi_and_chat_rows().await;

        let ids: Vec<TriggerInstanceId> = rows.iter().map(|row| row.id).collect();
        assert_eq!(ids, vec![midi_id]);
    }

    #[tokio::test]
    async fn attaches_linked_action_name() {
        let (rows, _) = midi_and_chat_rows().await;

        assert_eq!(
            rows[0].action.as_ref().map(|(_, name)| name.as_str()),
            Some("Play sound")
        );
    }

    #[tokio::test]
    async fn marks_row_unassigned_when_action_gone() {
        let triggers = FakeTriggerRepo::default();
        let actions = FakeActionRepo::default();
        let midi = stored_instance(NOTE_ON);
        let midi_id = midi.id;
        triggers.seed(midi);
        triggers.seed_link(ActionId::new(), midi_id, 0);

        let rows = load_mappings(&triggers, &actions).await.unwrap();

        assert!(rows[0].action.is_none());
    }
}

mod visible_mappings {
    use super::*;

    #[rstest]
    #[case::keys_selected(Some("Keys"), vec!["keys", "any"])]
    #[case::pad_selected(Some("Pad"), vec!["pad", "any"])]
    #[case::unknown_device_selected(Some("Ghost"), vec!["any"])]
    #[case::nothing_selected(None, vec!["keys", "pad", "any"])]
    fn shows_unbound_rows_beside_selected_device_rows(
        #[case] selected: Option<&str>,
        #[case] expected: Vec<&str>,
    ) {
        let rows = vec![
            mapping_row("keys", Some("Keys")),
            mapping_row("pad", Some("Pad")),
            mapping_row("any", None),
        ];

        let names: Vec<&str> = visible_mappings(&rows, selected)
            .iter()
            .map(|row| row.name.as_str())
            .collect();

        assert_eq!(names, expected);
    }
}

mod resolve_selection {
    use super::*;

    #[test]
    fn keeps_listed_device() {
        assert_eq!(
            resolve_selection(&devices(&["A", "B"]), Some("B")).as_deref(),
            Some("B")
        );
    }

    #[rstest]
    #[case::nothing_selected(None)]
    #[case::selected_device_gone(Some("Gone"))]
    fn falls_back_to_first_device(#[case] current: Option<&str>) {
        assert_eq!(
            resolve_selection(&devices(&["A", "B"]), current).as_deref(),
            Some("A")
        );
    }

    #[rstest]
    #[case::with_selection(Some("A"))]
    #[case::without_selection(None)]
    fn returns_none_without_devices(#[case] current: Option<&str>) {
        assert_eq!(resolve_selection(&devices(&[]), current), None);
    }
}

mod follow_device {
    use super::*;

    #[rstest]
    #[case::other_selected(Some("A"))]
    #[case::nothing_selected(None)]
    fn switches_to_known_saved_device(#[case] current: Option<&str>) {
        assert_eq!(
            follow_device(&devices(&["A", "B"]), current, Some("B")).as_deref(),
            Some("B")
        );
    }

    #[rstest]
    #[case::already_selected(Some("A"))]
    #[case::unknown_device(Some("Ghost"))]
    #[case::nothing_saved(None)]
    fn returns_none_for_saved_device(#[case] saved: Option<&str>) {
        assert_eq!(follow_device(&devices(&["A", "B"]), Some("A"), saved), None);
    }
}

mod crumb {
    use super::*;

    #[gpui::test]
    fn targets_midi_category_on_hub(cx: &mut gpui::TestAppContext) {
        let rt = crate::test_support::runtime();
        let bus = crate::test_support::quiet_bus(&rt);
        let storage = rt.block_on(crate::test_support::sandboxed_provider());
        let (settings, _writes) = crate::test_support::test_backend();
        let trigger_repo = storage.trigger_instance_repo();
        let action_repo = storage.action_repo();
        let handle = rt.handle().clone();

        let category = forge_midi::MIDI_INTEGRATION.category;
        let targets = crate::test_support::hub_crumb_targets(cx, Some(category), |_, cx| {
            MidiScreenView::new(
                SwitchableMidiSink::new(),
                None,
                trigger_repo,
                action_repo,
                settings.settings_repo(),
                bus,
                handle,
                cx,
            )
        });

        assert_eq!(
            targets,
            vec![forge_ui_base::Screen::Integrations(Some(category))]
        );
    }
}

mod known_devices {
    use super::*;

    fn unreachable_store() -> String {
        crate::test_support::shown_in_english(StorageError::Connection {
            reason: crate::test_support::SETTINGS_READ_FAILED.to_owned(),
        })
    }

    fn undecodable_value() -> String {
        crate::test_support::shown_in_english(StorageError::UndecodableSetting {
            key: MIDI_KNOWN_DEVICES.name().to_owned(),
        })
    }

    #[rstest]
    #[case::unreachable_store(STORED_DEVICES, true, unreachable_store)]
    #[case::undecodable_value("not json", false, undecodable_value)]
    fn live_port_after_failed_load_writes_nothing_keeping_failure(
        #[case] stored: &str,
        #[case] reads_fail: bool,
        #[case] reason: fn() -> String,
    ) {
        let mut cx = gpui::TestAppContext::single();
        let expected = reason();
        let mut harness = DeviceHarness::new(stored, &mut cx);
        if reads_fail {
            harness.backend.fault_reads(
                MIDI_KNOWN_DEVICES.name(),
                crate::test_support::ReadFault::Fails,
            );
        }
        let view = harness.open(&mut cx);

        plug_in(&view, &mut cx);
        harness.settle(&mut cx);

        assert_eq!(
            (harness.device_writes(), device_failure(&view, &mut cx)),
            (Vec::<Vec<String>>::new(), Some(expected))
        );
    }

    fn plugged_in_while_pending(
        cx: &mut gpui::TestAppContext,
    ) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
        let mut harness = DeviceHarness::new(STORED_DEVICES, cx);
        let gate = Arc::new(tokio::sync::Notify::new());
        harness.backend.fault_reads(
            MIDI_KNOWN_DEVICES.name(),
            crate::test_support::ReadFault::Held(Arc::clone(&gate)),
        );
        let view = harness.open(cx);
        plug_in(&view, cx);
        harness.settle(cx);
        let while_pending = harness.device_writes();
        harness.backend.heal_reads(MIDI_KNOWN_DEVICES.name());
        gate.notify_one();
        harness.settle(cx);
        (while_pending, harness.device_writes())
    }

    #[gpui::test]
    fn port_seen_while_load_pending_writes_nothing_yet(cx: &mut gpui::TestAppContext) {
        let (while_pending, _) = plugged_in_while_pending(cx);

        assert_eq!(while_pending, Vec::<Vec<String>>::new());
    }

    #[gpui::test]
    fn port_seen_while_load_pending_is_merged_once_load_lands(cx: &mut gpui::TestAppContext) {
        let (_, after_load) = plugged_in_while_pending(cx);

        assert_eq!(after_load, vec![merged()]);
    }

    #[gpui::test]
    fn retry_after_failed_load_keeps_stored_devices_on_new_port(cx: &mut gpui::TestAppContext) {
        let mut harness = DeviceHarness::new(STORED_DEVICES, cx);
        harness.backend.fault_reads(
            MIDI_KNOWN_DEVICES.name(),
            crate::test_support::ReadFault::Fails,
        );
        let view = harness.open(cx);
        harness.backend.heal_reads(MIDI_KNOWN_DEVICES.name());

        view.update(cx, |view, cx| view.load_known_devices(cx));
        harness.settle(cx);
        plug_in(&view, cx);
        harness.settle(cx);

        assert_eq!(harness.device_writes(), vec![merged()]);
    }

    #[gpui::test]
    fn failed_write_shows_error_without_reload(cx: &mut gpui::TestAppContext) {
        let read_only = crate::test_support::shown_in_english(StorageError::Connection {
            reason: crate::test_support::SETTINGS_WRITE_FAILED.to_owned(),
        });
        let harness = DeviceHarness::new(STORED_DEVICES, cx);
        harness.backend.fail_writes(MIDI_KNOWN_DEVICES.name());
        let view = harness.open(cx);
        let reload_gate = Arc::new(tokio::sync::Notify::new());
        harness.backend.fault_reads(
            MIDI_KNOWN_DEVICES.name(),
            crate::test_support::ReadFault::Held(reload_gate),
        );

        plug_in(&view, cx);
        harness.settle(cx);

        assert_eq!(device_failure(&view, cx), Some(read_only));
    }
}

mod mapping_keys {
    use super::*;

    fn stepped(
        cx: &mut gpui::TestAppContext,
        steps: &[ListStep],
    ) -> (Option<TriggerInstanceId>, [TriggerInstanceId; 2]) {
        let harness = DeviceHarness::new(STORED_DEVICES, cx);
        let view = harness.open(cx);
        let (first, second) = (mapping_row("first", None), mapping_row("second", None));
        let ids = [first.id, second.id];

        let target = view.update(cx, |view, cx| {
            view.mappings = vec![first, second];
            for step in steps {
                view.step_list(*step, cx);
            }
            view.mapping_keys.activation_target(&ids)
        });
        (target, ids)
    }

    #[gpui::test]
    fn next_from_nothing_targets_first_mapping(cx: &mut gpui::TestAppContext) {
        let (target, [first, _]) = stepped(cx, &[ListStep::Next]);

        assert_eq!(target, Some(first));
    }

    #[gpui::test]
    fn next_targets_following_mapping(cx: &mut gpui::TestAppContext) {
        let (target, [_, second]) = stepped(cx, &[ListStep::Next, ListStep::Next]);

        assert_eq!(target, Some(second));
    }

    #[gpui::test]
    fn prev_targets_preceding_mapping(cx: &mut gpui::TestAppContext) {
        let (target, [first, _]) = stepped(cx, &[ListStep::Next, ListStep::Next, ListStep::Prev]);

        assert_eq!(target, Some(first));
    }
}

mod capture {
    use super::*;

    #[gpui::test]
    fn cancel_list_ends_learn(cx: &mut gpui::TestAppContext) {
        let harness = DeviceHarness::new(STORED_DEVICES, cx);
        let view = harness.open(cx);

        view.update(cx, |view, cx| {
            view.capture = Capture::Learn;
            view.cancel_list(cx);
        });

        assert!(view.read_with(cx, |view, _| view.capture == Capture::Off));
    }
}
