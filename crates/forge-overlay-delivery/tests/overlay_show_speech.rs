#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use crate::support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_events::EventSource;
use forge_overlay::config::{SHOW, SPEECH, SPEECH_VOICE};
use forge_overlay::motion::{EXIT, EXIT_MS, NO_MOTION};
use forge_overlay::{SampleContext, effective_overlay_config};
use forge_overlay_delivery::{
    OVERLAY_NAME_KEY, OVERLAY_SPEECH_FAILED_KIND, OverlayDispatch, OverlayFrameSink,
    OverlayReceivers, OverlaySampleSource, OverlaySendOptions, OverlayServiceHandle,
    OverlayServiceParts, SHOW_CEILING, SHOW_SPEECH_START_WAIT, SPEECH_FAILURE_ERROR_KEY,
    SPEECH_FAILURE_MESSAGE_KEY, ShowEnd, ShowTicket,
};
use forge_registry::CancelSignal;
use forge_speech_dispatch::{ShowSpeaker, ShowSpeech, SpeechStartSignal};
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo,
};
use forge_types::{ArgStack, EventId, MessageCode, MessageRef, Variant, VerbatimText};
use rstest::rstest;
use tokio::time::Instant;

const ALERT_KIND: &str = "overlay.alert";
const CHAT_KIND: &str = "overlay.chat";
const GOAL_KIND: &str = "overlay.goal";
const STAGE: &str = "stage-alert";
const HEADLINE_KEY: &str = "headline";
const COMMAND_KEY: &str = "command";
const REVEAL: &str = "reveal";
const ALERT_WINDOW: Duration =
    Duration::from_secs(forge_overlay::DEFAULT_DISPLAY_SECS.unsigned_abs());
const NEVER: Duration = Duration::from_secs(24 * 60 * 60);
const IDLE_TICK: Duration = Duration::from_millis(1);

#[derive(Debug, Clone)]
struct Frame {
    content: serde_json::Value,
    at: Duration,
}

struct TimedPage {
    started: Instant,
    frames: Mutex<Vec<Frame>>,
}

impl TimedPage {
    fn frames(&self) -> Vec<Frame> {
        self.frames.lock().unwrap().clone()
    }

    fn arrivals(&self) -> Vec<Duration> {
        self.frames()
            .into_iter()
            .filter(|frame| frame.content.get(HEADLINE_KEY).is_some())
            .map(|frame| frame.at)
            .collect()
    }

    fn reveals(&self) -> Vec<Frame> {
        self.frames()
            .into_iter()
            .filter(|frame| frame.content[COMMAND_KEY].as_str() == Some(REVEAL))
            .collect()
    }

    fn carries_speech(&self) -> Vec<bool> {
        self.frames()
            .iter()
            .map(|frame| frame.content.get(SPEECH).is_some())
            .collect()
    }
}

#[async_trait]
impl OverlayFrameSink for TimedPage {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        content: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        self.frames.lock().unwrap().push(Frame {
            content,
            at: self.started.elapsed(),
        });
        OverlayReceivers {
            sources: 1,
            preview_tabs: 0,
        }
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

#[derive(Debug, Clone, Copy)]
enum Speaks {
    Starts { after: Duration, lasts: Duration },
    FailsAtOnce,
    IgnoresCancel { starts: bool },
}

const NEVER_STARTS: Speaks = Speaks::Starts {
    after: NEVER,
    lasts: NEVER,
};

fn plays_for(lasts: Duration) -> Speaks {
    Speaks::Starts {
        after: Duration::ZERO,
        lasts,
    }
}

struct CountsDrops(Arc<AtomicUsize>);

impl Drop for CountsDrops {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone)]
struct Spoken {
    speech: ShowSpeech,
    at: Duration,
    cancelled: bool,
}

struct ScriptedSpeaker {
    started: Instant,
    speaks: Speaks,
    voice_check: Option<MessageRef>,
    spoken: Mutex<Vec<Spoken>>,
    abandoned: Arc<AtomicUsize>,
}

