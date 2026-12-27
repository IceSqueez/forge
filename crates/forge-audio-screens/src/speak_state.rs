use std::collections::HashMap;
use std::sync::Arc;

use forge_speak_queue::{QueuedOrderEntry, RequestId, SpeakEvent};
use forge_types::UserText;

#[derive(Clone)]
pub(crate) struct NowSpeaking {
    request_id: RequestId,
    pub(crate) viewer_name: String,
    pub(crate) engine_id: String,
    pub(crate) voice_id: String,
    pub(crate) text: String,
    pub(crate) elapsed_secs: u32,
    pub(crate) total_secs: u32,
}

#[derive(Clone)]
pub(crate) struct QueueItem {
    pub(crate) request_id: RequestId,
    pub(crate) viewer_name: String,
    pub(crate) engine_voice: String,
    pub(crate) text: String,
    pub(crate) duration_secs: u32,
    pub(crate) is_high_priority: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct SessionStats {
    pub(crate) spoken: u32,
    pub(crate) skipped: u32,
    pub(crate) filtered: u32,
}

fn replace_flag(flag: &mut bool, value: bool) -> bool {
    let changed = *flag != value;
    *flag = value;
    changed
}

#[derive(Default)]
pub struct SpeakState {
    manual_paused: bool,
    gate_held: bool,
    now_speaking: Option<Arc<NowSpeaking>>,
    queue: Arc<Vec<QueueItem>>,
    stats: SessionStats,
    last_drop: Option<UserText>,
    voice_catalog_revision: u64,
    replay_ready: bool,
}

impl SpeakState {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn voice_catalog_revision(&self) -> u64 {
        self.voice_catalog_revision
    }

    pub(crate) fn replay_ready(&self) -> bool {
        self.replay_ready
    }

    pub(crate) fn last_drop(&self) -> Option<&UserText> {
        self.last_drop.as_ref()
    }

    pub fn apply_event(&mut self, event: SpeakEvent) -> bool {
        match event {
            SpeakEvent::Enqueued {
                request_id,
                viewer_name,
                text,
                is_high_priority,
                voice_preview,
                estimated_secs,
                ..
            } => {
                let item = QueueItem {
                    request_id,
                    viewer_name,
                    engine_voice: voice_preview,
                    text,
                    duration_secs: estimated_secs,
                    is_high_priority,
                };
                self.upsert_queued(item);
                true
            }
            SpeakEvent::Started {
                request_id,
                voice_id,
                engine_id,
                viewer_name,
                text,
                duration_secs,
            } => {
                self.last_drop = None;
                self.now_speaking = Some(Arc::new(NowSpeaking {
                    request_id,
                    viewer_name,
                    engine_id: engine_id.map(|id| id.0).unwrap_or_default(),
                    voice_id: voice_id.map(|id| id.0).unwrap_or_default(),
                    text,
                    elapsed_secs: 0,
                    total_secs: duration_secs,
                }));
                true
            }
            SpeakEvent::Progress {
                request_id,
                elapsed_secs,
            } => match self.now_speaking.as_mut() {
                Some(ns) if ns.request_id == request_id => {
                    Arc::make_mut(ns).elapsed_secs = elapsed_secs;
                    true
                }
                _ => false,
            },
            SpeakEvent::Finished { .. } => {
                self.now_speaking = None;
                self.stats.spoken = self.stats.spoken.saturating_add(1);
                true
            }
            SpeakEvent::Failed { message, .. } => {
                self.now_speaking = None;
                self.last_drop = Some(message.into());
                true
            }
            SpeakEvent::Skipped { message, .. } => {
                self.now_speaking = None;
                self.stats.skipped = self.stats.skipped.saturating_add(1);
                self.last_drop = Some(message.into());
                true
            }
            SpeakEvent::Removed { .. } => false,
            SpeakEvent::Rejected { .. } => {
                self.stats.filtered = self.stats.filtered.saturating_add(1);
                true
            }
            SpeakEvent::QueueChanged { order, .. } => self.reseat_queue(&order),
            SpeakEvent::Paused => replace_flag(&mut self.manual_paused, true),
            SpeakEvent::Resumed => replace_flag(&mut self.manual_paused, false),
            SpeakEvent::VoiceGateHeld => replace_flag(&mut self.gate_held, true),
            SpeakEvent::VoiceGateReleased => replace_flag(&mut self.gate_held, false),
            SpeakEvent::Cleared => {
                self.now_speaking = None;
                true
            }
            SpeakEvent::VoiceCatalogChanged => {
                self.voice_catalog_revision = self.voice_catalog_revision.wrapping_add(1);
                true
            }
            SpeakEvent::ReplayReady => replace_flag(&mut self.replay_ready, true),
        }
    }

