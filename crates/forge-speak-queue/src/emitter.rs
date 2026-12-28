use forge_events::{EventPublisher, EventSource, TypedEvent};
use forge_speech_types::{EngineId, LanguageCode, VoiceId};
use forge_types::MessageRef;
use tokio::sync::broadcast;

use crate::vocabulary::messages;
use crate::vocabulary::{
    FailureReason, HoldReason, RejectReason, SkipReason, SpeakCleared, SpeakEnqueued, SpeakFailed,
    SpeakFinished, SpeakPaused, SpeakRejected, SpeakRemoved, SpeakReordered, SpeakResumed,
    SpeakSkipped, SpeakStarted,
};
use crate::voice::VoiceSkip;
use crate::{Priority, RequestId, SpeakEvent, SpeakRequest};

pub(crate) struct DetectedLanguage {
    pub(crate) code: LanguageCode,
    pub(crate) confidence: f64,
}

pub(crate) struct ResolvedPlayback<'a> {
    pub(crate) voice_id: &'a VoiceId,
    pub(crate) engine_id: &'a EngineId,
    pub(crate) duration_secs: u32,
    pub(crate) language: Option<&'a DetectedLanguage>,
}

pub(crate) struct EnqueuePreview {
    pub(crate) voice_preview: String,
    pub(crate) estimated_secs: u32,
}

#[derive(Debug)]
pub(crate) enum Outcome {
    Finished,
    Skipped {
        reason: SkipReason,
        detail: Option<String>,
    },
    Failed {
        reason: FailureReason,
        message: MessageRef,
    },
    Removed,
    Rejected {
        reason: RejectReason,
        limit: usize,
        queue_len: usize,
    },
}

pub(crate) struct SpeakEmitter<'a> {
    feed: &'a broadcast::Sender<SpeakEvent>,
    bus: &'a dyn EventPublisher,
}

impl<'a> SpeakEmitter<'a> {
    pub(crate) fn new(
        feed: &'a broadcast::Sender<SpeakEvent>,
        bus: &'a dyn EventPublisher,
    ) -> Self {
        Self { feed, bus }
    }

