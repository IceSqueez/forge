use forge_components::design_rems;
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_components::{
    ActivePresentation, Density, FONT_XS, ForgePalette, Icon, KeyActivated, Radius, Spacing,
    fmt_clock, icon, radius, scaled, spacing, tr,
};
use forge_soundboard::{ClipAvailability, PlayOutcome, SoundboardError};
use forge_types::ClipId;
use gpui::{AnyElement, ClickEvent, Context, div, prelude::*, px};

use super::pads::{PlaybackProgress, SoundboardPads};
use crate::clip_playback::PadPlayClaims;
use forge_form_kit::failure_message;
use forge_ui_base::PresenceGate;

const STOP_ALL_ICON_GAP: gpui::Pixels = px(5.0);

const TICK_INTERVAL: Duration = Duration::from_millis(100);
const STOP_ICON: gpui::Rems = design_rems(12.0);

impl SoundboardPads {
    fn has_active_playback(&self) -> bool {
        !self.playing.is_empty()
    }

    pub(super) fn ensure_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticking || !self.has_active_playback() {
            return;
        }
        self.ticking = true;
        let mut presence = PresenceGate::of(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK_INTERVAL).await;
                presence.until_visible().await;
                let keep_going = this.update(cx, |this, cx| {
                    if this.has_active_playback() {
                        cx.notify();
                        true
                    } else {
                        this.ticking = false;
                        false
                    }
                });
                match keep_going {
                    Ok(true) => continue,
                    _ => break,
                }
            }
        })
        .detach();
    }

    pub(super) fn toggle_play(&mut self, id: ClipId, cx: &mut Context<Self>) {
        if self.playing.contains_key(&id) {
            self.handles.player.stop(id);
            self.playing.remove(&id);
            cx.notify();
            return;
        }
        let Some(clip) = self.clips.iter().find(|c| c.id == id) else {
            return;
        };
        let known = clip.duration_secs;
        self.error = None;
        cx.claim_pad_play(id);
        self.playing.insert(
            id,
            PlaybackProgress {
                play_id: None,
                started_at: Instant::now(),
                duration_secs: known.map(f64::from),
                looped: clip.loop_playback,
            },
        );
        self.ensure_ticker(cx);
        cx.notify();

        let player_play = Arc::clone(&self.handles.player);
        let player_dur = Arc::clone(&self.handles.player);
        let rt = self.handles.rt_handle.clone();
        cx.spawn(async move |this, cx| {
            let reply =
                forge_ui_base::on_runtime(&rt, async move { player_play.play(id, None).await });
            let Ok(result) = reply.await else {
                return;
            };
            let settled_silently = play_settled_without_outcome(&result);
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| {
                if settled_silently {
                    cx.release_pad_play(id);
                }
                match &result {
                    Err(error) => this.on_play_error(id, error, cx),
                    Ok(_) if settled_silently => this.clear_ended_play(id, None, cx),
                    Ok(_) => {}
                }
            });
            if result.is_err() {
                return;
            }
            if known.is_none() {
                rt.spawn(async move {
                    if let Err(error) = player_dur.ensure_clip_duration(id).await {
                        tracing::warn!(%error, "clip duration could not be measured");
                    }
                });
            }
        })
        .detach();
    }

    fn on_play_error(&mut self, id: ClipId, error: &SoundboardError, cx: &mut Context<Self>) {
        self.playing.remove(&id);
        if let Some(availability) = availability_after_play_error(error) {
            self.availability.insert(id, availability);
        }
        let message = failure_message(error);
        self.error = Some(tr!("soundboard_playback_error_prefix", error = message.as_str()).into());
        cx.notify();
    }

    pub(super) fn clear_ended_play(
        &mut self,
        id: ClipId,
        play_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if progress_tracks_play(self.playing.get(&id), play_id) {
            self.playing.remove(&id);
            cx.notify();
        }
    }

    fn stop_all(&mut self, cx: &mut Context<Self>) {
        self.handles.player.stop_all();
        self.playing.clear();
        cx.notify();
    }

    pub(super) fn render_subheader_right(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("sb-stop-all")
            .flex()
            .items_center()
            .gap(scaled(STOP_ALL_ICON_GAP, density))
            .cursor_pointer()
            .py(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Xs, density))
            .rounded(radius(Radius::Sm))
            .hover(|s| s.bg(palette.surface_overlay))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop_all(cx)))
            .child(icon(Icon::PlayerStop, STOP_ICON, palette.danger))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.danger)
                    .child(tr!("soundboard_stop_all")),
            )
            .into_any_element()
    }
}