impl ScriptedSpeaker {
    fn spoken(&self) -> Vec<Spoken> {
        self.spoken.lock().unwrap().clone()
    }

    fn abandoned(&self) -> usize {
        self.abandoned.load(Ordering::SeqCst)
    }

    async fn until(
        &self,
        index: usize,
        span: Duration,
        cancel: &CancelSignal,
    ) -> Result<(), MessageRef> {
        tokio::select! {
            () = tokio::time::sleep(span) => Ok(()),
            () = cancel.cancelled() => {
                self.spoken.lock().unwrap()[index].cancelled = true;
                Err(MessageRef::new(MessageCode::from_static(
                    "speak",
                    "skipped_cancelled",
                )))
            }
        }
    }
}

#[async_trait]
impl ShowSpeaker for ScriptedSpeaker {
    fn check_voice(&self, _: &str) -> Result<(), MessageRef> {
        self.voice_check.clone().map_or(Ok(()), Err)
    }

    async fn speak_for_show(
        &self,
        speech: ShowSpeech,
        cancel: CancelSignal,
        started: SpeechStartSignal,
    ) -> Result<(), MessageRef> {
        let index = {
            let mut spoken = self.spoken.lock().unwrap();
            spoken.push(Spoken {
                speech,
                at: self.started.elapsed(),
                cancelled: false,
            });
            spoken.len() - 1
        };
        let (after, lasts) = match self.speaks {
            Speaks::FailsAtOnce => {
                return Err(MessageRef::new(MessageCode::from_static(
                    "speak",
                    "skipped_word_filter",
                )));
            }
            Speaks::IgnoresCancel { starts } => {
                let _abandoned = CountsDrops(Arc::clone(&self.abandoned));
                if starts {
                    started.mark_started();
                }
                std::future::pending::<()>().await;
                return Ok(());
            }
            Speaks::Starts { after, lasts } => (after, lasts),
        };
        self.until(index, after, &cancel).await?;
        started.mark_started();
        self.until(index, lasts, &cancel).await
    }
}

struct NeutralSamples;

#[async_trait]
impl OverlaySampleSource for NeutralSamples {
    async fn sample(&self, _: &OverlayId) -> SampleContext {
        SampleContext::neutral()
    }
}

fn exit(name: &str, ms: i64) -> OverlayConfig {
    OverlayConfig::from([
        (EXIT.to_owned(), Variant::String(name.to_owned())),
        (EXIT_MS.to_owned(), Variant::Int(ms)),
    ])
}

fn definition(kind_id: &str, motion: OverlayConfig) -> OverlayDefinition {
    let mut config = motion;
    config.insert(
        SPEECH_VOICE.to_owned(),
        Variant::String("  amy  ".to_owned()),
    );
    support::overlay_definition(STAGE, kind_id, config)
}

struct Harness {
    page: Arc<TimedPage>,
    speaker: Arc<ScriptedSpeaker>,
    service: OverlayServiceHandle,
    bus: Arc<EventBus>,
}

fn harness(kind_id: &str, speaks: Speaks) -> Harness {
    harness_leaving_by(kind_id, speaks, exit(NO_MOTION, 0))
}

fn harness_leaving_by(kind_id: &str, speaks: Speaks, motion: OverlayConfig) -> Harness {
    harness_checking_voice(kind_id, speaks, motion, None)
}

