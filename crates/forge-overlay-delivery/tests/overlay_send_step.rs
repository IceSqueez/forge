#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use crate::support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_events::test_support::NullPublisher;
use forge_overlay::config::{SPEECH, SPEECH_VOICE};
use forge_overlay::motion::{DEFAULT_EXIT_MS, EXIT, EXIT_MS, NO_MOTION};
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_overlay_delivery::{
    OverlayDispatch, OverlayFrameSink, OverlayReceivers, OverlaySendOptions, OverlayServiceHandle,
    OverlayServiceParts, ShowEnd, ShowTicket, register_overlay_sub_actions,
};
use forge_registry::{
    CancelSignal, OVERLAY_OPTIONS_KEY, RunContext, StepCardDetail, SubActionRegistry,
};
use forge_speech_dispatch::{
    ShowSpeaker, ShowSpeech, SpeakingViewer, SpeechOrigin, SpeechStartSignal,
};
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo,
};
use forge_types::{
    ArgStack, EventId, MessageRef, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant,
};
use rstest::rstest;
use tokio::time::Instant;

const ALERT_KIND: &str = "overlay.alert";
const CHAT_KIND: &str = "overlay.chat";
const STAGE: &str = "stage-alert";
const HEADLINE_KEY: &str = "headline";
const WAIT_KEY: &str = "wait_for_show";
const DURATION_KEY: &str = "duration_seconds";
const IDLE_TICK: Duration = Duration::from_millis(1);
const ALERT_WINDOW: Duration =
    Duration::from_secs(forge_overlay::DEFAULT_DISPLAY_SECS.unsigned_abs());
const ALERT_EXIT_TAIL: Duration = Duration::from_millis(DEFAULT_EXIT_MS.unsigned_abs());
const NEVER: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Default)]
struct RecordingSink {
    headlines: Mutex<Vec<Option<String>>>,
}

impl RecordingSink {
    fn headlines(&self) -> Vec<Option<String>> {
        self.headlines.lock().unwrap().clone()
    }

    fn shows(&self) -> usize {
        self.headlines().iter().flatten().count()
    }
}

#[async_trait]
impl OverlayFrameSink for RecordingSink {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        content: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        self.headlines
            .lock()
            .unwrap()
            .push(content[HEADLINE_KEY].as_str().map(str::to_owned));
        OverlayReceivers {
            sources: 1,
            preview_tabs: 0,
        }
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

#[derive(Default)]
struct RecordingSpeaker {
    spoken: Mutex<Vec<ShowSpeech>>,
}

impl RecordingSpeaker {
    fn spoken(&self) -> Vec<ShowSpeech> {
        self.spoken.lock().unwrap().clone()
    }
}

#[async_trait]
impl ShowSpeaker for RecordingSpeaker {
    fn check_voice(&self, _: &str) -> Result<(), MessageRef> {
        Ok(())
    }

    async fn speak_for_show(
        &self,
        speech: ShowSpeech,
        cancel: CancelSignal,
        started: SpeechStartSignal,
    ) -> Result<(), MessageRef> {
        self.spoken.lock().unwrap().push(speech);
        started.mark_started();
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
            () = cancel.cancelled() => {}
        }
        Ok(())
    }
}

struct Stage {
    sink: Arc<RecordingSink>,
    speaker: Arc<RecordingSpeaker>,
    service: OverlayServiceHandle,
    steps: SubActionRegistry,
}

