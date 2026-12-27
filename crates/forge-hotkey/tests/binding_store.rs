#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod support;

use std::sync::Arc;

use forge_hotkey::testing::{RecordedCall, RecordingBackend};
use forge_hotkey::vocabulary::event_kinds;
use forge_hotkey::{
    BindingUpdate, HotkeyClient, HotkeyCombo, HotkeyEdge, HotkeyError, HotkeyId, HotkeyReconciler,
    cleanup_stale_combo_instances, delete_binding, delete_binding_half, do_bind, load_bindings,
    persisted_hotkey_combos, rebind_combo, set_binding_enabled, update_binding,
};
use forge_storage::DataProvider;
use forge_storage_sqlite::OpenConfig;
use forge_types::{ActionId, TriggerInstanceId};
use rstest::rstest;
use support::{
    OTHER_KIND, clip, instance, recording_client, seed_action, seed_disabled_instance,
    seed_instance, store, stored_combo, stored_combos,
};

struct Reconciled {
    reconciler: Arc<HotkeyReconciler>,
    client: Arc<HotkeyClient>,
    recorder: Arc<RecordingBackend>,
}

impl Reconciled {
    fn id_of(&self, combo: &str) -> HotkeyId {
        self.client
            .registered_combos()
            .into_iter()
            .find(|(_, known)| known.as_str() == combo)
            .map(|(id, _)| id)
            .unwrap()
    }

    fn registered(&self) -> Vec<String> {
        let mut combos: Vec<String> = self
            .client
            .registered_combos()
            .into_iter()
            .map(|(_, combo)| combo.as_str().to_owned())
            .collect();
        combos.sort();
        combos
    }
}

async fn reconciled(backend: &Arc<dyn DataProvider>) -> Reconciled {
    let (client, recorder) = recording_client();
    let reconciler = HotkeyReconciler::new(
        Arc::clone(&client),
        backend.trigger_instance_repo(),
        backend.soundboard_clips_repo(),
    );
    reconciler.reconcile().await;
    Reconciled {
        reconciler,
        client,
        recorder,
    }
}

async fn seed_clip_on(backend: &Arc<dyn DataProvider>, combo: &str) {
    backend
        .soundboard_clips_repo()
        .save(&clip(Some(combo)))
        .await
        .unwrap();
}

async fn stored_press_combos(backend: &Arc<dyn DataProvider>) -> Vec<String> {
    let stored = backend.trigger_instance_repo().list_all().await.unwrap();
    stored_combos(&stored)
        .into_iter()
        .filter(|(kind, _)| kind == event_kinds::GLOBAL_PRESSED)
        .filter_map(|(_, combo)| combo)
        .collect()
}

fn update_to(
    instance_id: TriggerInstanceId,
    combo: &str,
    edge: HotkeyEdge,
    action_id: ActionId,
) -> BindingUpdate {
    BindingUpdate {
        instance_id,
        combo: combo.to_owned(),
        edge,
        action_id,
    }
}

async fn apply_update(
    backend: &Arc<dyn DataProvider>,
    rig: &Reconciled,
    update: BindingUpdate,
) -> Result<(), HotkeyError> {
    update_binding(Arc::clone(&rig.reconciler), Arc::clone(backend), update).await
}

async fn stored_kind_and_combo(
    backend: &Arc<dyn DataProvider>,
    instance: TriggerInstanceId,
) -> Option<(String, Option<String>)> {
    backend
        .trigger_instance_repo()
        .get(instance)
        .await
        .unwrap()
        .map(|stored| {
            (
                stored.kind_id.clone(),
                stored_combo(&stored).map(str::to_owned),
            )
        })
}

fn pressed_on(combo: &str) -> Option<(String, Option<String>)> {
    Some((
        event_kinds::GLOBAL_PRESSED.to_owned(),
        Some(combo.to_owned()),
    ))
}