    #[expect(
        clippy::let_underscore_must_use,
        reason = "having no subscribers is a normal state"
    )]
    pub(crate) fn feed(&self, event: SpeakEvent) {
        let _ = self.feed.send(event);
    }

    fn publish(&self, event: impl TypedEvent, caused_by: Option<forge_types::EventId>) {
        event.publish(self.bus, EventSource::Audio, caused_by);
    }

    pub(crate) fn outcome(&self, request: &SpeakRequest, outcome: Outcome) {
        let request_id = request.request_id.clone();
        let viewer_name = request.viewer_name.clone();
        let text = request.text.clone();
        let caused_by = request.source_event_id;
        match outcome {
            Outcome::Finished => {
                self.feed(SpeakEvent::Finished {
                    request_id: request_id.clone(),
                });
                self.publish(
                    SpeakFinished {
                        request_id,
                        viewer_name,
                        text,
                    },
                    caused_by,
                );
            }
            Outcome::Skipped { reason, detail } => {
                self.skipped(
                    request_id,
                    reason,
                    detail,
                    Some(viewer_name),
                    Some(text),
                    caused_by,
                );
            }
            Outcome::Failed { reason, message } => {
                self.feed(SpeakEvent::Failed {
                    request_id: request_id.clone(),
                    message: message.clone(),
                });
                self.publish(
                    SpeakFailed {
                        request_id,
                        reason,
                        message,
                        viewer_name,
                        text,
                    },
                    caused_by,
                );
            }
            Outcome::Removed => {
                self.feed(SpeakEvent::Removed {
                    request_id: request_id.clone(),
                });
                self.publish(
                    SpeakRemoved {
                        request_id,
                        viewer_name,
                        text,
                    },
                    caused_by,
                );
            }
            Outcome::Rejected {
                reason,
                limit,
                queue_len,
            } => {
                self.feed(SpeakEvent::Rejected {
                    request_id: request_id.clone(),
                    reason,
                    message: messages::reject_message(reason, limit),
                });
                self.publish(
                    SpeakRejected {
                        request_id,
                        reason,
                        limit,
                        queue_len,
                        viewer_name,
                        text,
                    },
                    caused_by,
                );
            }
        }
    }

    pub(crate) fn skipped_in_flight(&self, request_id: RequestId, reason: SkipReason) {
        self.skipped(request_id, reason, None, None, None, None);
    }

    fn skipped(
        &self,
        request_id: RequestId,
        reason: SkipReason,
        detail: Option<String>,
        viewer_name: Option<String>,
        text: Option<String>,
        caused_by: Option<forge_types::EventId>,
    ) {
        self.feed(SpeakEvent::Skipped {
            request_id: request_id.clone(),
            message: messages::skip_message(reason, detail.as_deref()),
        });
        self.publish(
            SpeakSkipped {
                request_id,
                reason,
                detail,
                viewer_name,
                text,
            },
            caused_by,
        );
    }

    pub(crate) fn enqueued(
        &self,
        request: &SpeakRequest,
        queue_len: usize,
        preview: EnqueuePreview,
    ) {
        self.feed(SpeakEvent::Enqueued {
            request_id: request.request_id.clone(),
            queue_len,
            viewer_name: request.viewer_name.clone(),
            text: request.text.clone(),
            is_high_priority: request.priority == Priority::High,
            voice_preview: preview.voice_preview,
            estimated_secs: preview.estimated_secs,
        });
        self.publish(
            SpeakEnqueued {
                request_id: request.request_id.clone(),
                queue_len,
                viewer_name: request.viewer_name.clone(),
                text: request.text.clone(),
            },
            request.source_event_id,
        );
    }

    pub(crate) fn started(
        &self,
        request: &SpeakRequest,
        playback: Option<ResolvedPlayback<'_>>,
        queue_len: usize,
    ) {
        let language = playback.as_ref().and_then(|p| p.language);
        self.feed(SpeakEvent::Started {
            request_id: request.request_id.clone(),
            voice_id: playback.as_ref().map(|p| p.voice_id.clone()),
            engine_id: playback.as_ref().map(|p| p.engine_id.clone()),
            viewer_name: request.viewer_name.clone(),
            text: request.text.clone(),
            duration_secs: playback.as_ref().map_or(0, |p| p.duration_secs),
        });
        self.publish(
            SpeakStarted {
                request_id: request.request_id.clone(),
                voice_id: playback.as_ref().map(|p| p.voice_id.clone()),
                engine_id: playback.as_ref().map(|p| p.engine_id.clone()),
                queue_len,
                viewer_name: request.viewer_name.clone(),
                text: request.text.clone(),
                detected_language: language.map(|l| l.code.to_string()),
                language_confidence: language.map(|l| l.confidence),
            },
            request.source_event_id,
        );
    }

    pub(crate) fn reordered(&self, request: &SpeakRequest, before: Option<RequestId>) {
        self.publish(
            SpeakReordered {
                request_id: request.request_id.clone(),
                before,
                viewer_name: request.viewer_name.clone(),
                text: request.text.clone(),
            },
            request.source_event_id,
        );
    }

    pub(crate) fn cleared(&self, keep_current: bool) {
        if !keep_current {
            self.feed(SpeakEvent::Cleared);
        }
        self.publish(SpeakCleared { keep_current }, None);
    }

    pub(crate) fn paused(&self, reason: HoldReason) {
        self.feed(match reason {
            HoldReason::User => SpeakEvent::Paused,
            HoldReason::VoiceGate => SpeakEvent::VoiceGateHeld,
        });
        self.publish(SpeakPaused { reason }, None);
    }

    pub(crate) fn resumed(&self, reason: HoldReason) {
        self.feed(match reason {
            HoldReason::User => SpeakEvent::Resumed,
            HoldReason::VoiceGate => SpeakEvent::VoiceGateReleased,
        });
        self.publish(SpeakResumed { reason }, None);
    }
}