    fn upsert_queued(&mut self, item: QueueItem) {
        let queue = Arc::make_mut(&mut self.queue);
        match queue
            .iter_mut()
            .find(|queued| queued.request_id == item.request_id)
        {
            Some(queued) => *queued = item,
            None => queue.push(item),
        }
    }

    fn reseat_queue(&mut self, order: &[QueuedOrderEntry]) -> bool {
        let by_id: HashMap<&RequestId, &QueueItem> = self
            .queue
            .iter()
            .map(|item| (&item.request_id, item))
            .collect();
        let reseated: Vec<QueueItem> = order
            .iter()
            .filter_map(|entry| {
                by_id.get(&entry.request_id).map(|&item| QueueItem {
                    is_high_priority: entry.is_high_priority,
                    ..item.clone()
                })
            })
            .collect();

        let changed = reseated.len() != self.queue.len()
            || reseated.iter().zip(self.queue.iter()).any(|(new, old)| {
                new.request_id != old.request_id || new.is_high_priority != old.is_high_priority
            });
        if changed {
            self.queue = Arc::new(reseated);
        }
        changed
    }

    pub(crate) fn set_manual_paused(&mut self, paused: bool) {
        self.manual_paused = paused;
    }

    pub(crate) fn clear_all(&mut self) {
        self.now_speaking = None;
        self.queue = Arc::default();
    }

    pub(crate) fn manual_paused(&self) -> bool {
        self.manual_paused
    }

    pub(crate) fn gate_held(&self) -> bool {
        self.gate_held
    }

    pub(crate) fn now_speaking_snapshot(&self) -> Option<Arc<NowSpeaking>> {
        self.now_speaking.clone()
    }

    pub(crate) fn queue_snapshot(&self) -> Arc<Vec<QueueItem>> {
        Arc::clone(&self.queue)
    }

