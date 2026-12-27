#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixture helpers fail the calling test"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_binding_capture::{ComboHolder, release_holder};
use forge_hotkey::vocabulary::event_kinds;
use forge_hotkey::{COMBO_FIELD, HotkeyReconciler};
use forge_storage::{DataProvider, StoredClip};
use forge_types::{
    ClipId, PermissionRung, PlatformScope, TriggerInstance, TriggerInstanceId, Variant,
};

use forge_host::test_support::sandboxed_provider;
use forge_storage::test_support::stored_clip;

struct Rig {
    backend: Arc<dyn DataProvider>,
    reconciler: Arc<HotkeyReconciler>,
    _sandbox: tempfile::TempDir,
}

impl Rig {
    async fn start() -> Self {
        let (backend, sandbox) = sandboxed_provider().await.into_parts();
        let (client, _recorder) = forge_hotkey::testing::test_client(
            forge_hotkey::HotkeyConfig::default(),
            Arc::new(forge_events::test_support::NullPublisher),
        );
        let reconciler = HotkeyReconciler::new(
            client,
            backend.trigger_instance_repo(),
            backend.soundboard_clips_repo(),
        );
        Self {
            backend,
            reconciler,
            _sandbox: sandbox,
        }
    }

    async fn seed_clip(&self, name: &str, combo: &str) -> StoredClip {
        let clip = stored_clip(name, Some(combo));
        self.backend
            .soundboard_clips_repo()
            .save(&clip)
            .await
            .unwrap();
        clip
    }

    async fn seed_trigger(&self, combo: &str) {
        let instance = TriggerInstance {
            id: TriggerInstanceId::new(),
            kind_id: event_kinds::GLOBAL_PRESSED.to_owned(),
            name: combo.to_owned(),
            overrides: BTreeMap::from([(
                COMBO_FIELD.to_owned(),
                Variant::String(combo.to_owned()),
            )]),
            enabled: true,
            user_defined: true,
            platform_scope: PlatformScope::default(),
            cooldown_secs: 0,
            cooldown_global: true,
            permission_rung: PermissionRung::Everyone,
        };
        self.backend
            .trigger_instance_repo()
            .save(&instance)
            .await
            .unwrap();
    }

    async fn release(&self, holder: ComboHolder, combo: &str) {
        release_holder(
            holder,
            combo.to_owned(),
            Arc::clone(&self.reconciler),
            Arc::clone(&self.backend),
        )
        .await
        .unwrap();
    }

    async fn clip_hotkey(&self, id: ClipId) -> Option<String> {
        self.backend
            .soundboard_clips_repo()
            .get(id)
            .await
            .unwrap()
            .expect("the clip survives")
            .hotkey
    }

    fn registered(&self) -> Vec<String> {
        let mut combos: Vec<String> = self
            .reconciler
            .client()
            .registered_combos()
            .into_iter()
            .map(|(_, combo)| combo.as_str().to_owned())
            .collect();
        combos.sort();
        combos
    }
}

mod release_holder {
    use super::*;

    #[tokio::test]
    async fn clip_holder_unbinds_only_that_clip() {
        let rig = Rig::start().await;
        let held = rig.seed_clip("airhorn", "F9").await;
        let other = rig.seed_clip("bell", "F10").await;
        rig.reconciler.reconcile().await;

        rig.release(
            ComboHolder::Clip {
                id: held.id,
                name: held.name.clone(),
            },
            "F9",
        )
        .await;

        assert_eq!(
            (
                rig.clip_hotkey(held.id).await,
                rig.clip_hotkey(other.id).await,
                rig.registered(),
            ),
            (None, Some("F10".to_owned()), vec!["F10".to_owned()])
        );
    }

    #[tokio::test]
    async fn trigger_holder_leaves_clip_on_same_key_live() {
        let rig = Rig::start().await;
        rig.seed_trigger("F9").await;
        let clip = rig.seed_clip("airhorn", "F9").await;
        rig.reconciler.reconcile().await;

        rig.release(ComboHolder::Action(Some("Scene".to_owned())), "F9")
            .await;

        let triggers = rig
            .backend
            .trigger_instance_repo()
            .list_all()
            .await
            .unwrap();
        assert_eq!(
            (
                triggers.len(),
                rig.clip_hotkey(clip.id).await,
                rig.registered()
            ),
            (0, Some("F9".to_owned()), vec!["F9".to_owned()])
        );
    }
}
