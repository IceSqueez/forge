use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;

use crate::error::AudioError;
use crate::pcm::wave::encode_wave;
use crate::remote::{
    ClipMediaType, PlaybackCorrelation, RemoteAudioDestination, RemoteClip, RemoteCommand,
    RemoteDelivery, RemoteDestinationId, RemoteFailure, RemoteVerdict,
};
use crate::sink::AudioSink;
use crate::sink::playback::{ControlSnapshot, ControlledPlayback, PlaybackControl};
use forge_speech_types::PcmBuffer;
use forge_types::RemoteClipId;

const WATCHDOG_SLACK: Duration = Duration::from_secs(45);
const WATCHDOG_CEILING: Duration = Duration::from_secs(360);
const MAX_REASON_CHARS: usize = 200;
const SINGLE_PLAYER: usize = 1;

pub struct RemoteSink {
    destination: Arc<dyn RemoteAudioDestination>,
    destination_id: RemoteDestinationId,
    correlation: Option<PlaybackCorrelation>,
}

impl RemoteSink {
    pub fn new(
        destination: Arc<dyn RemoteAudioDestination>,
        destination_id: RemoteDestinationId,
    ) -> Self {
        Self {
            destination,
            destination_id,
            correlation: None,
        }
    }

    pub(crate) fn correlated(self, correlation: PlaybackCorrelation) -> Self {
        Self {
            correlation: Some(correlation),
            ..self
        }
    }
}

#[async_trait]
impl AudioSink for RemoteSink {
    async fn start(&self, buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
        let duration_ms = buffer.duration_ms();
        let clip = RemoteClip {
            bytes: encode_wave(&buffer),
            media_type: ClipMediaType::Wave,
            duration_ms,
            correlation: self.correlation.clone(),
        };

        let RemoteDelivery {
            clip_id,
            live_players,
        } = self.destination.deliver(&self.destination_id, clip).await?;

        if let Err(refusal) = admit(&self.destination_id, live_players) {
            push(
                self.destination.as_ref(),
                &self.destination_id,
                &clip_id,
                RemoteCommand::Stop,
            )
            .await;
            return Err(refusal);
        }

        if live_players > SINGLE_PLAYER {
            tracing::warn!(
                destination = %self.destination_id,
                live_players,
                "more than one audio page is live, so every one of them plays this clip"
            );
        }

        let controls = Controls::new();
        let control = Arc::clone(&controls.control);
        let budget = watchdog_budget(duration_ms);
        let clip = LiveClip {
            destination: Arc::clone(&self.destination),
            destination_id: self.destination_id.clone(),
            clip_id,
            controls,
        };

        tokio::spawn(observe_controls(clip.clone(), budget));

        let completion = settle_clip(
            StopUnlessSettled {
                clip,
                settled: false,
            },
            budget,
            live_players,
        );
        Ok(ControlledPlayback::new(control, completion))
    }
}

#[derive(Clone)]
struct Controls {
    control: Arc<PlaybackControl>,
    stop_sent: Arc<AtomicBool>,
}

impl Controls {
    fn new() -> Self {
        Self {
            control: PlaybackControl::new(),
            stop_sent: Arc::new(AtomicBool::new(false)),
        }
    }

    fn claim_stop(&self) -> bool {
        !self.stop_sent.swap(true, Ordering::AcqRel)
    }
}

#[derive(Clone)]
struct LiveClip {
    destination: Arc<dyn RemoteAudioDestination>,
    destination_id: RemoteDestinationId,
    clip_id: RemoteClipId,
    controls: Controls,
}

impl LiveClip {
    async fn push(&self, command: RemoteCommand) {
        push(
            self.destination.as_ref(),
            &self.destination_id,
            &self.clip_id,
            command,
        )
        .await;
    }
}

struct StopUnlessSettled {
    clip: LiveClip,
    settled: bool,
}