fn stage_of(definitions: Vec<OverlayDefinition>) -> Stage {
    let mut repo = MockOverlayRepo::new();
    repo.expect_get()
        .returning(move |id| Ok(definitions.iter().find(|d| &d.id == id).cloned()));
    repo.expect_delete().returning(|_| Ok(true));
    repo.expect_set_enabled().returning(|_, _| Ok(true));
    repo.expect_set_retained_content().returning(|_, _| Ok(()));
    repo.expect_get_retained_content().returning(|_| Ok(None));
    let sink = Arc::new(RecordingSink::default());
    let speaker = Arc::new(RecordingSpeaker::default());
    let service = OverlayServiceHandle::new(OverlayServiceParts {
        default_root: std::path::PathBuf::new(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: forge_net::TaskOwner::new(),
        repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
        settings: Arc::new(MemorySettings::new()) as Arc<dyn SettingsRepo>,
        kinds: support::builtin_kinds(),
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        frames: Arc::clone(&sink) as Arc<dyn OverlayFrameSink>,
        media: None,
        speaker: Some(Arc::clone(&speaker) as Arc<dyn ShowSpeaker>),
        latest: None,
    });
    let mut steps = SubActionRegistry::new();
    register_overlay_sub_actions(&mut steps, service.clone()).unwrap();
    Stage {
        sink,
        speaker,
        service,
        steps,
    }
}

fn alert_stage() -> Stage {
    stage_of(vec![support::overlay_definition(
        STAGE,
        ALERT_KIND,
        OverlayConfig::new(),
    )])
}

fn config(pairs: &[(&str, Variant)]) -> SubActionConfig {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn step(wait: bool) -> SubActionConfig {
    config(&[
        (OVERLAY_TARGET_KEY, text(STAGE)),
        (WAIT_KEY, Variant::Bool(wait)),
        (DURATION_KEY, Variant::Int(3)),
    ])
}

impl Stage {
    async fn run(&self, cfg: &SubActionConfig, stack: &ArgStack) -> SubActionTelemetry {
        let ctx = RunContext::leaf(stack, 0, EventId::new(), &NullPublisher);
        self.run_in(cfg, &ctx).await
    }

    async fn run_in(&self, cfg: &SubActionConfig, ctx: &RunContext<'_>) -> SubActionTelemetry {
        let runner = self
            .steps
            .get(OVERLAY_SEND_KIND_ID)
            .expect("the overlay send step registers");
        runner.execute(cfg, ctx).await.0
    }

    async fn queue_on_screen(&self) -> ShowTicket {
        let dispatch = self
            .service
            .send_to(
                &OverlayId::new(STAGE),
                &OverlayConfig::from([(HEADLINE_KEY.to_owned(), text("on-screen"))]),
                &ArgStack::new(),
                OverlaySendOptions::default(),
            )
            .await
            .expect("a stored overlay of a shipped look accepts a send");
        let OverlayDispatch::Queued(ticket) = dispatch else {
            panic!("a transient show was not queued: {dispatch:?}");
        };
        tokio::time::timeout(NEVER, async {
            while self.sink.shows() < 1 {
                tokio::time::sleep(IDLE_TICK).await;
            }
        })
        .await
        .expect("the presenter never put the show on the page");
        ticket
    }

    async fn until_waiting(&self) {
        let id = OverlayId::new(STAGE);
        tokio::time::timeout(NEVER, async {
            while self.service.watch_pending_shows(&id).depth() == 0 {
                tokio::time::sleep(IDLE_TICK).await;
            }
        })
        .await
        .expect("no show ever waited behind the stage");
    }

    async fn until_spoken(&self) {
        tokio::time::timeout(NEVER, async {
            while self.speaker.spoken().is_empty() {
                tokio::time::sleep(IDLE_TICK).await;
            }
        })
        .await
        .expect("the show speech was never requested");
    }
}

async fn finished(ticket: ShowTicket) -> ShowEnd {
    tokio::time::timeout(NEVER, ticket.finished())
        .await
        .expect("a queued show never ended, so its presenter is stuck or gone")
}

mod unreachable_overlay {
    use super::*;

    #[rstest]
    #[case::never_picked(SubActionConfig::new())]
    #[case::cleared(config(&[(OVERLAY_TARGET_KEY, text(""))]))]
    #[case::blank(config(&[(OVERLAY_TARGET_KEY, text("   "))]))]
    #[case::not_stored(config(&[(OVERLAY_TARGET_KEY, text("goal-box"))]))]
    #[tokio::test]
    async fn fails_step(#[case] cfg: SubActionConfig) {
        let stage = stage_of(Vec::new());

        let telemetry = stage.run(&cfg, &ArgStack::new()).await;

        assert!(
            matches!(telemetry.outcome, SubActionOutcome::Failed(_)),
            "{:?}",
            telemetry.outcome
        );
    }
}

mod step_card {
    use super::*;

    #[rstest]
    #[case::picked(config(&[(OVERLAY_TARGET_KEY, text("chat-b"))]), "chat-b")]
    #[case::unpicked(SubActionConfig::new(), "")]
    fn names_target_overlay(#[case] cfg: SubActionConfig, #[case] expected: &str) {
        let stage = stage_of(Vec::new());
        let runner = stage.steps.get(OVERLAY_SEND_KIND_ID).unwrap();

        assert_eq!(
            runner.card_detail(&cfg),
            Some(StepCardDetail::OptionLabel {
                options_key: OVERLAY_OPTIONS_KEY,
                value: expected.to_owned(),
            })
        );
    }
}

mod filtered_chat_row {
    use super::*;

    async fn sent_hidden_command(wait: bool) -> (Stage, SubActionTelemetry) {
        let filtering = OverlayConfig::from([("hide_commands".to_owned(), Variant::Bool(true))]);
        let stage = stage_of(vec![support::overlay_definition(
            STAGE, CHAT_KIND, filtering,
        )]);
        let stack = ArgStack::new()
            .set("user_login".to_owned(), text("viewer"))
            .set("message_text".to_owned(), text("!so ada"));
        let telemetry = stage.run(&step(wait), &stack).await;
        (stage, telemetry)
    }

    #[rstest]
    #[case::plain(false)]
    #[case::waiting(true)]
    #[tokio::test]
    async fn skips_step_as_withheld(#[case] wait: bool) {
        let (_stage, telemetry) = sent_hidden_command(wait).await;

        assert!(
            matches!(
                &telemetry.outcome,
                SubActionOutcome::Skipped(reason)
                    if reason.code_or_text() == "core.overlay_row_withheld"
            ),
            "{:?}",
            telemetry.outcome
        );
    }

    #[rstest]
    #[case::plain(false)]
    #[case::waiting(true)]
    #[tokio::test]
    async fn sends_nothing(#[case] wait: bool) {
        let (stage, _telemetry) = sent_hidden_command(wait).await;

        assert!(stage.sink.headlines().is_empty());
    }
}

mod wait_for_show {
    use super::*;

    #[rstest]
    #[case::waiting(true, Duration::from_secs(3) + ALERT_EXIT_TAIL)]
    #[case::plain(false, Duration::ZERO)]
    #[tokio::test(start_paused = true)]
    async fn step_returns_when_its_wait_ends(#[case] wait: bool, #[case] returns_after: Duration) {
        let stage = alert_stage();
        let started = Instant::now();

        let telemetry = stage.run(&step(wait), &ArgStack::new()).await;

        assert_eq!(
            (telemetry.outcome, started.elapsed()),
            (SubActionOutcome::Success, returns_after)
        );
    }

    #[derive(Debug, Clone, Copy)]
    enum Dropping {
        Delete,
        Disable,
        Clear,
    }

    #[rstest]
    #[case::deleted(Dropping::Delete)]
    #[case::disabled(Dropping::Disable)]
    #[case::cleared(Dropping::Clear)]
    #[tokio::test(start_paused = true)]
    async fn step_fails_at_once_when_waiting_show_is_dropped(#[case] drop: Dropping) {
        let stage = alert_stage();
        let on_screen = stage.queue_on_screen().await;
        let id = OverlayId::new(STAGE);
        let waiting_step = step(true);
        let stack = ArgStack::new();
        let started = Instant::now();

        let (telemetry, ()) = tokio::join!(stage.run(&waiting_step, &stack), async {
            stage.until_waiting().await;
            match drop {
                Dropping::Delete => {
                    stage.service.delete(&id).await.unwrap();
                }
                Dropping::Disable => {
                    stage.service.set_enabled(&id, false).await.unwrap();
                }
                Dropping::Clear => {
                    stage.service.clear_shows(&id);
                }
            }
        });

        assert!(
            matches!(telemetry.outcome, SubActionOutcome::Failed(_))
                && started.elapsed() < ALERT_WINDOW,
            "{drop:?} left a waiting step reporting {:?} after {:?}",
            telemetry.outcome,
            started.elapsed()
        );
        finished(on_screen).await;
    }
}

mod show_speech {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn is_attributed_to_viewer_and_event_that_ran_step() {
        let stage = stage_of(vec![support::overlay_definition(
            STAGE,
            ALERT_KIND,
            OverlayConfig::from([
                (EXIT.to_owned(), text(NO_MOTION)),
                (EXIT_MS.to_owned(), Variant::Int(0)),
                (SPEECH_VOICE.to_owned(), text("amy")),
            ]),
        )]);
        let cfg = config(&[
            (OVERLAY_TARGET_KEY, text(STAGE)),
            (WAIT_KEY, Variant::Bool(false)),
            (HEADLINE_KEY, text("tip")),
            (SPEECH, text("thanks %user_name%")),
        ]);
        let donor = ArgStack::new()
            .set("user_id".to_owned(), text("UC7x"))
            .set("user_name".to_owned(), text("Aurora"))
            .set("user_platform".to_owned(), text("youtube"));
        let ctx = RunContext::leaf(&donor, 0, EventId::new(), &NullPublisher);

        stage.run_in(&cfg, &ctx).await;
        stage.until_spoken().await;

        assert_eq!(
            stage.speaker.spoken().remove(0).origin,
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
}