fn harness_checking_voice(
    kind_id: &str,
    speaks: Speaks,
    motion: OverlayConfig,
    voice_check: Option<MessageRef>,
) -> Harness {
    let stored = definition(kind_id, motion);
    let mut repo = MockOverlayRepo::new();
    repo.expect_get()
        .returning(move |id| Ok((id == &stored.id).then(|| stored.clone())));
    repo.expect_set_retained_content().returning(|_, _| Ok(()));
    repo.expect_get_retained_content().returning(|_| Ok(None));
    let page = Arc::new(TimedPage {
        started: Instant::now(),
        frames: Mutex::new(Vec::new()),
    });
    let speaker = Arc::new(ScriptedSpeaker {
        started: Instant::now(),
        speaks,
        voice_check,
        spoken: Mutex::new(Vec::new()),
        abandoned: Arc::default(),
    });
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let service = OverlayServiceHandle::new(OverlayServiceParts {
        default_root: std::path::PathBuf::new(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: forge_net::TaskOwner::new(),
        repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
        settings: Arc::new(MemorySettings::new()) as Arc<dyn SettingsRepo>,
        kinds: support::builtin_kinds(),
        bus: Arc::clone(&bus),
        frames: Arc::clone(&page) as Arc<dyn OverlayFrameSink>,
        media: None,
        speaker: Some(Arc::clone(&speaker) as Arc<dyn ShowSpeaker>),
        latest: None,
    });
    Harness {
        page,
        speaker,
        service,
        bus,
    }
}

fn spoken_show(text: &str) -> OverlayConfig {
    OverlayConfig::from([
        (HEADLINE_KEY.to_owned(), Variant::String(text.to_owned())),
        (SPEECH.to_owned(), Variant::String(format!("say {text}"))),
    ])
}

impl Harness {
    async fn dispatch_caused_by(&self, text: &str, caused_by: Option<EventId>) -> OverlayDispatch {
        self.service
            .send_to(
                &OverlayId::new(STAGE),
                &spoken_show(text),
                &ArgStack::new(),
                OverlaySendOptions {
                    duration_ms: None,
                    caused_by,
                },
            )
            .await
            .expect("a stored overlay of a shipped look accepts a send")
    }

    async fn dispatch(&self, text: &str) -> OverlayDispatch {
        self.dispatch_caused_by(text, None).await
    }

    async fn queue(&self, text: &str) -> ShowTicket {
        match self.dispatch(text).await {
            OverlayDispatch::Queued(ticket) => ticket,
            other => panic!("a transient show was not queued: {other:?}"),
        }
    }

    async fn play_two_shows(&self) {
        let head = self.queue("head").await;
        let next = self.queue("next").await;
        finished(head).await;
        finished(next).await;
    }

    async fn play_one_show(&self) {
        finished(self.queue("head").await).await;
    }

    async fn until_spoken(&self, count: usize) {
        tokio::time::timeout(NEVER, async {
            while self.speaker.spoken().len() < count {
                tokio::time::sleep(IDLE_TICK).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("speech {count} was never requested"));
    }

    async fn head_cut_at_ceiling(&self) {
        let head = self.queue("head").await;
        let _next = self.queue("next").await;
        finished(head).await;
        self.until_spoken(2).await;
    }
}

async fn finished(ticket: ShowTicket) -> ShowEnd {
    tokio::time::timeout(NEVER, ticket.finished())
        .await
        .expect("a queued show never ended, so its presenter is stuck or gone")
}

fn secs(count: u64) -> Duration {
    Duration::from_secs(count)
}

mod hold {
    use super::*;

    #[rstest]
    #[case::short_speech_at_once(Duration::ZERO, secs(2), ALERT_WINDOW)]
    #[case::long_speech_at_once(Duration::ZERO, secs(9), secs(9))]
    #[case::short_speech_starting_late(secs(3), secs(1), secs(3) + ALERT_WINDOW)]
    #[case::long_speech_starting_late(secs(3), secs(9), secs(12))]
    #[case::speech_starting_past_window(secs(9), secs(1), secs(9) + ALERT_WINDOW)]
    #[tokio::test(start_paused = true)]
    async fn started_show_holds_page_for_longer_of_window_and_speech_from_speech_start(
        #[case] after: Duration,
        #[case] lasts: Duration,
        #[case] next_show_at: Duration,
    ) {
        let harness = harness(ALERT_KIND, Speaks::Starts { after, lasts });

        harness.play_two_shows().await;

        assert_eq!(harness.page.arrivals()[1], next_show_at);
    }

    #[rstest]
    #[case::window_ends_show(secs(2), ALERT_WINDOW + Duration::from_millis(800))]
    #[case::speech_ends_show(secs(9), secs(9) + Duration::from_millis(800))]
    #[tokio::test(start_paused = true)]
    async fn exit_tail_follows_whichever_ends_show(
        #[case] lasts: Duration,
        #[case] next_show_at: Duration,
    ) {
        let harness = harness_leaving_by(ALERT_KIND, plays_for(lasts), exit("shatter", 800));

        harness.play_two_shows().await;

        assert_eq!(harness.page.arrivals()[1], next_show_at);
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_shows_speech_is_requested_when_its_show_reaches_page() {
        let harness = harness(ALERT_KIND, plays_for(secs(1)));

        let first = harness.queue("first").await;
        let second = harness.queue("second").await;
        finished(first).await;
        finished(second).await;

        assert_eq!(
            harness
                .speaker
                .spoken()
                .into_iter()
                .map(|spoken| (spoken.speech.text, spoken.at))
                .collect::<Vec<_>>(),
            vec![
                ("say first".to_owned(), Duration::ZERO),
                ("say second".to_owned(), ALERT_WINDOW),
            ]
        );
    }
}

mod ceiling {
    use super::*;

    fn speech_running_past_ceiling() -> Harness {
        harness(
            ALERT_KIND,
            Speaks::Starts {
                after: secs(5),
                lasts: NEVER,
            },
        )
    }

    #[tokio::test(start_paused = true)]
    async fn ends_show_counted_from_its_head() {
        let harness = speech_running_past_ceiling();

        harness.head_cut_at_ceiling().await;

        assert_eq!(harness.page.arrivals()[1], SHOW_CEILING);
    }

    #[tokio::test(start_paused = true)]
    async fn cancels_speech_still_playing() {
        let harness = speech_running_past_ceiling();

        harness.head_cut_at_ceiling().await;

        assert!(harness.speaker.spoken()[0].cancelled);
    }

    #[tokio::test(start_paused = true)]
    async fn frees_lane_from_speech_ignoring_cancel() {
        let harness = harness(ALERT_KIND, Speaks::IgnoresCancel { starts: true });

        harness.head_cut_at_ceiling().await;

        assert!(harness.page.arrivals()[1] >= SHOW_CEILING);
    }

    #[tokio::test(start_paused = true)]
    async fn aborts_speech_ignoring_cancel() {
        let harness = harness(ALERT_KIND, Speaks::IgnoresCancel { starts: true });

        harness.head_cut_at_ceiling().await;

        assert_eq!(harness.speaker.abandoned(), 1);
    }
}

mod silent {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn speech_that_starts_reveals_no_silent_show() {
        let harness = harness(
            ALERT_KIND,
            Speaks::Starts {
                after: secs(3),
                lasts: secs(1),
            },
        );

        harness.play_two_shows().await;

        assert!(harness.page.reveals().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn unstarted_speech_ignoring_cancel_is_aborted() {
        let harness = harness(ALERT_KIND, Speaks::IgnoresCancel { starts: false });

        harness.play_one_show().await;

        assert_eq!(harness.speaker.abandoned(), 1);
    }

    #[rstest]
    #[case::speech_fails_at_once(Speaks::FailsAtOnce, Duration::ZERO)]
    #[case::speech_never_starts(NEVER_STARTS, SHOW_SPEECH_START_WAIT)]
    #[tokio::test(start_paused = true)]
    async fn unspoken_show_is_revealed_once_when_speech_is_given_up(
        #[case] speaks: Speaks,
        #[case] revealed_at: Duration,
    ) {
        let harness = harness(ALERT_KIND, speaks);

        harness.play_one_show().await;

        assert_eq!(
            harness
                .page
                .reveals()
                .iter()
                .map(|frame| frame.at)
                .collect::<Vec<_>>(),
            vec![revealed_at]
        );
    }

    #[rstest]
    #[case::speech_fails_at_once(Speaks::FailsAtOnce, Duration::ZERO)]
    #[case::speech_never_starts(NEVER_STARTS, SHOW_SPEECH_START_WAIT)]
    #[tokio::test(start_paused = true)]
    async fn unspoken_show_keeps_whole_window_after_reveal(
        #[case] speaks: Speaks,
        #[case] revealed_at: Duration,
    ) {
        let harness = harness(ALERT_KIND, speaks);

        harness.play_two_shows().await;

        assert_eq!(harness.page.arrivals()[1], revealed_at + ALERT_WINDOW);
    }

    #[tokio::test(start_paused = true)]
    async fn speech_not_started_within_wait_is_withdrawn() {
        let harness = harness(ALERT_KIND, NEVER_STARTS);

        harness.play_one_show().await;

        assert!(harness.speaker.spoken()[0].cancelled);
    }

    #[tokio::test(start_paused = true)]
    async fn reveal_names_its_show() {
        let harness = harness(ALERT_KIND, NEVER_STARTS);

        harness.play_one_show().await;

        assert_eq!(
            harness.page.reveals()[0].content[SHOW].as_str(),
            Some(harness.speaker.spoken()[0].speech.show.as_str())
        );
    }
}

mod speech_request {
    use super::*;

    async fn spoken_once() -> (Harness, ShowSpeech) {
        let harness = harness(ALERT_KIND, plays_for(secs(1)));
        harness.play_one_show().await;
        let speech = harness.speaker.spoken().remove(0).speech;
        (harness, speech)
    }

    #[tokio::test(start_paused = true)]
    async fn show_frame_carries_speech_token() {
        let (harness, speech) = spoken_once().await;

        assert_eq!(
            harness.page.frames()[0].content[SHOW].as_str(),
            Some(speech.show.as_str())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn targets_showing_overlay() {
        let (_harness, speech) = spoken_once().await;

        assert_eq!(speech.overlay.as_str(), STAGE);
    }

    #[tokio::test(start_paused = true)]
    async fn uses_trimmed_overlay_voice() {
        let (_harness, speech) = spoken_once().await;

        assert_eq!(speech.voice.as_deref(), Some("amy"));
    }

    #[rstest]
    #[case::chat(CHAT_KIND)]
    #[case::goal(GOAL_KIND)]
    #[tokio::test(start_paused = true)]
    async fn look_applying_on_arrival_is_not_held_for_speech(#[case] kind: &str) {
        let harness = harness(kind, plays_for(NEVER));

        let dispatch = harness.dispatch("line").await;

        assert!(
            matches!(dispatch, OverlayDispatch::Applied(_)),
            "{dispatch:?}"
        );
    }

    #[rstest]
    #[case::chat(CHAT_KIND)]
    #[case::goal(GOAL_KIND)]
    #[tokio::test(start_paused = true)]
    async fn look_applying_on_arrival_speaks_at_once(#[case] kind: &str) {
        let harness = harness(kind, plays_for(NEVER));

        harness.dispatch("line").await;
        harness.until_spoken(1).await;

        assert_eq!(harness.speaker.spoken()[0].at, Duration::ZERO);
    }
}

mod speech_text {
    use super::*;

    async fn test_fired(kind: &str) -> (Harness, OverlayConfig) {
        let harness = harness(kind, plays_for(secs(1)));
        let stored = definition(kind, exit(NO_MOTION, 0));
        let kinds = support::builtin_kinds();
        let sample = effective_overlay_config(kinds.get(kind).unwrap(), &stored.config);
        let fired = harness
            .service
            .test_fire_sample(&stored.id, &sample, &NeutralSamples)
            .await
            .expect("every shipped look can be test-fired");
        (harness, fired.content)
    }

    #[rstest]
    #[case::alert(ALERT_KIND)]
    #[case::chat(CHAT_KIND)]
    #[case::goal(GOAL_KIND)]
    #[tokio::test(start_paused = true)]
    async fn never_reaches_page_with_sent_show(#[case] kind: &str) {
        let harness = harness(kind, plays_for(secs(1)));

        if let OverlayDispatch::Queued(ticket) = harness.dispatch("secret").await {
            finished(ticket).await;
        }

        assert_eq!(harness.page.carries_speech(), [false]);
    }

    #[rstest]
    #[case::alert(ALERT_KIND)]
    #[case::chat(CHAT_KIND)]
    #[case::goal(GOAL_KIND)]
    #[tokio::test(start_paused = true)]
    async fn never_reaches_page_with_test_fire(#[case] kind: &str) {
        let (harness, _) = test_fired(kind).await;

        assert_eq!(harness.page.carries_speech(), [false]);
    }

    #[rstest]
    #[case::alert(ALERT_KIND)]
    #[case::chat(CHAT_KIND)]
    #[case::goal(GOAL_KIND)]
    #[tokio::test(start_paused = true)]
    async fn is_left_out_of_test_fire_content(#[case] kind: &str) {
        let (_, content) = test_fired(kind).await;

        assert!(!content.contains_key(SPEECH));
    }
}

mod voice_check {
    use super::*;

    fn voice_not_installed() -> MessageRef {
        MessageRef::new(MessageCode::from_static("core", "voice_not_installed"))
            .with_arg("voice", VerbatimText::new("piper/amy"))
    }

    async fn sent_with_missing_voice(kind: &str, trigger: EventId) -> Harness {
        let harness = harness_checking_voice(
            kind,
            plays_for(secs(1)),
            exit(NO_MOTION, 0),
            Some(voice_not_installed()),
        );
        if let OverlayDispatch::Queued(ticket) =
            harness.dispatch_caused_by("tip", Some(trigger)).await
        {
            finished(ticket).await;
        }
        tokio::time::sleep(IDLE_TICK).await;
        harness
    }

    #[rstest]
    #[case::alert(ALERT_KIND)]
    #[case::chat(CHAT_KIND)]
    #[tokio::test(start_paused = true)]
    async fn missing_voice_show_is_not_spoken(#[case] kind: &str) {
        let harness = sent_with_missing_voice(kind, EventId::new()).await;

        assert!(harness.speaker.spoken().is_empty());
    }

    #[rstest]
    #[case::alert(ALERT_KIND)]
    #[case::chat(CHAT_KIND)]
    #[tokio::test(start_paused = true)]
    async fn missing_voice_show_is_still_shown(#[case] kind: &str) {
        let harness = sent_with_missing_voice(kind, EventId::new()).await;

        assert_eq!(harness.page.frames().len(), 1);
    }

    #[rstest]
    #[case::alert(ALERT_KIND)]
    #[case::chat(CHAT_KIND)]
    #[tokio::test(start_paused = true)]
    async fn missing_voice_reports_one_failure_event(#[case] kind: &str) {
        let trigger = EventId::new();
        let harness = sent_with_missing_voice(kind, trigger).await;

        let failures: Vec<_> = harness
            .bus
            .recent(16)
            .into_iter()
            .filter(|event| event.kind == OVERLAY_SPEECH_FAILED_KIND)
            .map(|event| {
                (
                    event.source,
                    event.caused_by,
                    event.payload[OVERLAY_NAME_KEY].clone(),
                    event.payload[SPEECH_FAILURE_ERROR_KEY].clone(),
                    event.payload[SPEECH_FAILURE_MESSAGE_KEY].clone(),
                )
            })
            .collect();
        assert_eq!(
            failures,
            vec![(
                EventSource::Core,
                Some(trigger),
                serde_json::json!(STAGE),
                serde_json::json!("core.voice_not_installed"),
                serde_json::json!(voice_not_installed()),
            )]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn installed_voice_reports_no_speech_failure() {
        let harness = harness(ALERT_KIND, plays_for(secs(1)));

        harness.play_one_show().await;

        assert!(
            harness
                .bus
                .recent(16)
                .iter()
                .all(|event| event.kind != OVERLAY_SPEECH_FAILED_KIND)
        );
    }
}
