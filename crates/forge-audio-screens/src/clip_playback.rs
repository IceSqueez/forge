use std::collections::HashMap;
use std::time::{Duration, Instant};

use forge_components::{ToastKind, tr};
use forge_events::{Event, EventSource, TypedEvent};
use forge_soundboard::vocabulary::{PlaybackFailed, PlaybackFinished, PlaybackStarted};
use forge_types::ClipId;
use gpui::{App, Global};

use forge_components::PushToast;

const PAD_CLAIM_LIFETIME: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ClipPlayback {
    Started(PlaybackStarted),
    Finished(PlaybackFinished),
    Failed(PlaybackFailed),
}

impl ClipPlayback {
    pub(crate) fn from_event(event: &Event) -> Option<Self> {
        if event.source != EventSource::Audio {
            return None;
        }
        match event.kind.as_str() {
            PlaybackStarted::KIND => PlaybackStarted::from_event(event).map(Self::Started),
            PlaybackFinished::KIND => PlaybackFinished::from_event(event).map(Self::Finished),
            PlaybackFailed::KIND => PlaybackFailed::from_event(event).map(Self::Failed),
            _ => None,
        }
    }

    pub(crate) fn clip_id(&self) -> Option<ClipId> {
        match self {
            Self::Started(started) => started.clip_id,
            Self::Finished(finished) => finished.clip_id,
            Self::Failed(failed) => failed.clip_id,
        }
    }

    pub(crate) fn play_id(&self) -> u64 {
        match self {
            Self::Started(started) => started.play_id,
            Self::Finished(finished) => finished.play_id,
            Self::Failed(failed) => failed.play_id,
        }
    }
}

#[derive(Default)]
struct PadPlays {
    awaiting_outcome: HashMap<ClipId, Instant>,
}

impl PadPlays {
    fn claim(&mut self, clip: ClipId) {
        self.awaiting_outcome
            .retain(|_, claimed_at| claimed_at.elapsed() < PAD_CLAIM_LIFETIME);
        self.awaiting_outcome.insert(clip, Instant::now());
    }

    fn take_live_claim(&mut self, clip: &ClipId) -> bool {
        self.awaiting_outcome
            .remove(clip)
            .is_some_and(|claimed_at| claimed_at.elapsed() < PAD_CLAIM_LIFETIME)
    }
}

impl Global for PadPlays {}

pub(crate) trait PadPlayClaims {
    fn claim_pad_play(&mut self, clip: ClipId);
    fn release_pad_play(&mut self, clip: ClipId);
}

impl PadPlayClaims for App {
    fn claim_pad_play(&mut self, clip: ClipId) {
        self.default_global::<PadPlays>().claim(clip);
    }

    fn release_pad_play(&mut self, clip: ClipId) {
        self.default_global::<PadPlays>()
            .awaiting_outcome
            .remove(&clip);
    }
}

pub fn report_clip_playback_event(event: &Event, cx: &mut App) {
    if let Some(playback) = ClipPlayback::from_event(event) {
        report_clip_playback(&playback, cx);
    }
}

fn report_clip_playback(playback: &ClipPlayback, cx: &mut App) {
    let claimed_by_pad = playback
        .clip_id()
        .is_some_and(|clip| cx.default_global::<PadPlays>().take_live_claim(&clip));
    let ClipPlayback::Failed(failed) = playback else {
        return;
    };
    if claimed_by_pad {
        return;
    }
    cx.push_toast(ToastKind::Error, toast_text(failed));
}

fn toast_text(failed: &PlaybackFailed) -> String {
    match failed.clip_label.as_deref() {
        Some(clip) => tr!(
            "soundboard_toast_clip_failed",
            clip = clip,
            error = failed.error.as_str()
        ),
        None => tr!(
            "soundboard_toast_clip_failed_unnamed",
            error = failed.error.as_str()
        ),
    }
}
