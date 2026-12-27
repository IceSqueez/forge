use std::collections::HashSet;
use std::sync::Arc;

use forge_hotkey::HotkeyCombo;
use forge_storage::{DataProvider, StoredClip};
use forge_types::ClipId;

use forge_binding_capture::{Claimant, ComboHolder, ComboHolders, clip_keys};
use forge_hotkey::HotkeyReconciler;
use forge_hotkey::{BindingRow, HotkeyError, load_bindings, registered_combos};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PadKey {
    Live,
    NotLive,
    EngineUnavailable,
    Shared(ComboHolder),
}

impl PadKey {
    pub(crate) fn is_warning(&self) -> bool {
        *self != PadKey::Live
    }
}

fn pad_key(
    available: bool,
    live: &HashSet<String>,
    holders: &ComboHolders,
    clip_id: ClipId,
    combo: &str,
) -> PadKey {
    if !available {
        return PadKey::EngineUnavailable;
    }
    if !live.contains(combo) {
        return PadKey::NotLive;
    }
    match holders.holder_of(combo, Claimant::Clip(Some(clip_id))) {
        Some(holder) => PadKey::Shared(holder),
        None => PadKey::Live,
    }
}

pub(crate) fn canonical_combo(raw: &str) -> String {
    HotkeyCombo::parse(raw)
        .map(|parsed| parsed.as_str().to_owned())
        .unwrap_or_else(|_| raw.to_owned())
}

pub struct ClipKeyState {
    reconciler: Option<Arc<HotkeyReconciler>>,
    backend: Arc<dyn DataProvider>,
    live: HashSet<String>,
    holders: ComboHolders,
}

impl ClipKeyState {
    pub fn new(reconciler: Option<Arc<HotkeyReconciler>>, backend: Arc<dyn DataProvider>) -> Self {
        let mut state = Self {
            reconciler,
            backend,
            live: HashSet::new(),
            holders: ComboHolders::default(),
        };
        state.refresh_live();
        state
    }

    pub(crate) fn available(&self) -> bool {
        self.reconciler.is_some()
    }

    pub(crate) fn reconciler(&self) -> Option<&Arc<HotkeyReconciler>> {
        self.reconciler.as_ref()
    }

    pub(crate) fn backend(&self) -> &Arc<dyn DataProvider> {
        &self.backend
    }

    pub(crate) fn holders(&self) -> ComboHolders {
        self.holders.clone()
    }

    pub(crate) fn refresh_live(&mut self) {
        self.live = match &self.reconciler {
            Some(reconciler) => registered_combos(reconciler.client())
                .into_iter()
                .map(|(_, combo)| combo)
                .collect(),
            None => HashSet::new(),
        };
    }

    pub(crate) fn set_clips(&mut self, clips: &[StoredClip]) {
        self.holders.clips = clip_keys(clips);
    }

    pub(crate) fn set_rows(&mut self, rows: Vec<BindingRow>) {
        self.holders.rows = Arc::new(rows);
    }

    pub(crate) fn pad_key(&self, clip_id: ClipId, combo: &str) -> PadKey {
        pad_key(
            self.available(),
            &self.live,
            &self.holders,
            clip_id,
            &canonical_combo(combo),
        )
    }

    pub(crate) fn load_rows(
        &self,
    ) -> Option<impl Future<Output = Result<Vec<BindingRow>, HotkeyError>> + Send + 'static> {
        let reconciler = self.reconciler.as_ref()?;
        let registered = registered_combos(reconciler.client());
        Some(load_bindings(Arc::clone(&self.backend), registered))
    }
}

#[cfg(test)]
mod tests {
    use forge_hotkey::HotkeyCombo;
    use forge_types::{ActionId, TriggerInstanceId};

    use super::*;
    use crate::test_support::sandboxed_provider;
    use forge_binding_capture::ClipKey;
    use forge_hotkey::BindingHalf;

    fn live(combos: &[&str]) -> HashSet<String> {
        combos.iter().map(|combo| (*combo).to_owned()).collect()
    }