fn availability_after_play_error(error: &SoundboardError) -> Option<ClipAvailability> {
    match error {
        SoundboardError::SourceMissing(_) => Some(ClipAvailability::Missing),
        _ => None,
    }
}

fn play_settled_without_outcome(result: &Result<PlayOutcome, SoundboardError>) -> bool {
    match result {
        Ok(PlayOutcome::Started) => false,
        Ok(PlayOutcome::BoardDisabled | PlayOutcome::StoppedBeforeStart) => true,
        Err(
            SoundboardError::SourceMissing(_)
            | SoundboardError::Audio(_)
            | SoundboardError::TaskFailed,
        ) => false,
        Err(
            SoundboardError::ClipNotFound(_)
            | SoundboardError::SourceNotLocal(_)
            | SoundboardError::ImportRefused(_)
            | SoundboardError::Storage(_)
            | SoundboardError::MasterVolumeNotSaved(_),
        ) => true,
    }
}

fn progress_tracks_play(progress: Option<&PlaybackProgress>, play_id: Option<u64>) -> bool {
    progress.is_some_and(|progress| progress.play_id == play_id)
}

pub(super) fn readout_total(
    clip_secs: Option<f32>,
    progress: Option<&PlaybackProgress>,
) -> Option<f64> {
    match progress {
        Some(p) if p.looped => None,
        Some(p) => p.duration_secs,
        None => clip_secs.map(f64::from),
    }
    .filter(|d| *d > 0.0)
}

