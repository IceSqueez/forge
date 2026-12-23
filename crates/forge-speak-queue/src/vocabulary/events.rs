use forge_events::{EventSeverity, TypedEvent};
use forge_speech_types::{EngineId, VoiceId};
use forge_types::MessageRef;
use serde::{Deserialize, Serialize};

use super::event_kinds;
use super::reasons::{FailureReason, HoldReason, RejectReason, SkipReason};
use crate::RequestId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakEnqueued {
    pub(crate) request_id: RequestId,
    pub(crate) queue_len: usize,
    pub(crate) viewer_name: String,
    pub(crate) text: String,
}

impl TypedEvent for SpeakEnqueued {
    const KIND: &'static str = event_kinds::ENQUEUED;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakStarted {
    pub(crate) request_id: RequestId,
    pub(crate) voice_id: Option<VoiceId>,
    pub(crate) engine_id: Option<EngineId>,
    pub(crate) queue_len: usize,
    pub(crate) viewer_name: String,
    pub(crate) text: String,
    pub(crate) detected_language: Option<String>,
    pub(crate) language_confidence: Option<f64>,
}

impl TypedEvent for SpeakStarted {
    const KIND: &'static str = event_kinds::STARTED;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakFinished {
    pub(crate) request_id: RequestId,
    pub(crate) viewer_name: String,
    pub(crate) text: String,
}

impl TypedEvent for SpeakFinished {
    const KIND: &'static str = event_kinds::FINISHED;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakSkipped {
    pub(crate) request_id: RequestId,
    pub(crate) reason: SkipReason,
    pub(crate) detail: Option<String>,
    pub(crate) viewer_name: Option<String>,
    pub(crate) text: Option<String>,
}

impl TypedEvent for SpeakSkipped {
    const KIND: &'static str = event_kinds::SKIPPED;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakFailed {
    pub request_id: RequestId,
    pub reason: FailureReason,
    pub message: MessageRef,
    pub viewer_name: String,
    pub text: String,
}

impl TypedEvent for SpeakFailed {
    const KIND: &'static str = event_kinds::FAILED;

    fn severity(&self) -> EventSeverity {
        EventSeverity::Failure
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakRejected {
    pub(crate) request_id: RequestId,
    pub(crate) reason: RejectReason,
    pub(crate) limit: usize,
    pub(crate) queue_len: usize,
    pub(crate) viewer_name: String,
    pub(crate) text: String,
}

impl TypedEvent for SpeakRejected {
    const KIND: &'static str = event_kinds::REJECTED;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakRemoved {
    pub(crate) request_id: RequestId,
    pub(crate) viewer_name: String,
    pub(crate) text: String,
}

impl TypedEvent for SpeakRemoved {
    const KIND: &'static str = event_kinds::REMOVED;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakReordered {
    pub(crate) request_id: RequestId,
    pub(crate) before: Option<RequestId>,
    pub(crate) viewer_name: String,
    pub(crate) text: String,
}

impl TypedEvent for SpeakReordered {
    const KIND: &'static str = event_kinds::REORDERED;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakCleared {
    pub(crate) keep_current: bool,
}

impl TypedEvent for SpeakCleared {
    const KIND: &'static str = event_kinds::CLEARED;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakPaused {
    pub(crate) reason: HoldReason,
}

impl TypedEvent for SpeakPaused {
    const KIND: &'static str = event_kinds::PAUSED;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakResumed {
    pub(crate) reason: HoldReason,
}

impl TypedEvent for SpeakResumed {
    const KIND: &'static str = event_kinds::RESUMED;
}
