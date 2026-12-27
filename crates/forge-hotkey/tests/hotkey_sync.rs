#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod support;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_hotkey::ClipBindingsSource as _;
use forge_hotkey::testing::{RecordedCall, RecordingBackend};
use forge_hotkey::vocabulary::event_kinds;
use forge_hotkey::{
    CLIP_COMBO_FIELD, COMBO_FIELD, HotkeyClient, HotkeyCombo, HotkeyReconciler,
    HotkeySyncedClipsRepo, HotkeySyncedTriggerRepo,
};
use forge_storage::MockSoundboardClipsRepo;
use forge_storage::{
    MediaBlobId, MockTriggerInstanceRepo, SoundboardClipsRepo, StorageError, StoredClip,
    TriggerChanges, TriggerInstanceRepo, TriggerWiring,
};
use forge_types::{ClipId, TriggerInstance, TriggerInstanceId};
use rstest::rstest;
use support::{
    Store, clip, instance, recording_client, registered, seed_action, store, stored_combo,
    with_combo,
};
use tokio::sync::Notify;

const STILL_WAITING: Duration = Duration::from_millis(50);

fn storage_down() -> StorageError {
    StorageError::Connection {
        reason: "disk gone".to_owned(),
    }
}

#[derive(Debug, Clone, Copy)]
enum TriggerWrite {
    Save,
    ApplyChanges,
    OverlayWiring,
}

#[derive(Debug, Clone, Copy)]
enum NonHotkeyWrite {
    Save,
    SetEnabled,
    Delete,
}

#[derive(Debug, Clone, Copy)]
enum ClipWrite {
    Save,
    SaveWithSource,
}

#[derive(Debug, Clone, Copy)]
enum TriggerRemoval {
    Delete,
    Archive,
}

#[derive(Debug, Clone, Copy)]
enum RefusedWrite {
    Save,
    Batch,
    SetEnabled,
    Delete,
    Archive,
    Restore,
}

#[derive(Debug, Clone, Copy)]
enum ClipUnbinding {
    Delete,
    BlankCombo,
    NoCombo,
}

struct Synced {
    store: Store,
    stored: Arc<dyn TriggerInstanceRepo>,
    stored_clips: Arc<dyn SoundboardClipsRepo>,
    repo: Arc<dyn TriggerInstanceRepo>,
    clips: Arc<dyn SoundboardClipsRepo>,
    reconciler: Arc<HotkeyReconciler>,
    client: Arc<HotkeyClient>,
    backend: Arc<RecordingBackend>,
}

async fn synced() -> Synced {
    let store = store().await;
    let stored = store.provider.trigger_instance_repo();
    let stored_clips = store.provider.soundboard_clips_repo();
    let (client, backend) = recording_client();
    let reconciler = HotkeyReconciler::new(
        Arc::clone(&client),
        Arc::clone(&stored),
        Arc::clone(&stored_clips),
    );
    let repo = HotkeySyncedTriggerRepo::wrap(Arc::clone(&stored), Arc::clone(&reconciler));
    let clips = HotkeySyncedClipsRepo::wrap(Arc::clone(&stored_clips), Arc::clone(&reconciler));
    Synced {
        store,
        stored,
        stored_clips,
        repo,
        clips,
        reconciler,
        client,
        backend,
    }
}

const NON_HOTKEY_KIND: &str = "midi.note_on";

struct ListGate {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

struct ProbeClips {
    clips: Mutex<Vec<StoredClip>>,
    unreadable: AtomicBool,
    gate: Mutex<Option<ListGate>>,
}

impl ProbeClips {
    fn holding(clips: Vec<StoredClip>, gate: Option<ListGate>) -> Arc<Self> {
        Arc::new(Self {
            clips: Mutex::new(clips),
            unreadable: AtomicBool::new(false),
            gate: Mutex::new(gate),
        })
    }