struct RowShapes(Vec<(&'static str, HotkeyEdge, TriggerInstanceId)>);

impl RowShapes {
    fn id_of(&self, combo: &str, edge: HotkeyEdge) -> TriggerInstanceId {
        self.0
            .iter()
            .find(|(seeded, seeded_edge, _)| *seeded == combo && *seeded_edge == edge)
            .map(|(_, _, id)| *id)
            .unwrap()
    }
}

async fn seed_row_shapes(backend: &Arc<dyn DataProvider>) -> RowShapes {
    let mut seeded = Vec::new();
    for (combo, edge) in [
        ("Ctrl+F1", HotkeyEdge::Press),
        ("Ctrl+F1", HotkeyEdge::Release),
        ("Ctrl+F2", HotkeyEdge::Press),
        ("Ctrl+F3", HotkeyEdge::Release),
    ] {
        let kind_id = match edge {
            HotkeyEdge::Press => event_kinds::GLOBAL_PRESSED,
            HotkeyEdge::Release => event_kinds::GLOBAL_RELEASED,
        };
        seeded.push((
            combo,
            edge,
            seed_instance(backend, kind_id, Some(combo)).await,
        ));
    }
    RowShapes(seeded)
}

#[derive(Debug, Clone, Copy)]
enum ComboMove {
    Rebind,
    Update,
}

impl ComboMove {
    async fn apply(
        self,
        backend: &Arc<dyn DataProvider>,
        rig: &Reconciled,
        instance: TriggerInstanceId,
        action: ActionId,
        from: &str,
        to: &str,
    ) -> Result<(), HotkeyError> {
        match self {
            Self::Rebind => {
                rebind_combo(
                    Arc::clone(&rig.reconciler),
                    Arc::clone(backend),
                    from.to_owned(),
                    to.to_owned(),
                )
                .await
            }
            Self::Update => {
                apply_update(
                    backend,
                    rig,
                    update_to(instance, to, HotkeyEdge::Press, action),
                )
                .await
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum HandTypedPath {
    DoBind,
    Rebind,
    Update,
    Delete,
}

impl HandTypedPath {
    async fn apply(self, backend: &Arc<dyn DataProvider>, rig: &Reconciled, action: ActionId) {
        let bind = |combo: &str| {
            do_bind(
                Arc::clone(&rig.reconciler),
                Arc::clone(backend),
                combo.to_owned(),
                HotkeyEdge::Press,
                action,
            )
        };
        let only_instance = || async {
            let stored = backend.trigger_instance_repo().list_all().await.unwrap();
            assert_eq!(stored.len(), 1);
            stored[0].id
        };
        match self {
            Self::DoBind => bind(" f3 + ctrl ").await.unwrap(),
            Self::Rebind => {
                bind("Ctrl+F3").await.unwrap();
                rebind_combo(
                    Arc::clone(&rig.reconciler),
                    Arc::clone(backend),
                    "ctrl + f3".to_owned(),
                    " alt + f4 ".to_owned(),
                )
                .await
                .unwrap();
            }
            Self::Update => {
                bind("Ctrl+F3").await.unwrap();
                let id = only_instance().await;
                apply_update(
                    backend,
                    rig,
                    update_to(id, " shift + f5 ", HotkeyEdge::Press, action),
                )
                .await
                .unwrap();
            }
            Self::Delete => {
                bind("Shift+F5").await.unwrap();
                delete_binding(
                    Arc::clone(&rig.reconciler),
                    Arc::clone(backend),
                    "f5 + shift".to_owned(),
                )
                .await
                .unwrap();
            }
        }
    }
}

fn to_strings(combos: &[&str]) -> Vec<String> {
    combos.iter().map(|combo| (*combo).to_owned()).collect()
}

mod load_bindings {
    use super::*;

    #[tokio::test]
    async fn keeps_only_hotkey_edges_with_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("Ctrl+F2")).await;
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, None).await;
        seed_instance(&backend, OTHER_KIND, Some("Ctrl+F3")).await;

        let rows = load_bindings(Arc::clone(&backend), Vec::new())
            .await
            .unwrap();

        let combos: Vec<&str> = rows.iter().map(|row| row.combo.as_str()).collect();
        assert_eq!(combos, ["Ctrl+F1", "Ctrl+F2"]);
    }

    #[tokio::test]
    async fn sorts_by_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        for combo in ["Meta+B", "Alt+C", "Ctrl+A"] {
            seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some(combo)).await;
        }

        let rows = load_bindings(Arc::clone(&backend), Vec::new())
            .await
            .unwrap();

        let combos: Vec<&str> = rows.iter().map(|row| row.combo.as_str()).collect();
        assert_eq!(combos, ["Alt+C", "Ctrl+A", "Meta+B"]);
    }

    #[tokio::test]
    async fn marks_registered_when_client_holds_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F2")).await;

        let rows = load_bindings(
            Arc::clone(&backend),
            vec![(HotkeyId(1), "Ctrl+F1".to_owned())],
        )
        .await
        .unwrap();

        let flags: Vec<(&str, bool)> = rows
            .iter()
            .map(|row| (row.combo.as_str(), row.registered))
            .collect();
        assert_eq!(flags, [("Ctrl+F1", true), ("Ctrl+F2", false)]);
    }

    #[rstest]
    #[case::linked(0, Some("Play sound"))]
    #[case::unlinked(1, None)]
    #[tokio::test]
    async fn primary_action(#[case] row: usize, #[case] expected: Option<&str>) {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let bound = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F2")).await;
        backend
            .trigger_instance_repo()
            .link_action(action, bound)
            .await
            .unwrap();

        let rows = load_bindings(Arc::clone(&backend), Vec::new())
            .await
            .unwrap();

        let expected = expected.map(|name| (action, name.to_owned()));
        assert_eq!(rows[row].primary_action(), expected.as_ref());
    }

    #[rstest]
    #[case::hold_press_key("Ctrl+F1", HotkeyEdge::Press, true)]
    #[case::press_only("Ctrl+F2", HotkeyEdge::Press, false)]
    #[case::release_only("Ctrl+F3", HotkeyEdge::Release, false)]
    #[tokio::test]
    async fn row_key(#[case] combo: &str, #[case] key_edge: HotkeyEdge, #[case] is_hold: bool) {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let seeded = seed_row_shapes(&backend).await;

        let rows = load_bindings(Arc::clone(&backend), Vec::new())
            .await
            .unwrap();

        let row = rows.iter().find(|row| row.combo == combo).unwrap();
        assert_eq!(
            (row.key, row.is_hold()),
            (seeded.id_of(combo, key_edge), is_hold)
        );
    }

    #[tokio::test]
    async fn yields_one_row_per_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_row_shapes(&backend).await;

        let rows = load_bindings(Arc::clone(&backend), Vec::new())
            .await
            .unwrap();

        let combos: Vec<&str> = rows.iter().map(|row| row.combo.as_str()).collect();
        assert_eq!(combos, ["Ctrl+F1", "Ctrl+F2", "Ctrl+F3"]);
    }

    #[tokio::test]
    async fn hold_row_keeps_release_half() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let seeded = seed_row_shapes(&backend).await;

        let rows = load_bindings(Arc::clone(&backend), Vec::new())
            .await
            .unwrap();

        assert_eq!(
            rows[0].half(HotkeyEdge::Release).map(|h| h.instance_id),
            Some(seeded.id_of("Ctrl+F1", HotkeyEdge::Release))
        );
    }

    #[tokio::test]
    async fn hold_is_off_when_release_half_disabled() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        seed_disabled_instance(&backend, event_kinds::GLOBAL_RELEASED, "Ctrl+F1").await;

        let rows = load_bindings(Arc::clone(&backend), Vec::new())
            .await
            .unwrap();

        assert!(
            !rows[0].enabled(),
            "a hold that starts but cannot stop must not read as on"
        );
    }

    #[tokio::test]
    async fn joins_hand_typed_half_with_canonical_partner() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("f5")).await;
        seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F5")).await;

        let rows = load_bindings(Arc::clone(&backend), vec![(HotkeyId(1), "F5".to_owned())])
            .await
            .unwrap();

        let summary: Vec<(&str, bool)> = rows
            .iter()
            .map(|row| (row.combo.as_str(), row.registered))
            .collect();
        assert_eq!(summary, [("F5", true)]);
    }
}