    pub(crate) fn stats_snapshot(&self) -> SessionStats {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn manual_pause() -> SpeakEvent {
        SpeakEvent::Paused
    }

    fn rid(id: &str) -> RequestId {
        RequestId(id.to_owned())
    }

    fn enqueued(id: &str, is_high_priority: bool) -> SpeakEvent {
        enqueued_saying(id, is_high_priority, "hello")
    }

    fn enqueued_saying(id: &str, is_high_priority: bool, text: &str) -> SpeakEvent {
        SpeakEvent::Enqueued {
            request_id: rid(id),
            queue_len: 0,
            viewer_name: format!("viewer-{id}"),
            text: text.to_owned(),
            is_high_priority,
            voice_preview: "piper / amy".into(),
            estimated_secs: 3,
        }
    }

    fn queue_changed(order: &[(&str, bool)]) -> SpeakEvent {
        SpeakEvent::QueueChanged {
            queue_len: order.len(),
            order: order
                .iter()
                .map(|(id, is_high_priority)| QueuedOrderEntry {
                    request_id: rid(id),
                    is_high_priority: *is_high_priority,
                })
                .collect(),
        }
    }

    fn started(id: &str) -> SpeakEvent {
        SpeakEvent::Started {
            request_id: rid(id),
            voice_id: Some(forge_speech_types::VoiceId("amy".into())),
            engine_id: Some(forge_speech_types::EngineId("piper".into())),
            viewer_name: format!("viewer-{id}"),
            text: "hello".into(),
            duration_secs: 3,
        }
    }

    fn queue_ids(state: &SpeakState) -> Vec<String> {
        state
            .queue_snapshot()
            .iter()
            .map(|item| item.request_id.0.clone())
            .collect()
    }

    fn seeded(ids: &[&str]) -> SpeakState {
        let mut state = SpeakState::new();
        for id in ids {
            state.apply_event(enqueued(id, false));
        }
        state
    }

    fn now_speaking_id(state: &SpeakState) -> Option<String> {
        state
            .now_speaking_snapshot()
            .map(|now| now.request_id.0.clone())
    }

    mod started {
        use super::*;

        #[test]
        fn shows_empty_engine_and_voice_when_voice_is_unresolved() {
            let mut state = SpeakState::new();

            state.apply_event(SpeakEvent::Started {
                request_id: rid("a"),
                voice_id: None,
                engine_id: None,
                viewer_name: "viewer-a".into(),
                text: "hello".into(),
                duration_secs: 0,
            });

            let now = state.now_speaking_snapshot().expect("now speaking");
            assert_eq!((now.engine_id.as_str(), now.voice_id.as_str()), ("", ""));
        }

        #[test]
        fn leaves_remaining_rows_in_broadcast_sequence_after_reorder() {
            let mut state = seeded(&["a", "b", "c"]);
            state.apply_event(queue_changed(&[("b", false), ("c", false), ("a", false)]));

            state.apply_event(queue_changed(&[("c", false), ("a", false)]));
            state.apply_event(started("b"));

            assert_eq!(queue_ids(&state), ["c", "a"]);
        }

        #[test]
        fn takes_now_speaking_row_after_reorder() {
            let mut state = seeded(&["a", "b", "c"]);
            state.apply_event(queue_changed(&[("b", false), ("c", false), ("a", false)]));

            state.apply_event(queue_changed(&[("c", false), ("a", false)]));
            state.apply_event(started("b"));

            assert_eq!(now_speaking_id(&state), Some("b".to_owned()));
        }
    }

    mod queue_changed {
        use super::*;

        #[test]
        fn reseats_pending_list_into_playback_sequence() {
            let mut state = seeded(&["a", "b", "c"]);

            state.apply_event(queue_changed(&[("c", false), ("a", false), ("b", false)]));

            assert_eq!(queue_ids(&state), ["c", "a", "b"]);
        }

        #[rstest]
        #[case::id_dropped_from_order(vec![("a", false), ("c", false)])]
        #[case::id_without_cached_item(vec![("a", false), ("d", false), ("c", false)])]
        fn keeps_only_cached_rows_named_by_order(#[case] order: Vec<(&'static str, bool)>) {
            let mut state = seeded(&["a", "b", "c"]);

            state.apply_event(queue_changed(&order));

            assert_eq!(queue_ids(&state), ["a", "c"]);
        }

        #[rstest]
        #[case::promoted(false, true)]
        #[case::demoted(true, false)]
        fn overrides_enqueued_priority(#[case] enqueued_high: bool, #[case] seated_high: bool) {
            let mut state = SpeakState::new();
            state.apply_event(enqueued("a", enqueued_high));

            state.apply_event(queue_changed(&[("a", seated_high)]));

            let flags: Vec<bool> = state
                .queue_snapshot()
                .iter()
                .map(|item| item.is_high_priority)
                .collect();
            assert_eq!(flags, [seated_high]);
        }

        #[rstest]
        #[case::identical_order(vec![("a", false), ("b", false)], false)]
        #[case::permuted_order(vec![("b", false), ("a", false)], true)]
        #[case::priority_flip_only(vec![("a", true), ("b", false)], true)]
        #[case::shrunken_membership(vec![("a", false)], true)]
        fn reports_repaint_only_when_visible_list_moves(
            #[case] order: Vec<(&'static str, bool)>,
            #[case] expected: bool,
        ) {
            let mut state = seeded(&["a", "b"]);

            assert_eq!(state.apply_event(queue_changed(&order)), expected);
        }

        #[test]
        fn empty_order_clears_pending_list() {
            let mut state = seeded(&["a", "b"]);

            state.apply_event(queue_changed(&[]));

            assert!(queue_ids(&state).is_empty());
        }
    }

    mod enqueued {
        use super::*;

        #[rstest]
        #[case::back_to_back(Vec::new())]
        #[case::after_reseat(vec![queue_changed(&[("a", false)])])]
        fn replaces_row_of_same_request(#[case] between: Vec<SpeakEvent>) {
            let mut state = SpeakState::new();
            state.apply_event(enqueued_saying("a", false, "first"));
            for event in between {
                state.apply_event(event);
            }

            state.apply_event(enqueued_saying("a", false, "second"));

            let texts: Vec<String> = state
                .queue_snapshot()
                .iter()
                .map(|item| item.text.clone())
                .collect();
            assert_eq!(texts, ["second"]);
        }
    }

    mod cleared {
        use super::*;

        fn cleared_while_speaking() -> SpeakState {
            let mut state = seeded(&["a", "b"]);
            state.apply_event(queue_changed(&[("b", false)]));
            state.apply_event(started("a"));
            state.apply_event(SpeakEvent::Cleared);
            state
        }

        #[test]
        fn keeps_pending_rows() {
            assert_eq!(queue_ids(&cleared_while_speaking()), ["b"]);
        }

        #[test]
        fn drops_now_speaking_row() {
            assert!(cleared_while_speaking().now_speaking_snapshot().is_none());
        }
    }

    mod failed {
        use super::*;

        fn device_loss() -> forge_types::MessageRef {
            forge_types::MessageRef::new(forge_types::MessageCode::from_static(
                "speak",
                "audio_device_lost",
            ))
            .with_detail(forge_types::UpstreamDetail::from_redacted(
                "output stream disconnected",
            ))
        }

        fn failed_while_speaking() -> (SpeakState, bool) {
            let mut state = SpeakState::new();
            state.apply_event(started("a"));
            let changed = state.apply_event(SpeakEvent::Failed {
                request_id: rid("a"),
                message: device_loss(),
            });
            (state, changed)
        }

        #[test]
        fn reports_repaint() {
            assert!(failed_while_speaking().1);
        }

        #[test]
        fn clears_now_speaking_row() {
            assert!(failed_while_speaking().0.now_speaking_snapshot().is_none());
        }

        #[test]
        fn keeps_reason_as_last_drop() {
            assert_eq!(
                failed_while_speaking().0.last_drop(),
                Some(&UserText::Message(device_loss()))
            );
        }

        #[test]
        fn is_not_counted_as_spoken() {
            assert_eq!(failed_while_speaking().0.stats_snapshot().spoken, 0);
        }
    }

    mod skipped {
        use super::*;

        fn skipped_message() -> forge_types::MessageRef {
            forge_types::MessageRef::new(forge_types::MessageCode::from_static(
                "speak",
                "skipped_by_user",
            ))
        }

        fn skipped_while_speaking() -> SpeakState {
            let mut state = SpeakState::new();
            state.apply_event(started("a"));
            state.apply_event(SpeakEvent::Skipped {
                request_id: rid("a"),
                message: skipped_message(),
            });
            state
        }

        #[test]
        fn keeps_message_as_last_drop() {
            assert_eq!(
                skipped_while_speaking().last_drop().cloned(),
                Some(UserText::Message(skipped_message()))
            );
        }

        #[test]
        fn counts_as_skipped() {
            assert_eq!(skipped_while_speaking().stats_snapshot().skipped, 1);
        }

        #[test]
        fn clears_now_speaking_row() {
            assert!(skipped_while_speaking().now_speaking_snapshot().is_none());
        }
    }

    mod removed {
        use super::*;

        #[test]
        fn reports_no_repaint() {
            let mut state = seeded(&["a", "b"]);

            assert!(!state.apply_event(SpeakEvent::Removed {
                request_id: rid("a"),
            }));
        }

        #[test]
        fn keeps_row_until_order_changes() {
            let mut state = seeded(&["a", "b"]);

            state.apply_event(SpeakEvent::Removed {
                request_id: rid("a"),
            });

            assert_eq!(queue_ids(&state), ["a", "b"]);
        }
    }

    mod pause_flags {
        use super::*;

        #[rstest]
        #[case::manual_pause(manual_pause())]
        #[case::resume(SpeakEvent::Resumed)]
        fn manual_events_keep_gate_hold(#[case] event: SpeakEvent) {
            let mut state = SpeakState::new();
            state.apply_event(SpeakEvent::VoiceGateHeld);

            state.apply_event(event);

            assert!(state.gate_held());
        }

        #[rstest]
        #[case::gate_held(SpeakEvent::VoiceGateHeld)]
        #[case::gate_released(SpeakEvent::VoiceGateReleased)]
        fn gate_events_keep_manual_pause(#[case] event: SpeakEvent) {
            let mut state = SpeakState::new();
            state.apply_event(manual_pause());

            state.apply_event(event);

            assert!(state.manual_paused());
        }

        #[rstest]
        #[case::manual_pause(vec![], manual_pause(), (true, false))]
        #[case::resume(vec![manual_pause()], SpeakEvent::Resumed, (false, false))]
        #[case::gate_held(vec![], SpeakEvent::VoiceGateHeld, (false, true))]
        #[case::gate_released(
            vec![SpeakEvent::VoiceGateHeld],
            SpeakEvent::VoiceGateReleased,
            (false, false)
        )]
        fn track_own_event(
            #[case] prime: Vec<SpeakEvent>,
            #[case] probe: SpeakEvent,
            #[case] expected: (bool, bool),
        ) {
            let mut state = SpeakState::new();
            for event in prime {
                state.apply_event(event);
            }

            state.apply_event(probe);

            assert_eq!((state.manual_paused(), state.gate_held()), expected);
        }