    fn add(&self, clip: StoredClip) {
        self.clips.lock().unwrap().push(clip);
    }
}

#[async_trait]
impl SoundboardClipsRepo for ProbeClips {
    async fn list(&self) -> Result<Vec<StoredClip>, StorageError> {
        if self.unreadable.load(Ordering::SeqCst) {
            return Err(storage_down());
        }
        let listed = self.clips.lock().unwrap().clone();
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.entered.notify_one();
            gate.release.notified().await;
        }
        Ok(listed)
    }

    async fn get(&self, id: ClipId) -> Result<Option<StoredClip>, StorageError> {
        Ok(self
            .clips
            .lock()
            .unwrap()
            .iter()
            .find(|clip| clip.id == id)
            .cloned())
    }

    async fn save(&self, clip: &StoredClip) -> Result<(), StorageError> {
        self.add(clip.clone());
        Ok(())
    }

    async fn delete(&self, _id: ClipId) -> Result<bool, StorageError> {
        Ok(false)
    }

    async fn save_with_source(
        &self,
        clip: &StoredClip,
        source: &forge_storage::MediaBlobId,
        media: std::sync::Arc<dyn forge_storage::MediaRepo>,
    ) -> Result<(), StorageError> {
        self.save(clip).await?;
        media
            .retain(&forge_storage::clip_source_referrer(clip.id), source)
            .await
    }

    async fn delete_with_sources(
        &self,
        id: ClipId,
        media: std::sync::Arc<dyn forge_storage::MediaRepo>,
    ) -> Result<bool, StorageError> {
        media
            .release_all(
                forge_storage::MediaReferrerKind::SoundboardClip,
                &id.to_string(),
            )
            .await?;
        self.delete(id).await
    }
}

fn triggers_listing(instances: Vec<TriggerInstance>) -> Arc<dyn TriggerInstanceRepo> {
    let mut repo = MockTriggerInstanceRepo::new();
    repo.expect_list_all()
        .returning(move || Ok(instances.clone()));
    Arc::new(repo)
}

impl Synced {
    async fn wiring(&self, combo: &str) -> TriggerWiring {
        let backend = &self.store.provider;
        let action_id = seed_action(backend, "Play sound").await;
        let action = backend.action_repo().get(action_id).await.unwrap().unwrap();
        TriggerWiring {
            action,
            instance: Some(instance(event_kinds::GLOBAL_PRESSED, Some(combo))),
        }
    }

    async fn commit_wiring(&self, wiring: &TriggerWiring) -> Result<(), StorageError> {
        self.repo.commit_overlay_wiring(wiring).await
    }

    async fn stored_blob(&self) -> MediaBlobId {
        self.store
            .provider
            .media_repo()
            .store("ding.ogg", b"OggS\x00\x02\x00\x00synced clip".to_vec())
            .await
            .unwrap()
            .id
    }

    async fn write_trigger(&self, write: TriggerWrite, combo: &str) {
        match write {
            TriggerWrite::Save => {
                self.repo
                    .save(&instance(event_kinds::GLOBAL_PRESSED, Some(combo)))
                    .await
                    .unwrap();
            }
            TriggerWrite::ApplyChanges => {
                self.repo
                    .apply_changes(&TriggerChanges {
                        saved: vec![instance(event_kinds::GLOBAL_PRESSED, Some(combo))],
                        ..TriggerChanges::default()
                    })
                    .await
                    .unwrap();
            }
            TriggerWrite::OverlayWiring => {
                let wiring = self.wiring(combo).await;
                self.commit_wiring(&wiring).await.unwrap();
            }
        }
    }

    async fn write_non_hotkey(&self, write: NonHotkeyWrite) {
        let other = instance(NON_HOTKEY_KIND, None);
        match write {
            NonHotkeyWrite::Save => {
                self.repo.save(&other).await.unwrap();
            }
            NonHotkeyWrite::SetEnabled => {
                self.stored.save(&other).await.unwrap();
                self.repo.set_enabled(other.id, false).await.unwrap();
            }
            NonHotkeyWrite::Delete => {
                self.stored.save(&other).await.unwrap();
                self.repo.delete(other.id).await.unwrap();
            }
        }
    }

