#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use crate::common;
use crate::common::stub_provider::StubProvider;
use forge_events::test_support::NullPublisher;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_events::Event;
use forge_overlay::config::{SHOW, SPEECH, SPEECH_VOICE};
use forge_overlay::motion::{EXIT, EXIT_MS, NO_MOTION};
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_overlay::{OverlayKindRegistry, register_builtin_kinds};
use forge_overlay_delivery::{
    OVERLAY_NAME_KEY, OVERLAY_SPEECH_FAILED_KIND, OverlayDispatch, OverlayFrameSink,
    OverlayReceivers, OverlayServiceHandle, OverlayServiceParts, SHOW_CEILING,
    SHOW_SPEECH_START_WAIT, SPEECH_FAILURE_ERROR_KEY, SPEECH_FAILURE_MESSAGE_KEY, ShowEnd,
    ShowTicket,
};
use forge_registry::{CancelSignal, RunContext, SubActionRunner};
use forge_runtime::{FrozenRuntime, RuntimeWiringParts};
use forge_speech_dispatch::{
    ShowSpeaker, ShowSpeech, SpeakingViewer, SpeechOrigin, SpeechStartSignal,
};
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo,
};
use forge_types::{
    ArgStack, EventId, MessageCode, MessageRef, SubActionConfig, SubActionOutcome, Variant,
    VerbatimText,
};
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
const RUNTIME_IDLE_TICK: Duration = Duration::from_millis(1);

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

struct CountsDrops(Arc<AtomicUsize>);