impl Drop for StopUnlessSettled {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let controls = &self.clip.controls;
        controls.control.stop();
        if !controls.claim_stop() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let clip = self.clip.clone();
        runtime.spawn(async move { clip.push(RemoteCommand::Stop).await });
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ControlState {
    stopped: bool,
    held: bool,
}

enum RemoteSettlement {
    Finished,
    Degraded(RemoteFailure),
    Failed(AudioError),
}

async fn observe_controls(clip: LiveClip, budget: Duration) {
    tokio::select! {
        () = run_out(&clip.controls, budget) => {}
        () = forward_commands(&clip) => {}
    }
}

async fn forward_commands(clip: &LiveClip) {
    let controls = &clip.controls;
    let mut sent = ControlState::default();
    let mut seen = ControlSnapshot::default();

    loop {
        let now = controls.control.changed_from(seen).await;
        seen = now;
        let observed = ControlState {
            stopped: now.stopped,
            held: now.paused,
        };

        if let Some(command) = next_command(sent, observed) {
            if command == RemoteCommand::Stop && !controls.claim_stop() {
                return;
            }
            sent = applied(sent, command);
            clip.push(command).await;
        }

        if sent.stopped || now.finished || controls.stop_sent.load(Ordering::Acquire) {
            return;
        }
    }
}

async fn run_out(controls: &Controls, budget: Duration) {
    let ceiling = Instant::now() + WATCHDOG_CEILING;
    let mut remaining = budget;
    let mut seen = controls.control.snapshot();

    loop {
        let left_on_the_wall = ceiling.saturating_duration_since(Instant::now());
        if remaining.is_zero() || left_on_the_wall.is_zero() {
            return;
        }
        let held = seen.paused;
        let wait = if held {
            left_on_the_wall
        } else {
            remaining.min(left_on_the_wall)
        };
        let started = Instant::now();

        tokio::select! {
            () = tokio::time::sleep(wait) => {
                if !held {
                    remaining = remaining.saturating_sub(wait);
                }
            }
            now = controls.control.changed_from(seen) => {
                if !held {
                    remaining = remaining.saturating_sub(started.elapsed());
                }
                seen = now;
            }
        }
    }
}

async fn settle_clip(
    mut guard: StopUnlessSettled,
    budget: Duration,
    live_players: usize,
) -> Result<(), AudioError> {
    let settlement = {
        let clip = &guard.clip;
        tokio::select! {
            verdict = clip.destination.verdict(&clip.clip_id) => {
                settle(clip.controls.control.is_stopped(), verdict)
            }
            () = run_out(&clip.controls, budget) => {
                RemoteSettlement::Degraded(RemoteFailure::NoVerdict)
            }
        }
    };
    guard.clip.controls.control.finish();
    guard.settled = true;

    match settlement {
        RemoteSettlement::Finished => Ok(()),
        RemoteSettlement::Degraded(reason) => {
            tracing::warn!(
                destination = %guard.clip.destination_id,
                live_players,
                reason = %reason,
                "remote audio route is degraded; the clip counts as played"
            );
            Ok(())
        }
        RemoteSettlement::Failed(e) => Err(e),
    }
}

async fn push(
    destination: &dyn RemoteAudioDestination,
    destination_id: &RemoteDestinationId,
    clip_id: &RemoteClipId,
    command: RemoteCommand,
) {
    if let Err(e) = destination.control(destination_id, clip_id, command).await {
        tracing::warn!(
            destination = %destination_id,
            command = ?command,
            error = %e,
            "remote audio command did not reach the destination"
        );
    }
}

fn admit(destination_id: &RemoteDestinationId, live_players: usize) -> Result<(), AudioError> {
    if live_players == 0 {
        return Err(AudioError::NoRemoteListener {
            destination: destination_id.to_string(),
        });
    }
    Ok(())
}

fn next_command(sent: ControlState, observed: ControlState) -> Option<RemoteCommand> {
    if sent.stopped {
        return None;
    }
    if observed.stopped {
        return Some(RemoteCommand::Stop);
    }
    match (observed.held, sent.held) {
        (true, false) => Some(RemoteCommand::Pause),
        (false, true) => Some(RemoteCommand::Resume),
        _ => None,
    }
}

fn applied(sent: ControlState, command: RemoteCommand) -> ControlState {
    match command {
        RemoteCommand::Stop => ControlState {
            stopped: true,
            ..sent
        },
        RemoteCommand::Pause => ControlState { held: true, ..sent },
        RemoteCommand::Resume => ControlState {
            held: false,
            ..sent
        },
    }
}

fn watchdog_budget(duration_ms: u64) -> Duration {
    Duration::from_millis(duration_ms)
        .saturating_add(WATCHDOG_SLACK)
        .min(WATCHDOG_CEILING)
}

fn settle(stopped: bool, verdict: Result<RemoteVerdict, AudioError>) -> RemoteSettlement {
    if stopped {
        return RemoteSettlement::Finished;
    }
    match verdict {
        Ok(RemoteVerdict::Played) => RemoteSettlement::Finished,
        Ok(RemoteVerdict::Unknown { reason }) => RemoteSettlement::Degraded(bounded(reason)),
        Ok(RemoteVerdict::Refused { reason }) => {
            RemoteSettlement::Failed(AudioError::RemoteDestination(bounded(reason)))
        }
        Err(e) => RemoteSettlement::Failed(e),
    }
}

fn bounded(failure: RemoteFailure) -> RemoteFailure {
    match failure {
        RemoteFailure::PageRefused(reason) => RemoteFailure::PageRefused(
            reason
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_REASON_CHARS)
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use rstest::rstest;
    use tokio::sync::{Notify, mpsc};

    use super::*;
    use crate::pcm::wave::tests::parse_header;

    const DESTINATION: &str = "audio-overlay";
    const CLIP: &str = "clip-cap-3Kd8QmPr";
    const PAGE_REFUSAL: &str = "the browser rejected the play attempt";
    const TRANSPORT_FAULT: &str = "the overlay channel closed mid-clip";
    const CLOCK_RATE_HZ: u32 = 1_000;
    const QUIET: Duration = Duration::from_secs(5);
    const TIMING_TOLERANCE: Duration = Duration::from_millis(50);

    enum Report {
        Now(RemoteVerdict),
        Never,
        OnStop(RemoteVerdict),
        WhenTold(RemoteVerdict),
        Fails(String),
    }

    struct FakePage {
        live_players: usize,
        report: Report,
        commands: mpsc::UnboundedSender<RemoteCommand>,
        delivered: Mutex<Vec<(Vec<u8>, u64)>>,
        verdict_calls: AtomicUsize,
        stopped: Notify,
        told: Notify,
    }

    impl FakePage {
        fn new(
            live_players: usize,
            report: Report,
        ) -> (Arc<Self>, mpsc::UnboundedReceiver<RemoteCommand>) {
            let (commands, rx) = mpsc::unbounded_channel();
            let page = Arc::new(Self {
                live_players,
                report,
                commands,
                delivered: Mutex::new(Vec::new()),
                verdict_calls: AtomicUsize::new(0),
                stopped: Notify::new(),
                told: Notify::new(),
            });
            (page, rx)
        }

        fn verdict_calls(&self) -> usize {
            self.verdict_calls.load(Ordering::Relaxed)
        }

        fn first_delivery(&self) -> Option<(Vec<u8>, u64)> {
            self.delivered.lock().unwrap().first().cloned()
        }
    }

    #[async_trait]
    impl RemoteAudioDestination for FakePage {
        async fn deliver(
            &self,
            _destination: &RemoteDestinationId,
            clip: RemoteClip,
        ) -> Result<RemoteDelivery, AudioError> {
            self.delivered
                .lock()
                .unwrap()
                .push((clip.bytes, clip.duration_ms));
            Ok(RemoteDelivery {
                clip_id: RemoteClipId::new(CLIP),
                live_players: self.live_players,
            })
        }

        async fn control(
            &self,
            _destination: &RemoteDestinationId,
            _clip_id: &RemoteClipId,
            command: RemoteCommand,
        ) -> Result<(), AudioError> {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.commands.send(command);
            if command == RemoteCommand::Stop {
                self.stopped.notify_one();
            }
            Ok(())
        }

        async fn verdict(&self, _clip_id: &RemoteClipId) -> Result<RemoteVerdict, AudioError> {
            self.verdict_calls.fetch_add(1, Ordering::Relaxed);
            match &self.report {
                Report::Now(verdict) => Ok(verdict.clone()),
                Report::Never => std::future::pending().await,
                Report::OnStop(verdict) => {
                    self.stopped.notified().await;
                    Ok(verdict.clone())
                }
                Report::WhenTold(verdict) => {
                    self.told.notified().await;
                    Ok(verdict.clone())
                }
                Report::Fails(reason) => Err(AudioError::RemoteDestination(
                    RemoteFailure::PageRefused(reason.clone()),
                )),
            }
        }
    }

    fn sink(page: &Arc<FakePage>) -> RemoteSink {
        let destination: Arc<dyn RemoteAudioDestination> = page.clone();
        RemoteSink::new(destination, RemoteDestinationId::new(DESTINATION))
    }

    fn clip_of(duration_ms: u64) -> PcmBuffer {
        PcmBuffer::new(vec![0; duration_ms as usize], CLOCK_RATE_HZ, 1)
    }

    async fn finish(sink: RemoteSink, buffer: PcmBuffer) -> Result<(), AudioError> {
        sink.start(buffer).await?.await
    }

    async fn next_pushed(rx: &mut mpsc::UnboundedReceiver<RemoteCommand>) -> Option<RemoteCommand> {
        tokio::time::timeout(QUIET, rx.recv()).await.ok().flatten()
    }

    fn refused_by_page() -> Report {
        Report::Now(RemoteVerdict::Refused {
            reason: RemoteFailure::PageRefused(PAGE_REFUSAL.to_owned()),
        })
    }

    fn refused_on_stop() -> Report {
        Report::OnStop(RemoteVerdict::Refused {
            reason: RemoteFailure::PageRefused(PAGE_REFUSAL.to_owned()),
        })
    }

    fn is_page_refusal(outcome: &Result<(), AudioError>, expected: &str) -> bool {
        matches!(
            outcome,
            Err(AudioError::RemoteDestination(RemoteFailure::PageRefused(reason))) if reason == expected
        )
    }

    mod start {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn refuses_without_waiting_for_verdict_when_no_page_listens() {
            let (page, _rx) = FakePage::new(0, Report::Never);

            let refusal = sink(&page).start(clip_of(20)).await.err();

            assert!(
                matches!(
                    &refusal,
                    Some(AudioError::NoRemoteListener { destination })
                        if destination == DESTINATION
                ),
                "got {refusal:?}"
            );
            assert_eq!(page.verdict_calls(), 0);
        }

        #[rstest]
        #[case::one_page(1)]
        #[case::two_pages(2)]
        #[case::seven_pages(7)]
        #[tokio::test(start_paused = true)]
        async fn plays_clip_for_any_live_player_count(#[case] live_players: usize) {
            let (page, _rx) = FakePage::new(live_players, Report::Now(RemoteVerdict::Played));

            let outcome = finish(sink(&page), clip_of(20)).await;

            assert!(outcome.is_ok(), "got {outcome:?}");
        }

        #[tokio::test(start_paused = true)]
        async fn page_refusal_fails_clip_with_page_reason() {
            let (page, _rx) = FakePage::new(1, refused_by_page());

            let outcome = finish(sink(&page), clip_of(20)).await;

            assert!(is_page_refusal(&outcome, PAGE_REFUSAL), "got {outcome:?}");
        }

        #[rstest]
        #[case::strips_control_characters("a\nb\tc\u{7}d".to_owned(), "abcd".to_owned())]
        #[case::keeps_reason_at_cap("x".repeat(MAX_REASON_CHARS), "x".repeat(MAX_REASON_CHARS))]
        #[case::caps_reason_one_over("y".repeat(MAX_REASON_CHARS + 1), "y".repeat(MAX_REASON_CHARS))]
        #[case::caps_multibyte_reason_by_chars(
            "ф".repeat(MAX_REASON_CHARS + 1),
            "ф".repeat(MAX_REASON_CHARS),
        )]
        #[tokio::test(start_paused = true)]
        async fn bounds_hostile_refusal_reason(#[case] raw: String, #[case] expected: String) {
            let (page, _rx) = FakePage::new(
                1,
                Report::Now(RemoteVerdict::Refused {
                    reason: RemoteFailure::PageRefused(raw),
                }),
            );

            let outcome = finish(sink(&page), clip_of(20)).await;

            assert!(is_page_refusal(&outcome, &expected), "got {outcome:?}");
        }

        #[tokio::test(start_paused = true)]
        async fn unknown_verdict_finishes_clip() {
            let (page, _rx) = FakePage::new(
                1,
                Report::Now(RemoteVerdict::Unknown {
                    reason: RemoteFailure::NoVerdict,
                }),
            );

            let outcome = finish(sink(&page), clip_of(20)).await;

            assert!(outcome.is_ok(), "got {outcome:?}");
        }

        #[tokio::test(start_paused = true)]
        async fn unreachable_verdict_fails_clip() {
            let (page, _rx) = FakePage::new(1, Report::Fails(TRANSPORT_FAULT.to_owned()));

            let outcome = finish(sink(&page), clip_of(20)).await;

            assert!(
                is_page_refusal(&outcome, TRANSPORT_FAULT),
                "got {outcome:?}"
            );
        }

        #[rstest]
        #[case::empty_clip(0, WATCHDOG_SLACK)]
        #[case::four_second_clip(4_000, WATCHDOG_SLACK + Duration::from_secs(4))]
        #[case::clip_past_ceiling(400_000, WATCHDOG_CEILING)]
        #[tokio::test(start_paused = true)]
        async fn silent_page_settles_at_duration_plus_slack_capped_at_ceiling(
            #[case] duration_ms: u64,
            #[case] expected: Duration,
        ) {
            let (page, _rx) = FakePage::new(1, Report::Never);
            let started = tokio::time::Instant::now();

            let outcome = finish(sink(&page), clip_of(duration_ms)).await;
            let waited = started.elapsed();

            assert!(outcome.is_ok(), "got {outcome:?}");
            assert!(
                waited >= expected && waited < expected + TIMING_TOLERANCE,
                "waited {waited:?}, expected {expected:?}"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn delivers_clip_unconverted_with_its_real_length() {
            let (page, _rx) = FakePage::new(1, Report::Now(RemoteVerdict::Played));
            let buffer = PcmBuffer::new(vec![9; 96], 48_000, 2);
            let expected = (buffer.sample_rate, buffer.channels, buffer.duration_ms());

            finish(sink(&page), buffer).await.unwrap();

            let (bytes, announced_ms) = page.first_delivery().unwrap();
            let header = parse_header(&bytes);
            assert_eq!(
                (header.sample_rate, header.channels, announced_ms),
                expected
            );
        }
    }

    mod control {
        use super::*;

        #[derive(Debug, Clone, Copy)]
        enum StopVia {
            Playback,
            Handle,
        }

        #[tokio::test(start_paused = true)]
        async fn stop_finishes_clip_cleanly_before_watchdog() {
            let (page, _rx) = FakePage::new(1, refused_on_stop());
            let playback = sink(&page).start(clip_of(4_000)).await.unwrap();

            playback.stop();
            let started = tokio::time::Instant::now();
            let outcome = playback.await;
            let waited = started.elapsed();

            assert!(outcome.is_ok(), "got {outcome:?}");
            assert!(waited <= TIMING_TOLERANCE * 2, "waited {waited:?}");
        }

        #[rstest]
        #[case::playback(StopVia::Playback)]
        #[case::handle(StopVia::Handle)]
        #[tokio::test(start_paused = true)]
        async fn stop_pushes_one_stop_command(#[case] via: StopVia) {
            let (page, mut rx) = FakePage::new(1, refused_on_stop());
            let playback = sink(&page).start(clip_of(4_000)).await.unwrap();

            match via {
                StopVia::Playback => playback.stop(),
                StopVia::Handle => playback.handle().stop(),
            }

            assert_one_stop_then_quiet(&mut rx).await;
        }

        #[tokio::test(start_paused = true)]
        async fn pause_then_resume_reach_page_in_order() {
            let (page, mut rx) = FakePage::new(1, Report::Never);
            let playback = sink(&page).start(clip_of(4_000)).await.unwrap();

            playback.pause();
            let held = next_pushed(&mut rx).await;
            playback.resume();
            let released = next_pushed(&mut rx).await;

            assert_eq!(
                (held, released),
                (Some(RemoteCommand::Pause), Some(RemoteCommand::Resume))
            );
        }

        #[tokio::test(start_paused = true)]
        async fn late_stop_after_clip_settled_reaches_nobody() {
            let (page, mut rx) = FakePage::new(1, Report::Now(RemoteVerdict::Played));
            let playback = sink(&page).start(clip_of(4_000)).await.unwrap();
            let handle = playback.handle();
            assert!(playback.await.is_ok());
            assert_eq!(next_pushed(&mut rx).await, None);

            handle.stop();

            assert_eq!(next_pushed(&mut rx).await, None);
        }

        #[tokio::test(start_paused = true)]
        async fn paused_time_does_not_count_toward_watchdog() {
            let (page, _rx) = FakePage::new(
                1,
                Report::WhenTold(RemoteVerdict::Refused {
                    reason: RemoteFailure::PageRefused(PAGE_REFUSAL.to_owned()),
                }),
            );
            let playback = sink(&page).start(clip_of(20)).await.unwrap();
            let handle = playback.handle();
            handle.pause();
            let settling = tokio::spawn(playback);

            tokio::time::sleep(watchdog_budget(20) * 2).await;
            handle.resume();
            page.told.notify_one();
            let outcome = settling.await.unwrap();

            assert!(is_page_refusal(&outcome, PAGE_REFUSAL), "got {outcome:?}");
        }

        #[tokio::test(start_paused = true)]
        async fn resume_after_pause_longer_than_watchdog_reaches_page() {
            let (page, mut rx) = FakePage::new(1, Report::Never);
            let playback = sink(&page).start(clip_of(20)).await.unwrap();
            playback.pause();
            assert_eq!(next_pushed(&mut rx).await, Some(RemoteCommand::Pause));
            tokio::time::sleep(watchdog_budget(20) * 2).await;

            playback.resume();

            assert_eq!(next_pushed(&mut rx).await, Some(RemoteCommand::Resume));
        }

        #[tokio::test(start_paused = true)]
        async fn held_clip_settles_at_wall_clock_ceiling() {
            let (page, _rx) = FakePage::new(1, Report::Never);
            let playback = sink(&page).start(clip_of(20)).await.unwrap();
            playback.pause();
            let started = tokio::time::Instant::now();

            let Ok(outcome) = tokio::time::timeout(WATCHDOG_CEILING * 2, playback).await else {
                panic!("a held clip must not wait forever");
            };
            let waited = started.elapsed();

            assert!(outcome.is_ok(), "got {outcome:?}");
            assert!(
                waited >= WATCHDOG_CEILING && waited < WATCHDOG_CEILING + TIMING_TOLERANCE,
                "waited {waited:?}"
            );
        }
    }

    async fn assert_one_stop_then_quiet(rx: &mut mpsc::UnboundedReceiver<RemoteCommand>) {
        let pushed = (next_pushed(rx).await, next_pushed(rx).await);
        assert_eq!(pushed, (Some(RemoteCommand::Stop), None));
    }

    mod drop_playback {
        use super::*;

        #[rstest]
        #[case::never_awaited(false, false)]
        #[case::awaiting_verdict(false, true)]
        #[case::stopped_in_same_step(true, true)]
        #[tokio::test(start_paused = true)]
        async fn stops_unsettled_clip_on_page_once(
            #[case] stop_first: bool,
            #[case] poll_first: bool,
        ) {
            let (page, mut rx) = FakePage::new(1, Report::Never);
            let mut playback = sink(&page).start(clip_of(4_000)).await.unwrap();
            if poll_first {
                let parked = tokio::time::timeout(TIMING_TOLERANCE / 2, &mut playback).await;
                assert!(parked.is_err(), "the clip settled on its own");
            }
            if stop_first {
                playback.stop();
            }

            drop(playback);

            assert_one_stop_then_quiet(&mut rx).await;
        }

        #[rstest]
        #[case::untouched(false, false)]
        #[case::stopped_in_same_step(true, false)]
        #[case::after_stop_reached_page(true, true)]
        #[tokio::test(start_paused = true)]
        async fn fan_out_stops_remote_leg_once(
            #[case] stop_first: bool,
            #[case] stop_lands_before_drop: bool,
        ) {
            let (page, mut rx) = FakePage::new(1, Report::Never);
            let fan_out = crate::sink::fan_out::FanOutSink::new(vec![
                Arc::new(sink(&page)) as Arc<dyn AudioSink>,
                Arc::new(crate::sink::NullSink),
            ]);
            let playback = fan_out.start(clip_of(4_000)).await.unwrap();
            if stop_first {
                playback.stop();
            }
            let mut pushed = Vec::new();
            if stop_lands_before_drop {
                pushed.extend(next_pushed(&mut rx).await);
            }

            drop(playback);

            while let Some(command) = next_pushed(&mut rx).await {
                pushed.push(command);
            }
            assert_eq!(pushed, [RemoteCommand::Stop]);
        }
    }
}