pub(super) fn time_readout(elapsed_secs: f64, total_secs: Option<f64>) -> String {
    match total_secs {
        Some(total) => {
            let total = total.round();
            format!(
                "{}/{}",
                fmt_clock(elapsed_secs.clamp(0.0, total) as u64),
                fmt_clock(total as u64)
            )
        }
        None => fmt_clock(elapsed_secs.max(0.0) as u64),
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::MediaRefusal;
    use rstest::rstest;

    use super::*;

    fn progress(duration_secs: Option<f64>, looped: bool) -> PlaybackProgress {
        PlaybackProgress {
            play_id: None,
            started_at: Instant::now(),
            duration_secs,
            looped,
        }
    }

    fn entry(play_id: Option<u64>) -> Option<PlaybackProgress> {
        Some(PlaybackProgress {
            play_id,
            ..progress(None, false)
        })
    }

    fn disk_busy() -> SoundboardError {
        SoundboardError::Storage(forge_storage::StorageError::Connection {
            reason: "disk is busy".to_owned(),
        })
    }

    fn unsupported_import() -> SoundboardError {
        SoundboardError::ImportRefused(MediaRefusal::Unsupported {
            label: "notes.txt".to_owned(),
        })
    }

    fn no_device() -> SoundboardError {
        SoundboardError::Audio(forge_audio::AudioError::NoDefaultDevice)
    }

    mod progress_tracks_play {
        use super::*;

        #[rstest]
        #[case::no_entry(None, Some(1), false)]
        #[case::older_play_finished(entry(Some(2)), Some(1), false)]
        #[case::same_play(entry(Some(2)), Some(2), true)]
        #[case::optimistic_entry(entry(None), None, true)]
        #[case::optimistic_entry_vs_started_play(entry(None), Some(1), false)]
        #[case::started_entry_vs_optimistic_play(entry(Some(2)), None, false)]
        fn tracks_only_play_owning_entry(
            #[case] progress: Option<PlaybackProgress>,
            #[case] play_id: Option<u64>,
            #[case] expected: bool,
        ) {
            assert_eq!(progress_tracks_play(progress.as_ref(), play_id), expected);
        }
    }

    mod time_readout {
        use super::*;

        #[rstest]
        #[case::start(0.0, 23.0, "0:00/0:23")]
        #[case::floors_elapsed(12.9, 30.0, "0:12/0:30")]
        #[case::floors_elapsed_below_minute(59.9, 120.0, "0:59/2:00")]
        #[case::rounds_total_down(10.0, 23.4, "0:10/0:23")]
        #[case::rounds_total_up(10.0, 23.6, "0:10/0:24")]
        fn formats_elapsed_of_total(
            #[case] elapsed: f64,
            #[case] total: f64,
            #[case] expected: &str,
        ) {
            assert_eq!(time_readout(elapsed, Some(total)), expected);
        }

        #[rstest]
        #[case::past_total(24.0, 23.0, "0:23/0:23")]
        #[case::past_rounded_up_total(99.0, 23.6, "0:24/0:24")]
        #[case::at_total(23.0, 23.0, "0:23/0:23")]
        fn clamps_elapsed_to_rounded_total(
            #[case] elapsed: f64,
            #[case] total: f64,
            #[case] expected: &str,
        ) {
            assert_eq!(time_readout(elapsed, Some(total)), expected);
        }

        #[rstest]
        #[case::zero(0.0, "0:00")]
        #[case::floors_below_minute(59.9, "0:59")]
        #[case::whole_minute(60.0, "1:00")]
        #[case::past_minute(75.9, "1:15")]
        fn shows_elapsed_alone_without_total(#[case] elapsed: f64, #[case] expected: &str) {
            assert_eq!(time_readout(elapsed, None), expected);
        }
    }

    mod readout_total {
        use super::*;

        #[rstest]
        #[case::whole_seconds(Some(23.0_f32), Some(23.0_f64))]
        #[case::sub_second(Some(0.5), Some(0.5))]
        #[case::zero_length(Some(0.0), None)]
        #[case::unknown(None, None)]
        fn takes_clip_duration_when_idle(
            #[case] clip_secs: Option<f32>,
            #[case] expected: Option<f64>,
        ) {
            assert_eq!(readout_total(clip_secs, None), expected);
        }

        #[rstest]
        #[case::known_duration(Some(12.0), false, Some(12.0))]
        #[case::unknown_duration(None, false, None)]
        #[case::looped(Some(30.0), true, None)]
        #[case::zero_duration(Some(0.0), false, None)]
        fn ignores_clip_duration_while_playing(
            #[case] duration_secs: Option<f64>,
            #[case] looped: bool,
            #[case] expected: Option<f64>,
        ) {
            let live = progress(duration_secs, looped);

            assert_eq!(readout_total(Some(23.0), Some(&live)), expected);
        }
    }

    mod availability_after_play_error {
        use super::*;

        #[test]
        fn marks_row_missing_when_source_vanished() {
            let error = SoundboardError::SourceMissing("Fanfare".to_owned());

            assert_eq!(
                availability_after_play_error(&error),
                Some(ClipAvailability::Missing)
            );
        }

        #[rstest]
        #[case::clip_gone(SoundboardError::ClipNotFound("01J0".to_owned()))]
        #[case::import_refused(unsupported_import())]
        #[case::storage(disk_busy())]
        #[case::task_failed(SoundboardError::TaskFailed)]
        #[case::audio(no_device())]
        fn keeps_row_state_for_other_errors(#[case] error: SoundboardError) {
            assert_eq!(availability_after_play_error(&error), None);
        }
    }

    mod play_settled_without_outcome {
        use super::*;

        #[rstest]
        #[case::board_disabled(Ok(PlayOutcome::BoardDisabled))]
        #[case::stopped_before_start(Ok(PlayOutcome::StoppedBeforeStart))]
        #[case::clip_gone(Err(SoundboardError::ClipNotFound("01J0".to_owned())))]
        #[case::storage(Err(disk_busy()))]
        #[case::import_refused(Err(unsupported_import()))]
        fn holds_when_player_settled_without_event(
            #[case] result: Result<PlayOutcome, SoundboardError>,
        ) {
            assert!(play_settled_without_outcome(&result));
        }

        #[rstest]
        #[case::started(Ok(PlayOutcome::Started))]
        #[case::source_missing(Err(SoundboardError::SourceMissing("Fanfare".to_owned())))]
        #[case::audio(Err(no_device()))]
        #[case::task_failed(Err(SoundboardError::TaskFailed))]
        fn fails_when_event_reports_outcome(#[case] result: Result<PlayOutcome, SoundboardError>) {
            assert!(!play_settled_without_outcome(&result));
        }
    }
}
