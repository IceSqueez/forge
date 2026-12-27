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
    fn claim(&mut self, clip: ClipId, now: Instant) {
        self.awaiting_outcome
            .retain(|_, claimed_at| is_live(*claimed_at, now));
        self.awaiting_outcome.insert(clip, now);
    }

    fn take_live_claim(&mut self, clip: &ClipId, now: Instant) -> bool {
        self.awaiting_outcome
            .remove(clip)
            .is_some_and(|claimed_at| is_live(claimed_at, now))
    }
}

fn is_live(claimed_at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(claimed_at) < PAD_CLAIM_LIFETIME
}

impl Global for PadPlays {}

pub(crate) trait PadPlayClaims {
    fn claim_pad_play(&mut self, clip: ClipId);
    fn release_pad_play(&mut self, clip: ClipId);
}

impl PadPlayClaims for App {
    fn claim_pad_play(&mut self, clip: ClipId) {
        self.default_global::<PadPlays>()
            .claim(clip, Instant::now());
    }

    fn release_pad_play(&mut self, clip: ClipId) {
        self.default_global::<PadPlays>()
            .awaiting_outcome
            .remove(&clip);
    }
}

pub fn report_clip_playback_event(event: &Event, cx: &mut App) {
    if let Some(playback) = ClipPlayback::from_event(event) {
        report_clip_playback(&playback, Instant::now(), cx);
    }
}