    async fn write_clip(&self, write: ClipWrite, clip: &StoredClip) {
        match write {
            ClipWrite::Save => self.clips.save(clip).await.unwrap(),
            ClipWrite::SaveWithSource => {
                let blob = self.stored_blob().await;
                self.clips
                    .save_with_source(clip, &blob, self.store.provider.media_repo())
                    .await
                    .unwrap();
            }
        }
    }

    async fn unbind_clip(&self, unbinding: ClipUnbinding, bound: StoredClip) {
        match unbinding {
            ClipUnbinding::Delete => {
                self.clips.delete(bound.id).await.unwrap();
            }
            ClipUnbinding::BlankCombo => {
                let blanked = StoredClip {
                    hotkey: Some("   ".to_owned()),
                    ..bound
                };
                self.clips.save(&blanked).await.unwrap();
            }
            ClipUnbinding::NoCombo => {
                let cleared = StoredClip {
                    hotkey: None,
                    ..bound
                };
                self.clips.save(&cleared).await.unwrap();
            }
        }
    }

    fn unregister_count(&self) -> usize {
        self.backend
            .calls()
            .into_iter()
            .filter(|call| matches!(call, RecordedCall::Unregister(_)))
            .count()
    }
}

async fn refused_write(write: RefusedWrite) -> (Result<(), StorageError>, Arc<RecordingBackend>) {
    let valid = instance(event_kinds::GLOBAL_PRESSED, Some("F9"));
    let failure = storage_down;
    let mut inner = MockTriggerInstanceRepo::new();
    let listed = valid.clone();
    inner
        .expect_list_all()
        .returning(move || Ok(vec![listed.clone()]));
    inner.expect_get().returning(|_| Ok(None));
    inner.expect_save().returning(move |_| Err(failure()));
    inner.expect_delete().returning(move |_| Err(failure()));
    inner.expect_archive().returning(move |_| Err(failure()));
    inner.expect_restore().returning(move |_| Err(failure()));
    inner
        .expect_apply_changes()
        .returning(move |_| Err(failure()));
    inner
        .expect_set_enabled()
        .returning(move |_, _| Err(failure()));
    let (client, backend) = recording_client();
    let inner: Arc<dyn TriggerInstanceRepo> = Arc::new(inner);
    let reconciler = HotkeyReconciler::new(
        client,
        Arc::clone(&inner),
        Arc::new(MockSoundboardClipsRepo::new()),
    );
    let repo = HotkeySyncedTriggerRepo::wrap(inner, reconciler);
    let outcome = match write {
        RefusedWrite::Save => repo.save(&valid).await.map(|_| ()),
        RefusedWrite::Batch => {
            repo.apply_changes(&TriggerChanges {
                saved: vec![valid.clone()],
                ..TriggerChanges::default()
            })
            .await
        }
        RefusedWrite::SetEnabled => repo.set_enabled(valid.id, false).await.map(|_| ()),
        RefusedWrite::Delete => repo.delete(valid.id).await.map(|_| ()),
        RefusedWrite::Archive => repo.archive(valid.id).await.map(|_| ()),
        RefusedWrite::Restore => repo.restore(valid.id).await.map(|_| ()),
    };
    (outcome, backend)
}

fn counting_starts(synced: &Synced) -> Arc<AtomicUsize> {
    let starts = Arc::new(AtomicUsize::new(0));
    synced.reconciler.enable_engine_on_new_bindings({
        let starts = Arc::clone(&starts);
        move || {
            starts.fetch_add(1, Ordering::SeqCst);
        }
    });
    starts
}

mod synced_triggers {
    use super::*;