    fn trigger_on(combo: &str) -> BindingRow {
        let press = TriggerInstanceId::new();
        BindingRow {
            key: press,
            combo: combo.to_owned(),
            registered: true,
            press: Some(BindingHalf {
                instance_id: press,
                enabled: true,
                action: Some((ActionId::new(), "Scene".to_owned())),
            }),
            release: None,
        }
    }

    fn clip_on(id: ClipId, combo: &str) -> ClipKey {
        ClipKey {
            id,
            name: "airhorn".to_owned(),
            combo: combo.to_owned(),
        }
    }

    type Holders = fn(ClipId, ClipId) -> ComboHolders;
    type Expected = fn(ClipId) -> PadKey;

    fn shared_with_trigger(this: ClipId, _other: ClipId) -> ComboHolders {
        ComboHolders {
            rows: Arc::new(vec![trigger_on("F9")]),
            clips: vec![clip_on(this, "F9")],
        }
    }

    fn shared_with_clip(this: ClipId, other: ClipId) -> ComboHolders {
        ComboHolders {
            rows: Arc::new(Vec::new()),
            clips: vec![clip_on(this, "F9"), clip_on(other, "F9")],
        }
    }

    fn held_alone(this: ClipId, _other: ClipId) -> ComboHolders {
        ComboHolders {
            rows: Arc::new(Vec::new()),
            clips: vec![clip_on(this, "F9")],
        }
    }

    mod pad_key {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::engine_unavailable_outranks_missing_registration(
            false,
            &[],
            shared_with_trigger as Holders,
            (|_| PadKey::EngineUnavailable) as Expected,
        )]
        #[case::missing_registration_outranks_sharing(
            true,
            &["F10"],
            shared_with_trigger as Holders,
            (|_| PadKey::NotLive) as Expected,
        )]
        #[case::shared_with_trigger(
            true,
            &["F9"],
            shared_with_trigger as Holders,
            (|_| PadKey::Shared(ComboHolder::Action(Some("Scene".to_owned())))) as Expected,
        )]
        #[case::shared_with_clip(
            true,
            &["F9"],
            shared_with_clip as Holders,
            (|other| PadKey::Shared(ComboHolder::Clip { id: other, name: "airhorn".to_owned() })) as Expected,
        )]
        #[case::held_alone(true, &["F9"], held_alone as Holders, (|_| PadKey::Live) as Expected)]
        fn ranks_key_state(
            #[case] available: bool,
            #[case] registered: &[&str],
            #[case] holders: Holders,
            #[case] expected: Expected,
        ) {
            let this = ClipId::new();
            let other = ClipId::new();

            let key = pad_key(
                available,
                &live(registered),
                &holders(this, other),
                this,
                "F9",
            );

            assert_eq!(key, expected(other));
        }
    }

    mod canonical_combo {
        use super::*;

        #[test]
        fn keeps_unparsable_text_verbatim() {
            assert_eq!(canonical_combo("not a key"), "not a key");
        }
    }

    mod clip_key_state {
        use super::*;

        #[tokio::test]
        async fn badge_changes_only_on_refresh() {
            let backend = sandboxed_provider().await;
            let (client, _recorder) = forge_hotkey::testing::test_client(
                forge_hotkey::HotkeyConfig::default(),
                Arc::new(forge_events::test_support::NullPublisher),
            );
            let reconciler = HotkeyReconciler::new(
                Arc::clone(&client),
                backend.trigger_instance_repo(),
                backend.soundboard_clips_repo(),
            );
            let mut state = ClipKeyState::new(Some(reconciler), Arc::clone(&backend));
            let clip = ClipId::new();
            let mut seen = vec![state.pad_key(clip, "f9")];

            let id = client
                .register(HotkeyCombo::parse("F9").unwrap())
                .await
                .unwrap();
            seen.push(state.pad_key(clip, "f9"));
            state.refresh_live();
            seen.push(state.pad_key(clip, "f9"));
            client.unregister(id).await.unwrap();
            state.refresh_live();
            seen.push(state.pad_key(clip, "f9"));

            assert_eq!(
                seen,
                [
                    PadKey::NotLive,
                    PadKey::NotLive,
                    PadKey::Live,
                    PadKey::NotLive
                ]
            );
        }
    }
}