fn report_clip_playback(playback: &ClipPlayback, now: Instant, cx: &mut App) {
    let claimed_by_pad = playback
        .clip_id()
        .is_some_and(|clip| cx.default_global::<PadPlays>().take_live_claim(&clip, now));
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

#[cfg(test)]
mod tests {
    use forge_soundboard::vocabulary::{PlaybackFinished, PlaybackStarted};
    use forge_storage::Language;
    use forge_ui_base::test_support::in_test_app;
    use gpui::TestAppContext;
    use rstest::rstest;

    use super::*;
    use forge_components::Toasts;

    const CLIP: &str = "01J8Z3N5Q7R9T1V3X5Z7B9D1F3";
    const OTHER_CLIP: &str = "01J8Z3N5Q7R9T1V3X5Z7B9D1F4";

    type Playback = fn() -> ClipPlayback;

    fn clip() -> ClipId {
        CLIP.parse().unwrap()
    }

    fn other_clip() -> ClipId {
        OTHER_CLIP.parse().unwrap()
    }

    fn setup(cx: &mut TestAppContext) {
        crate::test_support::install_language(Language::En);
        cx.update(|cx| cx.set_global(Toasts::new()));
    }

    fn failed_for(clip_id: Option<ClipId>, label: Option<&str>) -> ClipPlayback {
        ClipPlayback::Failed(PlaybackFailed {
            play_id: 1,
            clip_id,
            clip_label: label.map(str::to_owned),
            error: "device lost".to_owned(),
        })
    }

    fn failed(label: Option<&str>) -> ClipPlayback {
        failed_for(Some(clip()), label)
    }

    fn failed_air_horn() -> ClipPlayback {
        failed(Some("Air Horn"))
    }

    fn started() -> ClipPlayback {
        ClipPlayback::Started(PlaybackStarted {
            play_id: 1,
            clip_id: Some(clip()),
            clip_label: None,
            device: "default".to_owned(),
            duration_secs: None,
            looped: false,
        })
    }

    fn finished() -> ClipPlayback {
        ClipPlayback::Finished(PlaybackFinished {
            play_id: 1,
            clip_id: Some(clip()),
            clip_label: None,
        })
    }

    fn report(playback: &ClipPlayback, now: Instant, cx: &mut TestAppContext) {
        cx.update(|cx| report_clip_playback(playback, now, cx));
    }

    fn claim(cx: &mut TestAppContext) -> Instant {
        cx.update(|cx| {
            cx.claim_pad_play(clip());
            cx.default_global::<PadPlays>().awaiting_outcome[&clip()]
        })
    }

    fn claim_at(clip_id: ClipId, at: Instant, cx: &mut TestAppContext) {
        cx.update(|cx| cx.default_global::<PadPlays>().claim(clip_id, at));
    }

    fn toasts(cx: &mut TestAppContext) -> Vec<(ToastKind, String)> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|t| (t.kind, t.message.to_string()))
                .collect()
        })
    }

    fn claim_aged_past_its_lifetime(cx: &mut TestAppContext) -> Instant {
        let base = Instant::now();
        claim_at(clip(), base, cx);
        base + PAD_CLAIM_LIFETIME
    }

    mod pad_claim {
        use super::*;

        #[gpui::test]
        fn suppresses_failure_toast(cx: &mut TestAppContext) {
            setup(cx);
            let now = claim(cx);

            report(&failed_air_horn(), now, cx);

            assert!(toasts(cx).is_empty());
        }

        #[gpui::test]
        fn covers_only_first_outcome(cx: &mut TestAppContext) {
            setup(cx);
            let now = claim(cx);

            report(&failed_air_horn(), now, cx);
            report(&failed_air_horn(), now, cx);

            assert_eq!(toasts(cx).len(), 1);
        }

        #[rstest]
        #[case::started(started as Playback)]
        #[case::finished(finished as Playback)]
        fn ends_on_outcome_so_later_failure_toasts(#[case] outcome: Playback) {
            in_test_app(move |cx| {
                setup(cx);
                let now = claim(cx);

                report(&outcome(), now, cx);
                report(&failed_air_horn(), now, cx);

                assert_eq!(toasts(cx).len(), 1);
            });
        }

        #[rstest]
        #[case::once(1)]
        #[case::twice(2)]
        fn release_lets_next_failure_toast(#[case] releases: usize) {
            in_test_app(move |cx| {
                setup(cx);
                let now = claim(cx);

                cx.update(|cx| {
                    for _ in 0..releases {
                        cx.release_pad_play(clip());
                    }
                });
                report(&failed_air_horn(), now, cx);

                assert_eq!(toasts(cx).len(), 1);
            });
        }

        #[gpui::test]
        fn release_of_unclaimed_clip_keeps_other_claims(cx: &mut TestAppContext) {
            setup(cx);
            let now = claim(cx);

            cx.update(|cx| cx.release_pad_play(other_clip()));
            report(&failed_air_horn(), now, cx);

            assert!(toasts(cx).is_empty());
        }

        #[rstest]
        #[case::unknown_clip(None)]
        #[case::other_clip(Some(OTHER_CLIP))]
        fn unrelated_failure_keeps_claim(#[case] unrelated: Option<&'static str>) {
            in_test_app(move |cx| {
                setup(cx);
                let now = claim(cx);
                let unrelated = unrelated.map(|id| id.parse().unwrap());

                report(&failed_for(unrelated, Some("Other")), now, cx);
                cx.update(|cx| cx.set_global(Toasts::new()));
                report(&failed_air_horn(), now, cx);

                assert!(toasts(cx).is_empty());
            });
        }

        #[gpui::test]
        fn expired_claim_lets_failure_toast(cx: &mut TestAppContext) {
            setup(cx);
            let now = claim_aged_past_its_lifetime(cx);

            report(&failed(Some("airhorn")), now, cx);

            assert_eq!(toasts(cx).len(), 1);
        }

        #[gpui::test]
        fn suppresses_failure_toast_one_millisecond_before_expiry(cx: &mut TestAppContext) {
            setup(cx);
            let base = Instant::now();
            claim_at(clip(), base, cx);

            report(
                &failed(Some("airhorn")),
                base + PAD_CLAIM_LIFETIME - Duration::from_millis(1),
                cx,
            );

            assert!(toasts(cx).is_empty());
        }

        #[gpui::test]
        fn new_claim_drops_expired_claims(cx: &mut TestAppContext) {
            setup(cx);
            let now = claim_aged_past_its_lifetime(cx);

            claim_at(other_clip(), now, cx);

            let held = cx.update(|cx| {
                cx.default_global::<PadPlays>()
                    .awaiting_outcome
                    .keys()
                    .copied()
                    .collect::<Vec<_>>()
            });
            assert_eq!(held, [other_clip()]);
        }
    }

    mod failure_toast {
        use super::*;

        #[gpui::test]
        fn names_clip_and_error_when_unclaimed(cx: &mut TestAppContext) {
            setup(cx);

            report(&failed_air_horn(), Instant::now(), cx);

            let shown = toasts(cx);
            assert_eq!(shown.len(), 1);
            let (kind, message) = &shown[0];
            assert!(matches!(kind, ToastKind::Error));
            assert!(message.contains("Air Horn"), "{message}");
            assert!(message.contains("device lost"), "{message}");
        }

        #[gpui::test]
        fn names_error_when_clip_label_missing(cx: &mut TestAppContext) {
            setup(cx);

            report(&failed(None), Instant::now(), cx);

            let shown = toasts(cx);
            assert_eq!(shown.len(), 1);
            assert!(shown[0].1.contains("device lost"), "{}", shown[0].1);
        }

        #[rstest]
        #[case::unknown_clip(None)]
        #[case::other_clip(Some(OTHER_CLIP))]
        fn shows_for_unclaimed_clip_while_another_is_claimed(
            #[case] unrelated: Option<&'static str>,
        ) {
            in_test_app(move |cx| {
                setup(cx);
                let now = claim(cx);
                let unrelated = unrelated.map(|id| id.parse().unwrap());

                report(&failed_for(unrelated, Some("Other")), now, cx);

                assert_eq!(toasts(cx).len(), 1);
            });
        }

        #[rstest]
        #[case::started(started as Playback)]
        #[case::finished(finished as Playback)]
        fn not_shown_for_successful_outcome(#[case] outcome: Playback) {
            in_test_app(move |cx| {
                setup(cx);

                report(&outcome(), Instant::now(), cx);

                assert!(toasts(cx).is_empty());
            });
        }
    }

    mod from_event {
        use super::*;

        fn announced_by(playback: &ClipPlayback, source: EventSource) -> Event {
            match playback.clone() {
                ClipPlayback::Started(started) => started.into_event(source, None),
                ClipPlayback::Finished(finished) => finished.into_event(source, None),
                ClipPlayback::Failed(failed) => failed.into_event(source, None),
            }
        }

        #[rstest]
        #[case::started(started as Playback)]
        #[case::finished(finished as Playback)]
        #[case::failed(failed_air_horn as Playback)]
        fn reads_audio_service_playback(#[case] playback: Playback) {
            let event = announced_by(&playback(), EventSource::Audio);

            assert_eq!(ClipPlayback::from_event(&event), Some(playback()));
        }

        #[rstest]
        fn ignores_playback_from_other_sources(
            #[values(
                EventSource::Core,
                EventSource::Rhai,
                EventSource::Http,
                EventSource::Server
            )]
            source: EventSource,
            #[values(started as Playback, finished as Playback, failed_air_horn as Playback)]
            playback: Playback,
        ) {
            let event = announced_by(&playback(), source);

            assert_eq!(ClipPlayback::from_event(&event), None);
        }
    }
}