    #[rstest]
    #[case::save(TriggerWrite::Save)]
    #[case::apply_changes(TriggerWrite::ApplyChanges)]
    #[case::overlay_wiring(TriggerWrite::OverlayWiring)]
    #[tokio::test]
    async fn write_registers_canonical_combo(#[case] write: TriggerWrite) {
        let synced = synced().await;

        synced.write_trigger(write, "shift+ctrl+f5").await;

        assert_eq!(registered(&synced.client), ["Ctrl+Shift+F5"]);
    }

    #[rstest]
    #[case::save(NonHotkeyWrite::Save)]
    #[case::set_enabled(NonHotkeyWrite::SetEnabled)]
    #[case::delete(NonHotkeyWrite::Delete)]
    #[tokio::test]
    async fn non_hotkey_write_skips_reconcile(#[case] write: NonHotkeyWrite) {
        let synced = synced().await;
        synced
            .stored
            .save(&instance(event_kinds::GLOBAL_PRESSED, Some("F5")))
            .await
            .unwrap();

        synced.write_non_hotkey(write).await;

        assert!(registered(&synced.client).is_empty());
    }

    #[tokio::test]
    async fn hotkey_write_reconciles() {
        let synced = synced().await;
        synced
            .stored
            .save(&instance(event_kinds::GLOBAL_PRESSED, Some("F5")))
            .await
            .unwrap();

        synced.write_trigger(TriggerWrite::Save, "F6").await;

        assert_eq!(registered(&synced.client), ["F5", "F6"]);
    }

    #[tokio::test]
    async fn combo_change_moves_registration() {
        let synced = synced().await;
        let original = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&original).await.unwrap();

        synced.repo.save(&with_combo(original, "F6")).await.unwrap();