mod cleanup {
    use super::*;

    #[tokio::test]
    async fn deletes_linked_instance() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        backend
            .trigger_instance_repo()
            .link_action(action, instance)
            .await
            .unwrap();

        cleanup_stale_combo_instances(&backend, "Ctrl+F1")
            .await
            .unwrap();

        assert!(
            backend
                .trigger_instance_repo()
                .get(instance)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[rstest]
    #[case::other_combo(event_kinds::GLOBAL_PRESSED, "Ctrl+F2")]
    #[case::other_kind(OTHER_KIND, "Ctrl+F1")]
    #[tokio::test]
    async fn spares(#[case] kind_id: &str, #[case] combo: &str) {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let spared = seed_instance(&backend, kind_id, Some(combo)).await;

        cleanup_stale_combo_instances(&backend, "Ctrl+F1")
            .await
            .unwrap();

        let repo = backend.trigger_instance_repo();
        assert!(repo.get(spared).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn removes_both_edges() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        let release = seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("Ctrl+F1")).await;

        cleanup_stale_combo_instances(&backend, "Ctrl+F1")
            .await
            .unwrap();

        let repo = backend.trigger_instance_repo();
        assert!(repo.get(press).await.unwrap().is_none());
        assert!(
            repo.get(release).await.unwrap().is_none(),
            "the release half must not be orphaned by a combo cleanup"
        );
    }

    #[tokio::test]
    async fn removes_hand_typed_spelling() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("f5")).await;

        cleanup_stale_combo_instances(&backend, "F5").await.unwrap();

        let left = backend.trigger_instance_repo().list_all().await.unwrap();
        assert!(
            left.is_empty(),
            "a legacy f5 row outlived the F5 cleanup: {left:?}"
        );
    }
}

mod delete_half {
    use super::*;

    #[tokio::test]
    async fn keeps_partner_with_its_link() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let start = seed_action(&backend, "Start").await;
        let stop = seed_action(&backend, "Stop").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        let release = seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("Ctrl+F1")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(start, press).await.unwrap();
        repo.link_action(stop, release).await.unwrap();

        delete_binding_half(Arc::clone(&backend), press)
            .await
            .unwrap();

