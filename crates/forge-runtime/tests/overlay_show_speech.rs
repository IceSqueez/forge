#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures"
)]
use crate::common;
use crate::common::stub_provider::StubProvider;
use forge_events::test_support::NullPublisher;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_overlay::config::{SPEECH, SPEECH_VOICE};
use forge_overlay::motion::{EXIT, EXIT_MS, NO_MOTION};
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_overlay_delivery::{
    OverlayDispatch, OverlayFrameSink, OverlayReceivers, OverlayServiceHandle, ShowEnd, ShowTicket,
};
use forge_registry::{CancelSignal, RunContext, SubActionRunner};
use forge_runtime::{FrozenRuntime, RuntimeWiringParts};
use forge_speech_dispatch::{
    ShowSpeaker, ShowSpeech, SpeakingViewer, SpeechOrigin, SpeechStartSignal,
};
use forge_storage::{OverlayConfig, OverlayDefinition, OverlayId};
use forge_types::{ArgStack, EventId, MessageRef, SubActionConfig, SubActionOutcome, Variant};

const ALERT_KIND: &str = "overlay.alert";
const STAGE: &str = "stage-alert";

const HEADLINE_KEY: &str = "headline";
const NEVER: Duration = Duration::from_secs(24 * 60 * 60);
const RUNTIME_IDLE_TICK: Duration = Duration::from_millis(1);

struct SilentPage;

#[async_trait]
impl OverlayFrameSink for SilentPage {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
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

fn definition() -> OverlayDefinition {
    let config = OverlayConfig::from([
        (EXIT.to_owned(), Variant::String(NO_MOTION.to_owned())),
        (EXIT_MS.to_owned(), Variant::Int(0)),
        (
            SPEECH_VOICE.to_owned(),
            Variant::String("  amy  ".to_owned()),
        ),
    ]);
    common::overlay_definition(STAGE, STAGE, ALERT_KIND, config)
}

struct Harness {
    speaker: Arc<RecordingSpeaker>,
    service: OverlayServiceHandle,
}

async fn wired_stage() -> (Harness, FrozenRuntime) {
    let stored = definition();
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
    let speaker = Arc::new(RecordingSpeaker::default());
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let runtime = common::frozen_runtime(RuntimeWiringParts {
        paths: forge_paths::AppPaths::at(std::env::temp_dir().join("forge-tests")),
        config: forge_engine::EngineTunables::default(),
        date_names: forge_bus::DateNamesHandle::default(),
        overlay_speech: Some(Arc::clone(&speaker) as Arc<dyn ShowSpeaker>),
        overlay_frames: Arc::new(SilentPage) as Arc<dyn OverlayFrameSink>,
        ..common::wiring_parts(Arc::new(provider), bus).await
    })
    .await;
    let harness = Harness {
        speaker,
        service: runtime.overlays.clone(),
    };
    (harness, runtime)
}

fn send_step(runtime: &FrozenRuntime) -> &dyn SubActionRunner {
    runtime
        .sub_action_registry
        .get(OVERLAY_SEND_KIND_ID)
        .expect("the core steps carry the overlay send step")
}

impl Harness {
    async fn queue(&self, text: &str) -> ShowTicket {
        let show = OverlayConfig::from([
            (HEADLINE_KEY.to_owned(), Variant::String(text.to_owned())),
            (SPEECH.to_owned(), Variant::String(format!("say {text}"))),
        ]);
        let dispatch = self
            .service
            .send_to(
                &OverlayId::new(STAGE),
                &show,
                &ArgStack::new(),
                forge_overlay_delivery::OverlaySendOptions::default(),
            )
            .await
            .expect("a stored overlay of a shipped look accepts a send");
        match dispatch {
            OverlayDispatch::Queued(ticket) => ticket,
            other => panic!("a transient show was not queued: {other:?}"),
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
async fn an_overlay_step_attributes_its_show_speech_to_the_viewer_and_event_that_ran_it() {
    let (harness, runtime) = wired_stage().await;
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
        harness.speaker.spoken().remove(0).origin,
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
async fn the_copy_the_sub_actions_reach_shares_one_show_queue_with_the_copy_the_ui_holds() {
    let (harness, runtime) = wired_stage().await;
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
    let waiting_seen_by_the_ui = harness.service.watch_pending_shows(&id).depth();
    finished(first).await;

    assert_eq!(
        (telemetry.outcome, waiting_seen_by_the_ui),
        (SubActionOutcome::Success, 1),
        "a show sent through the step did not queue behind the running show"
    );
}