        assert_eq!(registered(&synced.client), ["F6"]);
    }

    #[rstest]
    #[case::delete(TriggerRemoval::Delete)]
    #[case::archive(TriggerRemoval::Archive)]
    #[tokio::test]
    async fn removal_releases_last_registration(#[case] removal: TriggerRemoval) {
        let synced = synced().await;
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&trigger).await.unwrap();

        let removed = match removal {
            TriggerRemoval::Delete => synced.repo.delete(trigger.id).await,
            TriggerRemoval::Archive => synced.repo.archive(trigger.id).await,
        };

        assert!(removed.unwrap());
        assert!(registered(&synced.client).is_empty());
    }

    #[tokio::test]
    async fn restore_registers_combo() {
        let synced = synced().await;
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&trigger).await.unwrap();
        synced.repo.archive(trigger.id).await.unwrap();

        synced.repo.restore(trigger.id).await.unwrap();

        assert_eq!(registered(&synced.client), ["F5"]);
    }

    #[tokio::test]
    async fn disabling_releases_registration() {
        let synced = synced().await;
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&trigger).await.unwrap();

        synced.repo.set_enabled(trigger.id, false).await.unwrap();

        assert!(registered(&synced.client).is_empty());
    }

    #[tokio::test]
    async fn re_enabling_registers_combo() {
        let synced = synced().await;
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&trigger).await.unwrap();
        synced.repo.set_enabled(trigger.id, false).await.unwrap();

        synced.repo.set_enabled(trigger.id, true).await.unwrap();

        assert_eq!(registered(&synced.client), ["F5"]);
    }

    #[rstest]
    #[case::save(RefusedWrite::Save)]
    #[case::batch(RefusedWrite::Batch)]
    #[case::set_enabled(RefusedWrite::SetEnabled)]
    #[case::delete(RefusedWrite::Delete)]
    #[case::archive(RefusedWrite::Archive)]
    #[case::restore(RefusedWrite::Restore)]
    #[tokio::test]
    async fn refused_write_leaves_client(#[case] write: RefusedWrite) {
        let (outcome, backend) = refused_write(write).await;

        assert!(outcome.is_err());
        assert!(backend.calls().is_empty());
    }

    #[rstest]
    #[case::save(false)]
    #[case::batch(true)]
    #[tokio::test]
    async fn refuses_unparseable_combo(#[case] in_batch: bool) {
        let synced = synced().await;
        let unparseable = instance(event_kinds::GLOBAL_PRESSED, Some("Ctrl+XYZ"));

        let outcome = if in_batch {
            let changes = TriggerChanges {
                saved: vec![unparseable.clone()],
                ..TriggerChanges::default()
            };
            synced.repo.apply_changes(&changes).await
        } else {
            synced.repo.save(&unparseable).await.map(|_| ())
        };

        assert!(
            matches!(outcome, Err(StorageError::ValidationFailed { ref field, .. }) if field == COMBO_FIELD),
            "got {outcome:?}"
        );
        assert!(synced.stored.get(unparseable.id).await.unwrap().is_none());
        assert!(synced.backend.calls().is_empty());
    }

    #[tokio::test]
    async fn stores_combo_os_refuses_without_registering() {
        let synced = synced().await;
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("f7"));
        synced
            .backend
            .fail_next_register(&HotkeyCombo::parse("F7").unwrap());

        let saved = synced.repo.save(&trigger).await;

        assert!(saved.is_ok(), "got {saved:?}");
        let stored = synced.stored.get(trigger.id).await.unwrap().unwrap();
        assert_eq!(stored_combo(&stored), Some("F7"));
        assert!(registered(&synced.client).is_empty());
    }

    #[tokio::test]
    async fn overlay_wiring_rolls_back_on_failure() {
        let synced = synced().await;
        let mut taken = instance(event_kinds::GLOBAL_PRESSED, Some("F6"));
        taken.user_defined = false;
        synced.stored.save(&taken).await.unwrap();
        let mut wiring = synced.wiring("F5").await;
        wiring.action.name = "Renamed by the wiring".to_owned();
        if let Some(clashing) = wiring.instance.as_mut() {
            clashing.user_defined = false;
        }

        let failed = synced.commit_wiring(&wiring).await;

        let kept = synced
            .store
            .provider
            .action_repo()
            .get(wiring.action.id)
            .await
            .unwrap()
            .unwrap();
        assert!(failed.is_err());
        assert_eq!(kept.name, "Play sound");
    }

    #[tokio::test]
    async fn set_all_enabled_releases_registrations() {
        let synced = synced().await;
        let first = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        let second = instance(event_kinds::GLOBAL_PRESSED, Some("F6"));
        synced.repo.save(&first).await.unwrap();
        synced.repo.save(&second).await.unwrap();

        synced
            .repo
            .set_all_enabled(&[first.id, second.id], false)
            .await
            .unwrap();

        assert!(registered(&synced.client).is_empty());
    }

    #[tokio::test]
    async fn set_all_enabled_keeps_registrations_when_id_unknown() {
        let synced = synced().await;
        let known = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&known).await.unwrap();

        let failed = synced
            .repo
            .set_all_enabled(&[known.id, TriggerInstanceId::new()], false)
            .await;

        assert!(failed.is_err());
        assert_eq!(registered(&synced.client), ["F5"]);
    }
}

mod hold {
    use super::*;

    #[tokio::test]
    async fn deleting_one_half_keeps_registration() {
        let synced = synced().await;
        let press = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&press).await.unwrap();
        synced
            .repo
            .save(&instance(event_kinds::GLOBAL_RELEASED, Some("f5")))
            .await
            .unwrap();

        synced.repo.delete(press.id).await.unwrap();

        assert_eq!(synced.unregister_count(), 0);
        assert_eq!(registered(&synced.client), ["F5"]);
    }

    #[tokio::test]
    async fn disabling_one_half_keeps_grab() {
        let synced = synced().await;
        let press = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&press).await.unwrap();
        synced
            .repo
            .save(&instance(event_kinds::GLOBAL_RELEASED, Some("F5")))
            .await
            .unwrap();

        synced.repo.set_enabled(press.id, false).await.unwrap();

        assert_eq!(registered(&synced.client), ["F5"]);
    }

    #[tokio::test]
    async fn disabling_both_halves_unregisters_once() {
        let synced = synced().await;
        let press = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        let release = instance(event_kinds::GLOBAL_RELEASED, Some("F5"));
        synced.repo.save(&press).await.unwrap();
        synced.repo.save(&release).await.unwrap();

        synced.repo.set_enabled(press.id, false).await.unwrap();
        synced.repo.set_enabled(release.id, false).await.unwrap();

        assert_eq!(synced.unregister_count(), 1);
        assert!(registered(&synced.client).is_empty());
    }
}