        assert!(repo.get(press).await.unwrap().is_none());
        assert_eq!(repo.actions_using(release).await.unwrap(), [stop]);
    }
}

mod set_enabled {
    use super::*;

    #[tokio::test]
    async fn applies_to_every_given_instance() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        let release = seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("Ctrl+F1")).await;
        let rig = reconciled(&backend).await;

        set_binding_enabled(
            rig.reconciler,
            Arc::clone(&backend),
            vec![press, release],
            false,
        )
        .await
        .unwrap();

        let repo = backend.trigger_instance_repo();
        let states: Vec<bool> = vec![
            repo.get(press).await.unwrap().unwrap().enabled,
            repo.get(release).await.unwrap().unwrap().enabled,
        ];
        assert_eq!(states, [false, false]);
    }

    #[tokio::test]
    async fn releases_combo_when_every_half_disabled() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let release = seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F1")).await;
        let rig = reconciled(&backend).await;

        set_binding_enabled(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            vec![press, release],
            false,
        )
        .await
        .unwrap();

        assert!(rig.registered().is_empty());
    }
}

mod persisted_combos {
    use super::*;

    #[test]
    fn skip_disabled() {
        let mut disabled = instance(event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1"));
        disabled.enabled = false;
        let enabled = instance(event_kinds::GLOBAL_RELEASED, Some("Ctrl+F2"));

        let combos = persisted_hotkey_combos(&[disabled, enabled]);

        assert_eq!(combos.into_iter().collect::<Vec<_>>(), ["Ctrl+F2"]);
    }

    #[rstest]
    #[case::hold_once(&[(event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")), (event_kinds::GLOBAL_RELEASED, Some("Ctrl+F1"))], &["Ctrl+F1"])]
    #[case::release_only(&[(event_kinds::GLOBAL_RELEASED, Some("Ctrl+F2"))], &["Ctrl+F2"])]
    #[case::no_combo_skipped(&[(event_kinds::GLOBAL_PRESSED, None)], &[])]
    #[case::other_kind_skipped(&[(OTHER_KIND, Some("Ctrl+F3"))], &[])]
    fn lists(#[case] seeded: &[(&str, Option<&str>)], #[case] expected: &[&str]) {
        let instances: Vec<_> = seeded
            .iter()
            .map(|(kind_id, combo)| instance(kind_id, *combo))
            .collect();

        let combos = persisted_hotkey_combos(&instances);

        let listed: Vec<&str> = combos.iter().map(String::as_str).collect();
        assert_eq!(listed, expected);
    }

    #[test]
    fn fold_hand_typed_spellings() {
        let instances = [
            instance(event_kinds::GLOBAL_PRESSED, Some("f5")),
            instance(event_kinds::GLOBAL_RELEASED, Some("F5")),
            instance(event_kinds::GLOBAL_PRESSED, Some("shift+ctrl+1")),
        ];

        let combos = persisted_hotkey_combos(&instances);

        let listed: Vec<&str> = combos.iter().map(String::as_str).collect();
        assert_eq!(listed, ["Ctrl+Shift+1", "F5"]);
    }
}

mod claim_order {
    use super::*;

    #[rstest]
    #[case::rebind(ComboMove::Rebind)]
    #[case::update(ComboMove::Update)]
    #[tokio::test]
    async fn registers_new_before_releasing_old(#[case] combo_move: ComboMove) {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let rig = reconciled(&backend).await;
        let old_id = rig.id_of("F1");
        let before = rig.recorder.calls().len();

        combo_move
            .apply(&backend, &rig, instance, action, "F1", "F2")
            .await
            .unwrap();

        let calls = rig.recorder.calls().split_off(before);
        assert!(
            matches!(
                calls.as_slice(),
                [
                    RecordedCall::Register(_, new),
                    RecordedCall::Unregister(old),
                ] if new.as_str() == "F2" && *old == old_id
            ),
            "got {calls:?}"
        );
    }
}

mod rebind {
    use super::*;

    #[tokio::test]
    async fn keeps_old_binding_when_new_combo_refused() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let rig = reconciled(&backend).await;
        let old_id = rig.id_of("F1");
        rig.recorder
            .fail_next_register(&HotkeyCombo::parse("F2").unwrap());

        let outcome = rebind_combo(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F1".to_owned(),
            "F2".to_owned(),
        )
        .await;

        assert!(outcome.is_err());
        let live: Vec<(HotkeyId, String)> = rig
            .client
            .registered_combos()
            .into_iter()
            .map(|(id, combo)| (id, combo.as_str().to_owned()))
            .collect();
        assert_eq!(live, [(old_id, "F1".to_owned())]);
        let stored = backend.trigger_instance_repo().list_all().await.unwrap();
        assert_eq!(
            stored_combos(&stored),
            [(
                event_kinds::GLOBAL_PRESSED.to_owned(),
                Some("F1".to_owned())
            )]
        );
    }