pub(crate) fn pipeline_skip(
    reason: &forge_tts_pipeline::SkipReason,
) -> (SkipReason, Option<String>) {
    use forge_tts_pipeline::SkipReason as PipelineSkip;
    match reason {
        PipelineSkip::MatchedSkipRule(rule) => {
            (SkipReason::SkipRuleMatched, Some(rule.token().to_owned()))
        }
        PipelineSkip::BlockedByWordFilter => (SkipReason::BlockedByWordFilter, None),
        PipelineSkip::EmptyAfterProcessing => (SkipReason::EmptyAfterProcessing, None),
    }
}

impl From<VoiceSkip> for SkipReason {
    fn from(skip: VoiceSkip) -> Self {
        match skip {
            VoiceSkip::BlockedByAlias => SkipReason::BlockedByAlias,
            VoiceSkip::NoVoicesAvailable => SkipReason::NoVoicesAvailable,
            VoiceSkip::VoiceOverrideNotFound => SkipReason::VoiceOverrideNotFound,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_audio::AudioError;
    use forge_events::{Event, EventSource};
    use forge_speech_types::{EngineId, LanguageCode, VoiceId};
    use forge_types::EventId;
    use rstest::rstest;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;

    use super::*;

    use crate::{Priority, RequestId, SpeakEvent, SpeakRequest};
    use forge_events::test_support::CapturingPublisher;

    type Emit = fn(&SpeakEmitter<'_>, &SpeakRequest);

    fn request(source: Option<EventId>) -> SpeakRequest {
        SpeakRequest {
            request_id: RequestId("req-1".into()),
            viewer_id: "v-1".into(),
            viewer_name: "nova".into(),
            text: "hi chat".into(),
            priority: Priority::Normal,
            engine_override: None,
            voice_override: None,
            source_event_id: source,
            is_reward: false,
            target: None,
            message_emotes: Default::default(),
        }
    }

    fn emitted(emit: impl FnOnce(&SpeakEmitter<'_>)) -> (Event, Vec<SpeakEvent>) {
        let bus = Arc::new(CapturingPublisher::default());
        let (tx, mut rx) = broadcast::channel(8);
        emit(&SpeakEmitter::new(&tx, bus.as_ref()));
        let mut events = bus.events();
        assert_eq!(events.len(), 1, "exactly one bus event per emission");
        let feed = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        (events.remove(0), feed)
    }

    mod bus_event {
        use super::*;

        fn started_with_playback(e: &SpeakEmitter<'_>, req: &SpeakRequest) {
            let language = DetectedLanguage {
                code: LanguageCode::from_locale("uk-UA").unwrap(),
                confidence: 0.75,
            };
            e.started(
                req,
                Some(ResolvedPlayback {
                    voice_id: &VoiceId("en-amy".into()),
                    engine_id: &EngineId("piper".into()),
                    duration_secs: 2,
                    language: Some(&language),
                }),
                1,
            );
        }

        #[rstest]
        #[case::enqueued(
            "speak.enqueued",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.enqueued(
                r,
                3,
                EnqueuePreview { voice_preview: "Amy".into(), estimated_secs: 4 },
            ),
            json!({ "request_id": "req-1", "queue_len": 3, "viewer_name": "nova", "text": "hi chat" }),
            true,
        )]
        #[case::started_with_playback(
            "speak.started",
            started_with_playback,
            json!({
                "request_id": "req-1",
                "voice_id": "en-amy",
                "engine_id": "piper",
                "queue_len": 1,
                "viewer_name": "nova",
                "text": "hi chat",
                "detected_language": "uk",
                "language_confidence": 0.75,
            }),
            true,
        )]
        #[case::started_without_playback(
            "speak.started",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.started(r, None, 0),
            json!({
                "request_id": "req-1",
                "voice_id": null,
                "engine_id": null,
                "queue_len": 0,
                "viewer_name": "nova",
                "text": "hi chat",
                "detected_language": null,
                "language_confidence": null,
            }),
            true,
        )]
        #[case::finished(
            "speak.finished",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.outcome(r, Outcome::Finished),
            json!({ "request_id": "req-1", "viewer_name": "nova", "text": "hi chat" }),
            true,
        )]
        #[case::skipped(
            "speak.skipped",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.outcome(
                r,
                Outcome::Skipped {
                    reason: SkipReason::SkipRuleMatched,
                    detail: Some("no urls".into()),
                },
            ),
            json!({
                "request_id": "req-1",
                "reason": "skip_rule_matched",
                "detail": "no urls",
                "viewer_name": "nova",
                "text": "hi chat",
            }),
            true,
        )]
        #[case::skipped_in_flight(
            "speak.skipped",
            |e: &SpeakEmitter<'_>, _: &SpeakRequest| {
                e.skipped_in_flight(RequestId("req-1".into()), SkipReason::Cancelled)
            },
            json!({
                "request_id": "req-1",
                "reason": "cancelled",
                "detail": null,
                "viewer_name": null,
                "text": null,
            }),
            false,
        )]
        #[case::failed(
            "speak.failed",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.outcome(
                r,
                Outcome::Failed {
                    reason: FailureReason::DeviceError,
                    message: messages::audio_failure(&AudioError::DeviceLost(
                        "device unplugged".into(),
                    )),
                },
            ),
            json!({
                "request_id": "req-1",
                "reason": "device_error",
                "message": {
                    "code": "speak.audio_device_lost",
                    "detail": "device unplugged",
                },
                "viewer_name": "nova",
                "text": "hi chat",
            }),
            true,
        )]
        #[case::rejected(
            "speak.rejected",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.outcome(
                r,
                Outcome::Rejected { reason: RejectReason::QueueFull, limit: 5, queue_len: 5 },
            ),
            json!({
                "request_id": "req-1",
                "reason": "queue_full",
                "limit": 5,
                "queue_len": 5,
                "viewer_name": "nova",
                "text": "hi chat",
            }),
            true,
        )]
        #[case::removed(
            "speak.removed",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.outcome(r, Outcome::Removed),
            json!({ "request_id": "req-1", "viewer_name": "nova", "text": "hi chat" }),
            true,
        )]
        #[case::reordered_before_anchor(
            "speak.reordered",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.reordered(r, Some(RequestId("req-0".into()))),
            json!({ "request_id": "req-1", "before": "req-0", "viewer_name": "nova", "text": "hi chat" }),
            true,
        )]
        #[case::reordered_to_tail(
            "speak.reordered",
            |e: &SpeakEmitter<'_>, r: &SpeakRequest| e.reordered(r, None),
            json!({ "request_id": "req-1", "before": null, "viewer_name": "nova", "text": "hi chat" }),
            true,
        )]
        #[case::cleared(
            "speak.cleared",
            |e: &SpeakEmitter<'_>, _: &SpeakRequest| e.cleared(true),
            json!({ "keep_current": true }),
            false,
        )]
        #[case::paused(
            "speak.paused",
            |e: &SpeakEmitter<'_>, _: &SpeakRequest| e.paused(HoldReason::VoiceGate),
            json!({ "reason": "voicegate" }),
            false,
        )]
        #[case::resumed(
            "speak.resumed",
            |e: &SpeakEmitter<'_>, _: &SpeakRequest| e.resumed(HoldReason::User),
            json!({ "reason": "user" }),
            false,
        )]
        fn publishes_wire_shape(
            #[case] kind: &str,
            #[case] emit: Emit,
            #[case] payload: Value,
            #[case] caused_by_source: bool,
        ) {
            let src = EventId::new();
            let req = request(Some(src));
            let (event, _) = emitted(|e| emit(e, &req));
            assert_eq!(
                (
                    event.kind.as_str(),
                    event.source,
                    event.payload,
                    event.caused_by
                ),
                (
                    kind,
                    EventSource::Audio,
                    payload,
                    caused_by_source.then_some(src)
                ),
            );
        }
    }

    mod wire_token {
        use super::*;

        fn assert_every_token_round_trips<T>(pairs: &[(T, &str)])
        where
            T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug + Copy,
        {
            let round_tripped: Vec<(Value, T)> = pairs
                .iter()
                .map(|(reason, token)| {
                    (
                        serde_json::to_value(reason).unwrap(),
                        serde_json::from_value::<T>(json!(token)).unwrap(),
                    )
                })
                .collect();

            assert_eq!(
                round_tripped,
                pairs
                    .iter()
                    .map(|(reason, token)| (json!(token), *reason))
                    .collect::<Vec<_>>(),
            );
        }

        #[test]
        fn every_skip_reason_round_trips_its_token() {
            assert_every_token_round_trips(&[
                (SkipReason::SkipRuleMatched, "skip_rule_matched"),
                (SkipReason::BlockedByWordFilter, "blocked_by_word_filter"),
                (SkipReason::EmptyAfterProcessing, "empty_after_processing"),
                (SkipReason::BlockedByAlias, "blocked_by_alias"),
                (SkipReason::NoVoicesAvailable, "no_voices_available"),
                (
                    SkipReason::VoiceOverrideNotFound,
                    "voice_override_not_found",
                ),
                (SkipReason::VoiceResolutionFailed, "voice_resolution_failed"),
                (SkipReason::UserSkip, "user_skip"),
                (SkipReason::Promoted, "promoted"),
                (SkipReason::Cancelled, "cancelled"),
                (SkipReason::Cleared, "cleared"),
            ]);
        }

        #[test]
        fn every_failure_reason_round_trips_its_token() {
            assert_every_token_round_trips(&[
                (FailureReason::EngineError, "engine_error"),
                (FailureReason::DeviceError, "device_error"),
                (FailureReason::EngineTimeout, "engine_timeout"),
            ]);
        }

        #[test]
        fn every_reject_reason_round_trips_its_token() {
            assert_every_token_round_trips(&[
                (RejectReason::QueueFull, "queue_full"),
                (RejectReason::PerUserLimit, "per_user_limit"),
            ]);
        }

        #[test]
        fn every_hold_reason_round_trips_its_token() {
            assert_every_token_round_trips(&[
                (HoldReason::User, "user"),
                (HoldReason::VoiceGate, "voicegate"),
            ]);
        }

        #[test]
        fn every_resolver_skip_publishes_own_skip_reason() {
            let pairs = [
                (VoiceSkip::BlockedByAlias, "blocked_by_alias"),
                (VoiceSkip::NoVoicesAvailable, "no_voices_available"),
                (VoiceSkip::VoiceOverrideNotFound, "voice_override_not_found"),
            ];

            let published: Vec<Value> = pairs
                .iter()
                .map(|(skip, _)| serde_json::to_value(SkipReason::from(*skip)).unwrap())
                .collect();

            assert_eq!(
                published,
                pairs
                    .iter()
                    .map(|(_, token)| json!(token))
                    .collect::<Vec<_>>(),
            );
        }
    }

    mod feed {
        use super::*;

        #[test]
        fn skipped_carries_skip_message_built_from_reason_and_detail() {
            let req = request(None);
            let (_, feed) = emitted(|e| {
                e.outcome(
                    &req,
                    Outcome::Skipped {
                        reason: SkipReason::BlockedByAlias,
                        detail: Some("alias detail".into()),
                    },
                )
            });
            let [SpeakEvent::Skipped { message, .. }] = feed.as_slice() else {
                panic!("expected one Skipped event, got {feed:?}");
            };
            assert_eq!(
                message,
                &messages::skip_message(SkipReason::BlockedByAlias, Some("alias detail"))
            );
        }

        #[test]
        fn rejected_carries_reject_message_built_from_reason_and_limit() {
            let req = request(None);
            let (_, feed) = emitted(|e| {
                e.outcome(
                    &req,
                    Outcome::Rejected {
                        reason: RejectReason::PerUserLimit,
                        limit: 7,
                        queue_len: 2,
                    },
                )
            });
            let [SpeakEvent::Rejected { message, .. }] = feed.as_slice() else {
                panic!("expected one Rejected event, got {feed:?}");
            };
            assert_eq!(
                message,
                &messages::reject_message(RejectReason::PerUserLimit, 7)
            );
        }
    }
}