mod union {
    use super::*;

    #[tokio::test]
    async fn disabling_trigger_keeps_clip_combo() {
        let synced = synced().await;
        synced.clips.save(&clip(Some("F5"))).await.unwrap();
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&trigger).await.unwrap();

        synced.repo.set_enabled(trigger.id, false).await.unwrap();

        assert_eq!(registered(&synced.client), ["F5"]);
    }

    #[tokio::test]
    async fn trigger_write_keeps_clip_combos() {
        let synced = synced().await;
        synced.clips.save(&clip(Some("F9"))).await.unwrap();
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.repo.save(&trigger).await.unwrap();

        synced.repo.delete(trigger.id).await.unwrap();

        assert_eq!(registered(&synced.client), ["F9"]);
    }

    #[tokio::test]
    async fn clip_write_keeps_trigger_combos() {
        let synced = synced().await;
        synced
            .repo
            .save(&instance(event_kinds::GLOBAL_PRESSED, Some("F5")))
            .await
            .unwrap();
        let bound = clip(Some("F9"));
        synced.clips.save(&bound).await.unwrap();

        synced.clips.delete(bound.id).await.unwrap();

        assert_eq!(registered(&synced.client), ["F5"]);
    }

    #[tokio::test]
    async fn reconcile_registers_combo_union() {
        let synced = synced().await;
        synced
            .stored
            .save(&instance(event_kinds::GLOBAL_PRESSED, Some("F5")))
            .await
            .unwrap();
        for combo in ["f5", "shift+f6"] {
            synced.stored_clips.save(&clip(Some(combo))).await.unwrap();
        }

        synced.reconciler.reconcile().await;

        assert_eq!(registered(&synced.client), ["F5", "Shift+F6"]);
    }

    #[tokio::test]
    async fn keeps_clip_combos_when_clip_table_unreadable() {
        let probe = ProbeClips::holding(vec![clip(Some("F9"))], None);
        let (client, _backend) = recording_client();
        let reconciler = HotkeyReconciler::new(
            Arc::clone(&client),
            triggers_listing(Vec::new()),
            Arc::clone(&probe) as Arc<dyn SoundboardClipsRepo>,
        );
        reconciler.reconcile().await;
        probe.unreadable.store(true, Ordering::SeqCst);

        reconciler.reconcile().await;

        assert_eq!(registered(&client), ["F9"]);
    }
}

mod refused_on_enable {
    use super::*;

    #[tokio::test]
    async fn next_reconcile_registers_combo() {
        let synced = synced().await;
        let combo = HotkeyCombo::parse("F7").unwrap();
        synced
            .repo
            .save(&instance(event_kinds::GLOBAL_PRESSED, Some("F7")))
            .await
            .unwrap();
        synced.client.disable().await.unwrap();
        synced.backend.fail_next_register(&combo);
        let failures = synced.client.enable().await.unwrap();
        assert_eq!(failures.len(), 1);
        assert!(registered(&synced.client).is_empty());

        synced.reconciler.reconcile().await;

        assert_eq!(registered(&synced.client), ["F7"]);
    }

    #[tokio::test]
    async fn skips_combo_of_deleted_trigger() {
        let synced = synced().await;
        let combo = HotkeyCombo::parse("F7").unwrap();
        let trigger = instance(event_kinds::GLOBAL_PRESSED, Some("F7"));
        synced.repo.save(&trigger).await.unwrap();
        synced.client.disable().await.unwrap();
        synced.backend.fail_next_register(&combo);
        synced.client.enable().await.unwrap();

        synced.repo.delete(trigger.id).await.unwrap();
        synced.client.enable().await.unwrap();

        assert!(registered(&synced.client).is_empty());
    }
}