impl Drop for CountsDrops {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn plays_for(lasts: Duration) -> Speaks {
    Speaks::Starts {
        after: Duration::ZERO,
        lasts,
    }
}

const NEVER_STARTS: Speaks = Speaks::Starts {
    after: NEVER,
    lasts: NEVER,
};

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

impl ScriptedSpeaker {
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

fn exit(name: &str, ms: i64) -> OverlayConfig {
    OverlayConfig::from([
        (EXIT.to_owned(), Variant::String(name.to_owned())),
        (EXIT_MS.to_owned(), Variant::Int(ms)),
    ])
}

fn definition(kind_id: &str, voice: &str, motion: OverlayConfig) -> OverlayDefinition {
    let mut config = motion;
    config.insert(SPEECH_VOICE.to_owned(), Variant::String(voice.to_owned()));
    common::overlay_definition(STAGE, STAGE, kind_id, config)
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
    let stored = definition(kind_id, "  amy  ", motion);
    let mut repo = MockOverlayRepo::new();
    repo.expect_get()
        .returning(move |id| Ok((id == &stored.id).then(|| stored.clone())));
    repo.expect_set_retained_content().returning(|_, _| Ok(()));
    repo.expect_get_retained_content().returning(|_| Ok(None));
    let settings = MemorySettings::new();

    let mut kinds = OverlayKindRegistry::new();
    register_builtin_kinds(&mut kinds).expect("the builtin overlay kinds register");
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
        settings: Arc::new(settings) as Arc<dyn SettingsRepo>,
        kinds: Arc::new(kinds),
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

async fn wired_stage(kind_id: &str, speaks: Speaks) -> (Harness, FrozenRuntime) {
    let stored = definition(kind_id, "  amy  ", exit(NO_MOTION, 0));
    let mut provider = StubProvider::idle();
    provider
        .overlay()
        .expect_get()
        .returning(move |id| Ok((id == &stored.id).then(|| stored.clone())));
    provider
        .overlay()
        .expect_set_retained_content()
        .returning(|_, _| Ok(()));
    provider
        .overlay()
        .expect_get_retained_content()
        .returning(|_| Ok(None));
    let page = Arc::new(TimedPage {
        started: Instant::now(),
        frames: Mutex::new(Vec::new()),
    });
    let speaker = Arc::new(ScriptedSpeaker {
        started: Instant::now(),
        speaks,
        voice_check: None,
        spoken: Mutex::new(Vec::new()),
        abandoned: Arc::default(),
    });
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let runtime = common::frozen_runtime(RuntimeWiringParts {
        paths: forge_paths::AppPaths::at(std::env::temp_dir().join("forge-tests")),
        config: forge_engine::EngineTunables::default(),
        date_names: forge_bus::DateNamesHandle::default(),
        overlay_speech: Some(Arc::clone(&speaker) as Arc<dyn ShowSpeaker>),
        overlay_frames: Arc::clone(&page) as Arc<dyn OverlayFrameSink>,
        ..common::wiring_parts(Arc::new(provider), Arc::clone(&bus)).await
    })
    .await;
    let harness = Harness {
        page,
        speaker,
        service: runtime.overlays.clone(),
        bus,
    };
    (harness, runtime)
}

fn send_step(runtime: &FrozenRuntime) -> &dyn SubActionRunner {
    runtime
        .sub_action_registry
        .get(OVERLAY_SEND_KIND_ID)
        .expect("the core steps carry the overlay send step")
}

fn spoken_show(text: &str) -> OverlayConfig {
    OverlayConfig::from([
        (HEADLINE_KEY.to_owned(), Variant::String(text.to_owned())),
        (SPEECH.to_owned(), Variant::String(format!("say {text}"))),
    ])
}

impl Harness {
    async fn dispatch(&self, text: &str) -> OverlayDispatch {
        self.service
            .send_to(
                &OverlayId::new(STAGE),
                &spoken_show(text),
                &ArgStack::new(),
                forge_overlay_delivery::OverlaySendOptions::default(),
            )
            .await
            .expect("a stored overlay of a shipped look accepts a send")
    }

    async fn queue(&self, text: &str) -> ShowTicket {
        match self.dispatch(text).await {
            OverlayDispatch::Queued(ticket) => ticket,
            OverlayDispatch::Applied(delivery) => {
                panic!("a transient show was applied at once ({delivery:?}) instead of queued")
            }
            OverlayDispatch::Withheld => panic!("a transient show was withheld instead of queued"),
        }
    }

    async fn until_spoken(&self, count: usize) {
        for _ in 0..1_000 {
            if self.speaker.spoken().len() >= count {
                return;
            }
            tokio::time::sleep(RUNTIME_IDLE_TICK).await;
        }
        panic!("speech {count} was never requested");
    }
}

async fn finished(ticket: ShowTicket) -> ShowEnd {
    tokio::time::timeout(NEVER, ticket.finished())
        .await
        .expect("a queued show never ended, so its presenter is stuck or gone")
}

#[tokio::test(start_paused = true)]
async fn a_waiting_shows_speech_is_requested_only_when_that_show_reaches_the_page() {
    let harness = harness(ALERT_KIND, plays_for(Duration::from_secs(1)));

    let first = harness.queue("first").await;
    let second = harness.queue("second").await;
    finished(first).await;
    finished(second).await;

    let requested: Vec<(String, Duration)> = harness
        .speaker
        .spoken()
        .into_iter()
        .map(|spoken| (spoken.speech.text, spoken.at))
        .collect();
    assert_eq!(
        requested,
        vec![
            ("say first".to_owned(), Duration::ZERO),
            ("say second".to_owned(), ALERT_WINDOW),
        ],
        "a queued show's speech was read before its show was on the page"
    );
}

#[tokio::test(start_paused = true)]
async fn a_started_show_is_held_for_its_window_or_speech_counted_from_the_speech_start() {
    let secs = Duration::from_secs;
    for (starts_after, lasts, next_show_at) in [
        (Duration::ZERO, secs(2), ALERT_WINDOW),
        (Duration::ZERO, secs(9), secs(9)),
        (secs(3), secs(1), secs(3) + ALERT_WINDOW),
        (secs(3), secs(9), secs(12)),
        (secs(9), secs(1), secs(9) + ALERT_WINDOW),
    ] {
        let harness = harness(
            ALERT_KIND,
            Speaks::Starts {
                after: starts_after,
                lasts,
            },
        );

        let head = harness.queue("head").await;
        let next = harness.queue("next").await;
        finished(head).await;
        finished(next).await;

        assert_eq!(
            (harness.page.arrivals()[1], harness.page.reveals().len()),
            (next_show_at, 0),
            "speech starting after {starts_after:?} and lasting {lasts:?} ended the show at the \
             wrong moment, or the show was also revealed silently"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_exit_tail_follows_whichever_of_window_or_speech_ends_the_show() {
    let secs = Duration::from_secs;
    let tail = Duration::from_millis(800);
    for (lasts, next_show_at) in [(secs(2), ALERT_WINDOW + tail), (secs(9), secs(9) + tail)] {
        let harness = harness_leaving_by(
            ALERT_KIND,
            Speaks::Starts {
                after: Duration::ZERO,
                lasts,
            },
            exit("shatter", 800),
        );

        let head = harness.queue("head").await;
        let next = harness.queue("next").await;
        finished(head).await;
        finished(next).await;

        assert_eq!(
            harness.page.arrivals()[1],
            next_show_at,
            "speech lasting {lasts:?} released the lane without, or before, the exit tail"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn speech_still_playing_at_the_ceiling_is_cancelled_and_the_show_ends_there() {
    let harness = harness(
        ALERT_KIND,
        Speaks::Starts {
            after: Duration::from_secs(5),
            lasts: NEVER,
        },
    );

    let head = harness.queue("head").await;
    let next = harness.queue("next").await;
    finished(head).await;
    harness.until_spoken(2).await;

    let first = &harness.speaker.spoken()[0];
    assert_eq!(
        (harness.page.arrivals()[1], first.cancelled),
        (SHOW_CEILING, true),
        "the ceiling was not counted from the head of the show, or the speech was not cut there"
    );
    drop(next);
}

#[tokio::test(start_paused = true)]
async fn speech_that_ignores_its_cancel_at_the_ceiling_is_aborted_and_frees_the_lane() {
    let harness = harness(ALERT_KIND, Speaks::IgnoresCancel { starts: true });

    let head = harness.queue("head").await;
    let next = harness.queue("next").await;
    finished(head).await;
    harness.until_spoken(2).await;

    assert!(
        harness.page.arrivals()[1] >= SHOW_CEILING,
        "the next show arrived before the ceiling ended the first"
    );
    assert_eq!(harness.speaker.abandoned.load(Ordering::SeqCst), 1);
    drop(next);
}

#[tokio::test(start_paused = true)]
async fn speech_that_never_starts_and_ignores_its_cancel_is_aborted_and_the_show_goes_on() {
    let harness = harness(ALERT_KIND, Speaks::IgnoresCancel { starts: false });

    let ticket = harness.queue("head").await;
    finished(ticket).await;

    assert_eq!(harness.speaker.abandoned.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_show_whose_speech_never_starts_is_revealed_silently_for_its_whole_window() {
    for (speaks, revealed_at) in [
        (Speaks::FailsAtOnce, Duration::ZERO),
        (NEVER_STARTS, SHOW_SPEECH_START_WAIT),
    ] {
        let harness = harness(ALERT_KIND, speaks);

        let head = harness.queue("head").await;
        let next = harness.queue("next").await;
        finished(head).await;
        finished(next).await;

        let frames = harness.page.frames();
        let next_at = frames
            .iter()
            .rposition(|frame| frame.content.get(HEADLINE_KEY).is_some())
            .expect("the next show reached the page");
        let reveals: Vec<Duration> = frames[..next_at]
            .iter()
            .filter(|frame| frame.content[COMMAND_KEY].as_str() == Some(REVEAL))
            .map(|frame| frame.at)
            .collect();
        assert_eq!(
            (reveals, frames[next_at].at),
            (vec![revealed_at], revealed_at + ALERT_WINDOW),
            "{speaks:?}: the page was not told to reveal the show once, when its speech was given \
             up, with the whole window after it"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn speech_not_started_within_the_wait_is_withdrawn_and_the_reveal_names_its_show() {
    let harness = harness(ALERT_KIND, NEVER_STARTS);

    let head = harness.queue("head").await;
    finished(head).await;

    let spoken = harness.speaker.spoken().remove(0);
    let reveal = harness.page.reveals().remove(0);
    assert_eq!(
        (spoken.cancelled, reveal.content[SHOW].as_str()),
        (true, Some(spoken.speech.show.as_str())),
        "speech that never began (a paused or backed-up queue) was left queued, or the reveal \
         frame named another show"
    );
}

#[tokio::test(start_paused = true)]
async fn the_show_frame_carries_the_same_token_as_its_speech() {
    let harness = harness(ALERT_KIND, plays_for(Duration::from_secs(1)));

    finished(harness.queue("head").await).await;

    let spoken = harness.speaker.spoken().remove(0).speech;
    let frame = harness.page.frames().remove(0);
    assert_eq!(
        (
            frame.content[SHOW].as_str(),
            spoken.overlay.as_str(),
            spoken.voice.as_deref(),
        ),
        (Some(spoken.show.as_str()), STAGE, Some("amy")),
        "the show and its speech cannot be joined on the page, or the speech targets the wrong \
         overlay or voice"
    );
}

#[tokio::test(start_paused = true)]
async fn an_overlay_step_attributes_its_show_speech_to_the_viewer_and_event_that_ran_it() {
    let (harness, runtime) = wired_stage(ALERT_KIND, plays_for(Duration::from_secs(1))).await;
    let runner = send_step(&runtime);
    let step = SubActionConfig::from([
        (
            OVERLAY_TARGET_KEY.to_owned(),
            Variant::String(STAGE.to_owned()),
        ),
        ("wait_for_show".to_owned(), Variant::Bool(false)),
        (HEADLINE_KEY.to_owned(), Variant::String("tip".to_owned())),
        (
            SPEECH.to_owned(),
            Variant::String("thanks %user_name%".to_owned()),
        ),
    ]);
    let donor = ArgStack::new()
        .set("user_id".to_owned(), Variant::String("UC7x".to_owned()))
        .set("user_name".to_owned(), Variant::String("Aurora".to_owned()))
        .set(
            "user_platform".to_owned(),
            Variant::String("youtube".to_owned()),
        );
    let ctx = RunContext::leaf(&donor, 0, EventId::new(), &NullPublisher);

    let (telemetry, _) = runner.execute(&step, &ctx).await;
    harness.until_spoken(1).await;

    assert!(matches!(telemetry.outcome, SubActionOutcome::Success));
    assert_eq!(
        harness.speaker.spoken().remove(0).speech.origin,
        SpeechOrigin {
            viewer: Some(SpeakingViewer {
                platform: "youtube".to_owned(),
                id: "UC7x".to_owned(),
                name: "Aurora".to_owned(),
            }),
            caused_by: Some(ctx.parent_event_id),
            ..Default::default()
        }
    );
}

#[tokio::test(start_paused = true)]
async fn speech_text_never_reaches_the_page_for_any_look() {
    for kind in [ALERT_KIND, CHAT_KIND, GOAL_KIND] {
        let harness = harness(kind, plays_for(Duration::from_secs(1)));

        if let OverlayDispatch::Queued(ticket) = harness.dispatch("secret").await {
            finished(ticket).await;
        }
        let fired = harness
            .service
            .test_fire_sample(
                &OverlayId::new(STAGE),
                &common::sample_of(&definition(kind, "  amy  ", exit(NO_MOTION, 0))),
                &common::NeutralSamples,
            )
            .await
            .expect("every shipped look can be test-fired");

        let frames = harness.page.frames();
        assert!(
            frames.len() == 2
                && frames
                    .iter()
                    .all(|frame| frame.content.get(SPEECH).is_none())
                && !fired.content.contains_key(SPEECH),
            "a {kind} page received the speech text: {frames:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_look_that_applies_on_arrival_speaks_at_once_without_holding_the_page() {
    for kind in [CHAT_KIND, GOAL_KIND] {
        let harness = harness(kind, plays_for(NEVER));

        let dispatch = harness.dispatch("line").await;
        harness.until_spoken(1).await;

        assert!(
            matches!(dispatch, OverlayDispatch::Applied(_))
                && harness.speaker.spoken()[0].at == Duration::ZERO,
            "a {kind} send was held for its speech, or its speech was never requested"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_show_whose_voice_is_not_installed_is_shown_silently_and_its_failure_is_reported() {
    let missing = MessageRef::new(MessageCode::from_static("core", "voice_not_installed"))
        .with_arg("voice", VerbatimText::new("piper/amy"));
    for kind in [ALERT_KIND, CHAT_KIND] {
        let harness = harness_checking_voice(
            kind,
            plays_for(Duration::from_secs(1)),
            exit(NO_MOTION, 0),
            Some(missing.clone()),
        );
        let trigger = EventId::new();

        let dispatch = harness
            .service
            .send_to(
                &OverlayId::new(STAGE),
                &spoken_show("tip"),
                &ArgStack::new(),
                forge_overlay_delivery::OverlaySendOptions {
                    duration_ms: None,
                    caused_by: Some(trigger),
                },
            )
            .await
            .expect("a stored overlay of a shipped look accepts a send");
        if let OverlayDispatch::Queued(ticket) = dispatch {
            finished(ticket).await;
        }
        tokio::time::sleep(RUNTIME_IDLE_TICK).await;

        let failures: Vec<Event> = harness
            .bus
            .recent(16)
            .into_iter()
            .filter(|event| event.kind == OVERLAY_SPEECH_FAILED_KIND)
            .collect();
        assert!(
            harness.speaker.spoken().is_empty() && harness.page.frames().len() == 1,
            "a {kind} show with a missing voice was spoken {:?} or not shown {:?}",
            harness.speaker.spoken(),
            harness.page.frames()
        );
        assert!(
            failures.len() == 1
                && failures[0].source == forge_events::EventSource::Core
                && failures[0].caused_by == Some(trigger)
                && failures[0].payload[OVERLAY_NAME_KEY] == STAGE
                && failures[0].payload[SPEECH_FAILURE_ERROR_KEY] == "core.voice_not_installed"
                && failures[0].payload[SPEECH_FAILURE_MESSAGE_KEY]
                    == serde_json::json!(
                        MessageRef::new(MessageCode::from_static("core", "voice_not_installed"))
                            .with_arg("voice", VerbatimText::new("piper/amy"))
                    ),
            "a {kind} show reported its missing voice as {failures:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_show_with_an_installed_voice_reports_no_speech_failure() {
    let harness = harness(ALERT_KIND, plays_for(Duration::from_secs(1)));

    finished(harness.queue("tip").await).await;

    assert!(
        harness
            .bus
            .recent(16)
            .iter()
            .all(|event| event.kind != OVERLAY_SPEECH_FAILED_KIND),
        "a show whose voice passed the check reported a speech failure"
    );
}

#[tokio::test(start_paused = true)]
async fn the_copy_the_sub_actions_reach_shares_one_show_queue_with_the_copy_the_ui_holds() {
    let (harness, runtime) = wired_stage(ALERT_KIND, plays_for(Duration::from_secs(1))).await;
    let id = OverlayId::new(STAGE);
    let step = SubActionConfig::from([
        (
            OVERLAY_TARGET_KEY.to_owned(),
            Variant::String(STAGE.to_owned()),
        ),
        ("wait_for_show".to_owned(), Variant::Bool(false)),
        (
            HEADLINE_KEY.to_owned(),
            Variant::String("second".to_owned()),
        ),
    ]);
    let stack = ArgStack::new();
    let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

    let first = harness.queue("first").await;
    harness.until_spoken(1).await;
    let (telemetry, _) = send_step(&runtime).execute(&step, &ctx).await;
    let waiting_seen_by_the_ui = harness.service.pending_shows(&id);
    finished(first).await;

    assert_eq!(
        (telemetry.outcome, waiting_seen_by_the_ui),
        (SubActionOutcome::Success, 1),
        "a show sent through the step did not queue behind the running show"
    );
}