        #[rstest]
        #[case::first_manual_pause(vec![], manual_pause(), true)]
        #[case::repeated_manual_pause(vec![manual_pause()], manual_pause(), false)]
        #[case::resume_after_pause(vec![manual_pause()], SpeakEvent::Resumed, true)]
        #[case::resume_while_running(vec![], SpeakEvent::Resumed, false)]
        #[case::first_gate_hold(vec![], SpeakEvent::VoiceGateHeld, true)]
        #[case::repeated_gate_hold(
            vec![SpeakEvent::VoiceGateHeld],
            SpeakEvent::VoiceGateHeld,
            false
        )]
        #[case::release_after_hold(
            vec![SpeakEvent::VoiceGateHeld],
            SpeakEvent::VoiceGateReleased,
            true
        )]
        #[case::release_while_open(vec![], SpeakEvent::VoiceGateReleased, false)]
        fn report_change_only_on_flip(
            #[case] prime: Vec<SpeakEvent>,
            #[case] probe: SpeakEvent,
            #[case] expected: bool,
        ) {
            let mut state = SpeakState::new();
            for event in prime {
                state.apply_event(event);
            }

            assert_eq!(state.apply_event(probe), expected);
        }
    }

    mod voice_catalog_changed {
        use super::*;

        #[test]
        fn bumps_revision() {
            let mut state = SpeakState::new();
            let before = state.voice_catalog_revision();

            state.apply_event(SpeakEvent::VoiceCatalogChanged);

            assert_eq!(state.voice_catalog_revision(), before + 1);
        }

        #[test]
        fn reports_repaint() {
            assert!(SpeakState::new().apply_event(SpeakEvent::VoiceCatalogChanged));
        }
    }

    mod replay_ready {
        use super::*;

        #[test]
        fn enables_replay() {
            let mut state = SpeakState::new();

            state.apply_event(SpeakEvent::ReplayReady);

            assert!(state.replay_ready());
        }

        #[test]
        fn reports_change_only_first_time() {
            let mut state = SpeakState::new();

            let changes = [
                state.apply_event(SpeakEvent::ReplayReady),
                state.apply_event(SpeakEvent::ReplayReady),
            ];

            assert_eq!(changes, [true, false]);
        }
    }
}