mod refused_register {
    use super::*;

    #[tokio::test]
    async fn next_trigger_write_registers_combo() {
        let synced = synced().await;
        synced
            .backend
            .fail_next_register(&HotkeyCombo::parse("F7").unwrap());
        synced.write_trigger(TriggerWrite::Save, "F7").await;

        synced.write_trigger(TriggerWrite::Save, "F8").await;

        assert_eq!(registered(&synced.client), ["F7", "F8"]);
    }
}

mod synced_clips {
    use super::*;

    #[rstest]
    #[case::save(ClipWrite::Save)]
    #[case::save_with_source(ClipWrite::SaveWithSource)]
    #[tokio::test]
    async fn write_registers_canonical_combo(#[case] write: ClipWrite) {
        let synced = synced().await;

        synced.write_clip(write, &clip(Some("shift+ctrl+f9"))).await;

        assert_eq!(registered(&synced.client), ["Ctrl+Shift+F9"]);
    }

    #[tokio::test]
    async fn combo_change_moves_registration() {
        let synced = synced().await;
        let original = clip(Some("F9"));
        synced.clips.save(&original).await.unwrap();

        let moved = StoredClip {
            hotkey: Some("F10".to_owned()),
            ..original
        };
        synced.clips.save(&moved).await.unwrap();

        assert_eq!(registered(&synced.client), ["F10"]);
    }

    #[rstest]
    #[case::delete(ClipUnbinding::Delete)]
    #[case::blank_combo(ClipUnbinding::BlankCombo)]
    #[case::no_combo(ClipUnbinding::NoCombo)]
    #[tokio::test]
    async fn unbinding_releases_registration(#[case] unbinding: ClipUnbinding) {
        let synced = synced().await;
        let bound = clip(Some("F9"));
        synced.clips.save(&bound).await.unwrap();

        synced.unbind_clip(unbinding, bound).await;

        assert!(registered(&synced.client).is_empty());
    }

    #[rstest]
    #[case::canonical(Some("shift+ctrl+f5"), Some("Ctrl+Shift+F5"))]
    #[case::trimmed(Some(" F5 "), Some("F5"))]
    #[case::empty_none(Some(""), None)]
    #[case::blank_none(Some("   "), None)]
    #[case::none(None, None)]
    #[tokio::test]
    async fn stores_combo(#[case] typed: Option<&str>, #[case] expected: Option<&str>) {
        let synced = synced().await;
        let saved = clip(typed);

        synced.clips.save(&saved).await.unwrap();

        let stored = synced.stored_clips.get(saved.id).await.unwrap().unwrap();
        assert_eq!(stored.hotkey.as_deref(), expected);
    }

    #[tokio::test]
    async fn refuses_unparseable_combo() {
        let synced = synced().await;
        let refused = clip(Some("Ctrl+XYZ"));

        let outcome = synced.clips.save(&refused).await;

        assert!(
            matches!(outcome, Err(StorageError::ValidationFailed { ref field, .. }) if field == CLIP_COMBO_FIELD),
            "got {outcome:?}"
        );
        assert!(synced.stored_clips.get(refused.id).await.unwrap().is_none());
        assert!(synced.backend.calls().is_empty());
    }

    #[tokio::test]
    async fn write_publishes_clip_snapshot() {
        let synced = synced().await;
        let snapshot = synced.reconciler.clip_bindings();
        let bound = clip(Some("f9"));

        synced.clips.save(&bound).await.unwrap();

        assert_eq!(snapshot.current().get("F9"), Some(&vec![bound.id]));
    }