    #[tokio::test]
    async fn moves_both_halves_with_links() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Push to talk").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F1")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(action, press).await.unwrap();
        let rig = reconciled(&backend).await;

        rebind_combo(
            rig.reconciler,
            Arc::clone(&backend),
            "F1".to_owned(),
            "F2".to_owned(),
        )
        .await
        .unwrap();

        let stored = repo.list_all().await.unwrap();
        assert_eq!(
            stored_combos(&stored),
            [
                (
                    event_kinds::GLOBAL_PRESSED.to_owned(),
                    Some("F2".to_owned())
                ),
                (
                    event_kinds::GLOBAL_RELEASED.to_owned(),
                    Some("F2".to_owned())
                ),
            ]
        );
        assert_eq!(repo.actions_using(press).await.unwrap(), [action]);
    }

    #[tokio::test]
    async fn leaves_bindings_unchanged_when_write_fails() {
        let scratch = tempfile::tempdir().unwrap();
        let url = format!(
            "sqlite://{}?mode=rwc",
            scratch.path().join("qcg_atomic.db").display()
        );
        let backend: Arc<dyn DataProvider> = Arc::new(
            forge_storage_sqlite::SqliteBackend::open(OpenConfig::fixed_key(
                &url,
                [0x11; 32],
                scratch.path().to_owned(),
            ))
            .await
            .unwrap(),
        );
        let held = seed_action(&backend, "Push to talk").await;
        let displaced_action = seed_action(&backend, "Scene swap").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F1")).await;
        let displaced = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F2")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(held, press).await.unwrap();
        repo.link_action(displaced_action, displaced).await.unwrap();
        let rig = reconciled(&backend).await;
        let before = stored_combos(&repo.list_all().await.unwrap());
        let raw = sqlx::SqlitePool::connect(&url).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE TRIGGER qcg_refuse_released_move BEFORE UPDATE ON trigger_instances
             WHEN NEW.kind_id = '{}' AND NEW.name = 'F2'
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
            event_kinds::GLOBAL_RELEASED
        )))
        .execute(&raw)
        .await
        .unwrap();
        raw.close().await;

        let outcome = rebind_combo(
            rig.reconciler,
            Arc::clone(&backend),
            "F1".to_owned(),
            "F2".to_owned(),
        )
        .await;

        assert!(outcome.is_err());
        assert_eq!(stored_combos(&repo.list_all().await.unwrap()), before);
        assert_eq!(repo.actions_using(press).await.unwrap(), [held]);
        assert_eq!(
            repo.actions_using(displaced).await.unwrap(),
            [displaced_action]
        );
    }

    #[tokio::test]
    async fn keeps_binding_when_target_is_same_combo_spelled_differently() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Push to talk").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("Ctrl+F1")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(action, press).await.unwrap();
        let rig = reconciled(&backend).await;

        rebind_combo(
            rig.reconciler,
            Arc::clone(&backend),
            "ctrl+f1".to_owned(),
            "Ctrl+F1".to_owned(),
        )
        .await
        .unwrap();

        let kept = repo.get(press).await.unwrap();
        assert_eq!(kept.as_ref().and_then(stored_combo), Some("Ctrl+F1"));
        assert_eq!(repo.actions_using(press).await.unwrap(), [action]);
    }

    #[tokio::test]
    async fn changes_nothing_when_combo_unchanged() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let rig = reconciled(&backend).await;
        let before = rig.recorder.calls();

        rebind_combo(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F1".to_owned(),
            "F1".to_owned(),
        )
        .await
        .unwrap();

        assert_eq!(rig.recorder.calls(), before);
        let kept = backend.trigger_instance_repo().get(press).await.unwrap();
        assert!(kept.is_some(), "rebinding onto itself dropped the binding");
    }

    #[tokio::test]
    async fn keeps_combo_bound_to_clip() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        seed_clip_on(&backend, "F1").await;
        let rig = reconciled(&backend).await;

        rebind_combo(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F1".to_owned(),
            "F2".to_owned(),
        )
        .await
        .unwrap();

        assert_eq!(rig.registered(), ["F1", "F2"]);
    }
}

mod do_bind {
    use super::*;

    #[tokio::test]
    async fn registers_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Scene swap").await;
        let rig = reconciled(&backend).await;

        do_bind(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F3".to_owned(),
            HotkeyEdge::Press,
            action,
        )
        .await
        .unwrap();