    #[tokio::test]
    async fn save_with_source_rolls_back_on_missing_blob() {
        let synced = synced().await;
        let clip = clip(Some("F5"));
        let unknown = MediaBlobId::from_stored(format!("sha256-{}", "ab".repeat(32))).unwrap();

        let failed = synced
            .clips
            .save_with_source(&clip, &unknown, synced.store.provider.media_repo())
            .await;

        assert!(failed.is_err());
        assert_eq!(synced.stored_clips.get(clip.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn delete_with_sources_delegates_once() {
        let id = ClipId::new();
        let mut inner = MockSoundboardClipsRepo::new();
        inner
            .expect_delete_with_sources()
            .times(1)
            .returning(|_, _| Ok(true));
        let store = store().await;
        let (client, _backend) = recording_client();
        let reconciler = HotkeyReconciler::new(
            client,
            store.provider.trigger_instance_repo(),
            store.provider.soundboard_clips_repo(),
        );
        let wrapped = HotkeySyncedClipsRepo::wrap(Arc::new(inner), reconciler);

        let deleted = wrapped
            .delete_with_sources(id, store.provider.media_repo())
            .await
            .unwrap();

        assert!(deleted);
    }

    #[tokio::test]
    async fn delete_with_sources_releases_combo() {
        let synced = synced().await;
        let clip = clip(Some("F5"));
        synced.write_clip(ClipWrite::SaveWithSource, &clip).await;

        synced
            .clips
            .delete_with_sources(clip.id, synced.store.provider.media_repo())
            .await
            .unwrap();

        assert!(registered(&synced.client).is_empty());
    }
}

mod reconcile {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_for_run_in_flight() {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let probe = ProbeClips::holding(
            Vec::new(),
            Some(ListGate {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
            }),
        );
        let (client, _backend) = recording_client();
        let reconciler = HotkeyReconciler::new(
            Arc::clone(&client),
            triggers_listing(vec![instance(event_kinds::GLOBAL_PRESSED, Some("F5"))]),
            Arc::clone(&probe) as Arc<dyn SoundboardClipsRepo>,
        );
        let stale = tokio::spawn({
            let reconciler = Arc::clone(&reconciler);
            async move { reconciler.reconcile().await }
        });
        entered.notified().await;
        probe.add(clip(Some("F9")));

        let mut fresh = tokio::spawn({
            let reconciler = Arc::clone(&reconciler);
            async move { reconciler.reconcile().await }
        });
        let overtook = tokio::time::timeout(STILL_WAITING, &mut fresh)
            .await
            .is_ok();
        release.notify_one();
        stale.await.unwrap();
        if !overtook {
            fresh.await.unwrap();
        }

        assert!(!overtook);
        assert_eq!(registered(&client), ["F5", "F9"]);
    }
}

mod engine_auto_enable {
    use super::*;

    #[tokio::test]
    async fn skipped_for_boot_bindings() {
        let synced = synced().await;
        let starts = counting_starts(&synced);
        synced
            .stored
            .save(&instance(event_kinds::GLOBAL_PRESSED, Some("F5")))
            .await
            .unwrap();

        synced.reconciler.reconcile().await;
        synced.reconciler.reconcile().await;

        assert_eq!(starts.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn fires_for_new_binding() {
        let synced = synced().await;
        let starts = counting_starts(&synced);
        synced
            .stored
            .save(&instance(event_kinds::GLOBAL_PRESSED, Some("F5")))
            .await
            .unwrap();
        synced.reconciler.reconcile().await;

        synced.write_trigger(TriggerWrite::Save, "F6").await;

        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn skipped_when_binding_re_enabled() {
        let synced = synced().await;
        let starts = counting_starts(&synced);
        let binding = instance(event_kinds::GLOBAL_PRESSED, Some("F5"));
        synced.stored.save(&binding).await.unwrap();
        synced.reconciler.reconcile().await;

        synced.repo.set_enabled(binding.id, false).await.unwrap();
        synced.repo.set_enabled(binding.id, true).await.unwrap();

        assert_eq!(starts.load(Ordering::SeqCst), 0);
    }
}