        assert_eq!(rig.registered(), ["F3"]);
    }

    #[tokio::test]
    async fn stores_binding() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Scene swap").await;
        let rig = reconciled(&backend).await;

        do_bind(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F3".to_owned(),
            HotkeyEdge::Press,
            action,
        )
        .await
        .unwrap();

        let stored = backend.trigger_instance_repo().list_all().await.unwrap();
        assert_eq!(
            stored_combos(&stored),
            [(
                event_kinds::GLOBAL_PRESSED.to_owned(),
                Some("F3".to_owned())
            )]
        );
    }

    #[tokio::test]
    async fn hand_typed_spelling_replaces_canonical_binding() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let first = seed_action(&backend, "Scene swap").await;
        let second = seed_action(&backend, "Mute mic").await;
        let rig = reconciled(&backend).await;

        for (spelling, action) in [("Ctrl+F3", first), (" ctrl + f3 ", second)] {
            do_bind(
                Arc::clone(&rig.reconciler),
                Arc::clone(&backend),
                spelling.to_owned(),
                HotkeyEdge::Press,
                action,
            )
            .await
            .unwrap();
        }

        let stored = backend.trigger_instance_repo().list_all().await.unwrap();
        let [instance] = stored.as_slice() else {
            panic!("the second spelling left {} instances", stored.len());
        };
        assert_eq!(
            backend
                .trigger_instance_repo()
                .actions_using(instance.id)
                .await
                .unwrap(),
            [second]
        );
    }

    #[tokio::test]
    async fn writes_nothing_when_combo_unparseable() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Scene swap").await;
        let rig = reconciled(&backend).await;

        let bound = do_bind(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "Ctrl+XYZ".to_owned(),
            HotkeyEdge::Press,
            action,
        )
        .await;

        assert!(bound.is_err(), "{bound:?}");
        let stored = backend.trigger_instance_repo().list_all().await.unwrap();
        assert!(stored.is_empty(), "{stored:?}");
        assert!(rig.registered().is_empty());
    }

    #[tokio::test]
    async fn keeps_old_binding_when_link_fails() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let reconciled = reconciled(&backend).await;
        let action = seed_action(&backend, "Play sound").await;
        do_bind(
            Arc::clone(&reconciled.reconciler),
            Arc::clone(&backend),
            "Ctrl+F1".to_owned(),
            HotkeyEdge::Press,
            action,
        )
        .await
        .unwrap();
        let repo = backend.trigger_instance_repo();
        let bound = repo.list_for_action(action).await.unwrap();

        let failed = do_bind(
            Arc::clone(&reconciled.reconciler),
            Arc::clone(&backend),
            "Ctrl+F1".to_owned(),
            HotkeyEdge::Press,
            ActionId::new(),
        )
        .await;

        assert!(failed.is_err());
        assert_eq!(repo.list_for_action(action).await.unwrap(), bound);
        assert_eq!(reconciled.registered(), ["Ctrl+F1"]);
    }

    #[tokio::test]
    async fn stores_nothing_when_os_refuses_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Scene swap").await;
        let rig = reconciled(&backend).await;
        rig.recorder
            .fail_next_register(&HotkeyCombo::parse("F3").unwrap());

        let outcome = do_bind(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F3".to_owned(),
            HotkeyEdge::Press,
            action,
        )
        .await;

        assert!(outcome.is_err());
        let stored = backend.trigger_instance_repo().list_all().await.unwrap();
        assert!(stored.is_empty(), "stored {stored:?}");
    }
}

mod canonical_row {
    use super::*;

    #[rstest]
    #[case::do_bind(HandTypedPath::DoBind, &["Ctrl+F3"])]
    #[case::rebind(HandTypedPath::Rebind, &["Alt+F4"])]
    #[case::update(HandTypedPath::Update, &["Shift+F5"])]
    #[case::delete(HandTypedPath::Delete, &[])]
    #[tokio::test]
    async fn stays_single(#[case] path: HandTypedPath, #[case] expected: &[&str]) {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Scene swap").await;
        let rig = reconciled(&backend).await;

        path.apply(&backend, &rig, action).await;

        assert_eq!(
            (rig.registered(), stored_press_combos(&backend).await),
            (to_strings(expected), to_strings(expected))
        );
    }
}

mod delete {
    use super::*;

    #[tokio::test]
    async fn releases_unshared_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F5")).await;
        seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F5")).await;
        let rig = reconciled(&backend).await;

        delete_binding(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F5".to_owned(),
        )
        .await
        .unwrap();

        assert!(rig.registered().is_empty());
    }

    #[tokio::test]
    async fn keeps_combo_bound_to_clip() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F5")).await;
        seed_clip_on(&backend, "F5").await;
        let rig = reconciled(&backend).await;

        delete_binding(
            Arc::clone(&rig.reconciler),
            Arc::clone(&backend),
            "F5".to_owned(),
        )
        .await
        .unwrap();

        assert_eq!(rig.registered(), ["F5"]);
    }
}

mod update {
    use super::*;

    #[tokio::test]
    async fn applies_combo_edge_action_as_one_write() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let old_action = seed_action(&backend, "Old").await;
        let new_action = seed_action(&backend, "New").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(old_action, instance).await.unwrap();
        let rig = reconciled(&backend).await;

        apply_update(
            &backend,
            &rig,
            update_to(instance, "F2", HotkeyEdge::Release, new_action),
        )
        .await
        .unwrap();

        let stored = repo.get(instance).await.unwrap().unwrap();
        assert_eq!(
            (
                stored.kind_id.as_str(),
                stored_combo(&stored),
                stored.name.as_str()
            ),
            (event_kinds::GLOBAL_RELEASED, Some("F2"), "F2")
        );
        assert_eq!(repo.actions_using(instance).await.unwrap(), [new_action]);
        assert_eq!(rig.registered(), ["F2"]);
    }

    #[tokio::test]
    async fn adds_combo_to_binding_without_one() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, None).await;
        let rig = reconciled(&backend).await;

        apply_update(
            &backend,
            &rig,
            update_to(instance, "F2", HotkeyEdge::Press, action),
        )
        .await
        .unwrap();

        assert_eq!(
            stored_kind_and_combo(&backend, instance).await,
            pressed_on("F2")
        );
        assert_eq!(rig.registered(), ["F2"]);
    }

    #[tokio::test]
    async fn keeps_link_order_when_action_unchanged() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(action, instance).await.unwrap();
        let sibling = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F2")).await;
        repo.link_action(action, sibling).await.unwrap();
        let rig = reconciled(&backend).await;

        apply_update(
            &backend,
            &rig,
            update_to(instance, "F3", HotkeyEdge::Press, action),
        )
        .await
        .unwrap();

        let order: Vec<TriggerInstanceId> = repo
            .list_for_action(action)
            .await
            .unwrap()
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(order, [instance, sibling]);
    }

    #[tokio::test]
    async fn appends_link_after_existing_triggers_of_new_action() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let repo = backend.trigger_instance_repo();
        let existing = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F2")).await;
        repo.link_action(action, existing).await.unwrap();
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let rig = reconciled(&backend).await;

        apply_update(
            &backend,
            &rig,
            update_to(instance, "F1", HotkeyEdge::Press, action),
        )
        .await
        .unwrap();

        let last = repo
            .list_for_action(action)
            .await
            .unwrap()
            .pop()
            .map(|i| i.id);
        assert_eq!(last, Some(instance));
    }

    #[tokio::test]
    async fn moves_partner_half_with_its_link() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let press_action = seed_action(&backend, "Down").await;
        let release_action = seed_action(&backend, "Up").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let release = seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F1")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(press_action, press).await.unwrap();
        repo.link_action(release_action, release).await.unwrap();
        let rig = reconciled(&backend).await;

        apply_update(
            &backend,
            &rig,
            update_to(press, "F2", HotkeyEdge::Press, press_action),
        )
        .await
        .unwrap();

        assert_eq!(
            stored_kind_and_combo(&backend, release).await,
            Some((
                event_kinds::GLOBAL_RELEASED.to_owned(),
                Some("F2".to_owned())
            ))
        );
        assert_eq!(repo.actions_using(release).await.unwrap(), [release_action]);
        assert_eq!(rig.registered(), ["F2"]);
    }

    #[rstest]
    #[case::same_combo("F1")]
    #[case::other_combo("F2")]
    #[tokio::test]
    async fn refuses_taken_edge(#[case] target: &str) {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F1")).await;
        let rig = reconciled(&backend).await;

        let refused = apply_update(
            &backend,
            &rig,
            update_to(press, target, HotkeyEdge::Release, action),
        )
        .await;

        assert!(refused.is_err());
        assert_eq!(
            stored_kind_and_combo(&backend, press).await,
            pressed_on("F1")
        );
        assert_eq!(rig.registered(), ["F1"]);
    }

    #[tokio::test]
    async fn allows_edge_taken_only_on_other_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let other = seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F2")).await;
        let rig = reconciled(&backend).await;

        apply_update(
            &backend,
            &rig,
            update_to(press, "F1", HotkeyEdge::Release, action),
        )
        .await
        .unwrap();

        assert_eq!(
            stored_kind_and_combo(&backend, press).await,
            Some((
                event_kinds::GLOBAL_RELEASED.to_owned(),
                Some("F1".to_owned())
            ))
        );
        assert_eq!(
            stored_kind_and_combo(&backend, other).await,
            Some((
                event_kinds::GLOBAL_RELEASED.to_owned(),
                Some("F2".to_owned())
            ))
        );
    }

    #[tokio::test]
    async fn touches_nothing_when_instance_missing() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let rig = reconciled(&backend).await;

        let result = apply_update(
            &backend,
            &rig,
            update_to(TriggerInstanceId::new(), "F2", HotkeyEdge::Press, action),
        )
        .await;

        assert!(result.is_err());
        assert!(rig.recorder.calls().is_empty());
    }

    #[tokio::test]
    async fn touches_nothing_when_combo_unparseable() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let rig = reconciled(&backend).await;

        let result = apply_update(
            &backend,
            &rig,
            update_to(instance, "Ctrl+XYZ", HotkeyEdge::Press, action),
        )
        .await;

        assert!(result.is_err());
        assert_eq!(
            stored_kind_and_combo(&backend, instance).await,
            pressed_on("F1")
        );
        assert_eq!(rig.registered(), ["F1"]);
    }

    #[tokio::test]
    async fn keeps_old_binding_when_os_refuses_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let old_action = seed_action(&backend, "Old").await;
        let new_action = seed_action(&backend, "New").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(old_action, instance).await.unwrap();
        let rig = reconciled(&backend).await;
        rig.recorder
            .fail_next_register(&HotkeyCombo::parse("F2").unwrap());

        let result = apply_update(
            &backend,
            &rig,
            update_to(instance, "F2", HotkeyEdge::Release, new_action),
        )
        .await;

        assert!(result.is_err());
        assert_eq!(
            stored_kind_and_combo(&backend, instance).await,
            pressed_on("F1")
        );
        assert_eq!(repo.actions_using(instance).await.unwrap(), [old_action]);
        assert_eq!(rig.registered(), ["F1"]);
    }

    #[tokio::test]
    async fn rolls_back_when_write_fails() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let old_action = seed_action(&backend, "Old").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let displaced = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F2")).await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(old_action, instance).await.unwrap();
        let rig = reconciled(&backend).await;
        let action_without_a_row = ActionId::new();

        let result = apply_update(
            &backend,
            &rig,
            update_to(instance, "F2", HotkeyEdge::Press, action_without_a_row),
        )
        .await;

        assert!(result.is_err());
        assert_eq!(
            (
                stored_kind_and_combo(&backend, instance).await,
                stored_kind_and_combo(&backend, displaced).await,
                repo.actions_using(instance).await.unwrap(),
            ),
            (pressed_on("F1"), pressed_on("F2"), vec![old_action])
        );
    }

    #[tokio::test]
    async fn keeps_displaced_combo_when_write_fails() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let old_action = seed_action(&backend, "Old").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let _displaced = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F2")).await;
        backend
            .trigger_instance_repo()
            .link_action(old_action, instance)
            .await
            .unwrap();
        let rig = reconciled(&backend).await;
        let action_without_a_row = ActionId::new();

        let result = apply_update(
            &backend,
            &rig,
            update_to(instance, "F2", HotkeyEdge::Press, action_without_a_row),
        )
        .await;

        assert!(result.is_err());
        assert_eq!(rig.registered(), ["F1", "F2"]);
    }

    #[tokio::test]
    async fn releases_unshared_claim_when_write_fails() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let rig = reconciled(&backend).await;

        let result = apply_update(
            &backend,
            &rig,
            update_to(instance, "F2", HotkeyEdge::Press, ActionId::new()),
        )
        .await;

        assert!(result.is_err());
        assert_eq!(rig.registered(), ["F1"]);
    }

    #[tokio::test]
    async fn displaces_stale_rows_on_target_combo() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let stale_action = seed_action(&backend, "Stale").await;
        let instance = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let stale_press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F2")).await;
        let stale_release =
            seed_disabled_instance(&backend, event_kinds::GLOBAL_RELEASED, "F2").await;
        let repo = backend.trigger_instance_repo();
        repo.link_action(stale_action, stale_press).await.unwrap();
        let rig = reconciled(&backend).await;

        apply_update(
            &backend,
            &rig,
            update_to(instance, "F2", HotkeyEdge::Press, action),
        )
        .await
        .unwrap();

        assert!(repo.get(stale_press).await.unwrap().is_none());
        assert!(repo.get(stale_release).await.unwrap().is_none());
        assert!(repo.list_for_action(stale_action).await.unwrap().is_empty());
        assert_eq!(
            stored_kind_and_combo(&backend, instance).await,
            pressed_on("F2")
        );
        assert_eq!(rig.registered(), ["F2"]);
    }

    #[tokio::test]
    async fn changes_nothing_when_combo_unchanged() {
        let store = store().await;
        let backend = Arc::clone(&store.provider);
        let action = seed_action(&backend, "Play sound").await;
        let press = seed_instance(&backend, event_kinds::GLOBAL_PRESSED, Some("F1")).await;
        let release = seed_instance(&backend, event_kinds::GLOBAL_RELEASED, Some("F1")).await;
        let rig = reconciled(&backend).await;
        let before = rig.recorder.calls().len();

        apply_update(
            &backend,
            &rig,
            update_to(press, "F1", HotkeyEdge::Press, action),
        )
        .await
        .unwrap();

        assert!(
            backend
                .trigger_instance_repo()
                .get(release)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(rig.recorder.calls().len(), before);
    }
}
