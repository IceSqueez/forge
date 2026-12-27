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
use forge_overlay::motion::DEFAULT_EXIT_MS;
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_overlay_delivery::{
    OverlayDispatch, OverlayFrameSink, OverlayReceivers, OverlayServiceHandle, ShowEnd, ShowTicket,
};
use forge_registry::{RunContext, SubActionRunner};
use forge_runtime::{FrozenRuntime, RuntimeWiringParts};
use forge_storage::{OverlayConfig, OverlayDefinition, OverlayId};
use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, Variant};
use tokio::time::Instant;

const ALERT_KIND: &str = "overlay.alert";
const CHAT_KIND: &str = "overlay.chat";

const STAGE: &str = "stage-alert";
const RUNTIME_IDLE_TICK: Duration = Duration::from_millis(1);

const HEADLINE_KEY: &str = "headline";
const WAIT_KEY: &str = "wait_for_show";
const DURATION_KEY: &str = "duration_seconds";

const ALERT_WINDOW: Duration =
    Duration::from_secs(forge_overlay::DEFAULT_DISPLAY_SECS.unsigned_abs());
const ALERT_EXIT_TAIL: Duration = Duration::from_millis(DEFAULT_EXIT_MS.unsigned_abs());
const NEVER: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone)]
struct Frame {
    identity: OverlayId,
    headline: Option<String>,
}

#[derive(Default)]
struct RecordingSink {
    frames: Mutex<Vec<Frame>>,
}

impl RecordingSink {
    fn frames(&self) -> Vec<Frame> {
        self.frames.lock().unwrap().clone()
    }

    fn arrivals(&self, identity: &str) -> usize {
        self.frames()
            .into_iter()
            .filter(|frame| frame.identity.as_str() == identity && frame.headline.is_some())
            .count()
    }
}

#[async_trait]
impl OverlayFrameSink for RecordingSink {
    async fn deliver_content(
        &self,
        identity: &OverlayId,
        content: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        self.frames.lock().unwrap().push(Frame {
            identity: identity.clone(),
            headline: content[HEADLINE_KEY].as_str().map(str::to_owned),
        });
        OverlayReceivers {
            sources: 1,
            preview_tabs: 0,
        }
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

fn definition(id: &str, kind_id: &str) -> OverlayDefinition {
    definition_with(id, kind_id, OverlayConfig::new())
}

fn definition_with(id: &str, kind_id: &str, config: OverlayConfig) -> OverlayDefinition {
    common::overlay_definition(id, id, kind_id, config)
}

struct Harness {
    sink: Arc<RecordingSink>,
    service: OverlayServiceHandle,
}

async fn wired_stage(definitions: Vec<OverlayDefinition>) -> (Harness, FrozenRuntime) {
    let mut provider = StubProvider::idle();
    provider
        .overlay()
        .expect_get()
        .returning(move |id| Ok(definitions.iter().find(|d| &d.id == id).cloned()));
    provider.overlay().expect_delete().returning(|_| Ok(true));
    provider
        .overlay()
        .expect_set_enabled()
        .returning(|_, _| Ok(true));
    provider
        .overlay()
        .expect_set_retained_content()
        .returning(|_, _| Ok(()));
    provider
        .overlay()
        .expect_get_retained_content()
        .returning(|_| Ok(None));
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let sink = Arc::new(RecordingSink::default());
    let runtime = common::frozen_runtime(RuntimeWiringParts {
        paths: forge_paths::AppPaths::at(std::env::temp_dir().join("forge-tests")),
        config: forge_engine::EngineTunables::default(),
        date_names: forge_bus::DateNamesHandle::default(),
        overlay_frames: Arc::clone(&sink) as Arc<dyn OverlayFrameSink>,
        ..common::wiring_parts(Arc::new(provider), bus).await
    })
    .await;
    let harness = Harness {
        sink,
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

fn headline(text: &str) -> OverlayConfig {
    OverlayConfig::from([(HEADLINE_KEY.to_owned(), Variant::String(text.to_owned()))])
}

impl Harness {
    async fn queue(&self, id: &str, text: &str) -> ShowTicket {
        let dispatch = self
            .service
            .send_to(
                &OverlayId::new(id),
                &headline(text),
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

    async fn until_waiting(&self, id: &OverlayId) {
        for _ in 0..1_000 {
            if self.service.watch_pending_shows(id).depth() > 0 {
                return;
            }
            tokio::time::sleep(RUNTIME_IDLE_TICK).await;
        }
        panic!("no show ever waited behind '{id:?}'");
    }

    async fn until_on_screen(&self, id: &str) {
        for _ in 0..1_000 {
            if self.sink.arrivals(id) >= 1 {
                return;
            }
            tokio::time::sleep(RUNTIME_IDLE_TICK).await;
        }
        panic!("the presenter never put a show of '{id}' on the page");
    }
}

async fn finished(ticket: ShowTicket) -> ShowEnd {
    tokio::time::timeout(NEVER, ticket.finished())
        .await
        .expect("a queued show never ended, so its presenter is stuck or gone")
}

#[derive(Debug, Clone, Copy)]
enum Lifecycle {
    Delete,
    Disable,
}

fn step(wait: bool) -> SubActionConfig {
    SubActionConfig::from([
        (
            OVERLAY_TARGET_KEY.to_owned(),
            Variant::String(STAGE.to_owned()),
        ),
        (WAIT_KEY.to_owned(), Variant::Bool(wait)),
        (DURATION_KEY.to_owned(), Variant::Int(3)),
    ])
}

#[tokio::test]
async fn a_send_step_whose_chat_row_the_filters_hide_is_skipped_as_withheld() {
    for wait in [false, true] {
        let filtering = OverlayConfig::from([("hide_commands".to_owned(), Variant::Bool(true))]);
        let (harness, runtime) =
            wired_stage(vec![definition_with(STAGE, CHAT_KIND, filtering)]).await;
        let stack = ArgStack::new()
            .set(
                "user_login".to_owned(),
                Variant::String("viewer".to_owned()),
            )
            .set(
                "message_text".to_owned(),
                Variant::String("!so ada".to_owned()),
            );
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

        let (telemetry, _) = send_step(&runtime).execute(&step(wait), &ctx).await;

        assert!(
            matches!(
                &telemetry.outcome,
                SubActionOutcome::Skipped(reason)
                    if reason.code_or_text() == "core.overlay_row_withheld"
            ) && harness.sink.frames().is_empty(),
            "a hidden command with wait_for_show={wait} reported {:?} and sent {:?}",
            telemetry.outcome,
            harness.sink.frames()
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_waiting_step_returns_when_its_show_leaves_the_screen_and_a_plain_one_at_once() {
    for (wait, returns_after) in [
        (true, Duration::from_secs(3) + ALERT_EXIT_TAIL),
        (false, Duration::ZERO),
    ] {
        let (_harness, runtime) = wired_stage(vec![definition(STAGE, ALERT_KIND)]).await;
        let runner = send_step(&runtime);
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        let started = Instant::now();

        let (telemetry, _) = runner.execute(&step(wait), &ctx).await;

        assert_eq!(
            (telemetry.outcome, started.elapsed()),
            (SubActionOutcome::Success, returns_after),
            "a step with wait_for_show={wait} returned at the wrong moment"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_waiting_step_whose_show_is_dropped_before_it_runs_fails_at_once() {
    for change in [Lifecycle::Delete, Lifecycle::Disable] {
        let (harness, runtime) = wired_stage(vec![definition(STAGE, ALERT_KIND)]).await;
        let on_screen = harness.queue(STAGE, "on-screen").await;
        harness.until_on_screen(STAGE).await;
        let runner = send_step(&runtime);
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        let id = OverlayId::new(STAGE);
        let waiting_step = step(true);
        let started = Instant::now();

        let ((telemetry, _), ()) = tokio::join!(runner.execute(&waiting_step, &ctx), async {
            harness.until_waiting(&id).await;
            match change {
                Lifecycle::Delete => {
                    harness.service.delete(&id).await.unwrap();
                }
                Lifecycle::Disable => {
                    harness.service.set_enabled(&id, false).await.unwrap();
                }
            }
        });

        assert!(
            matches!(telemetry.outcome, SubActionOutcome::Failed(_))
                && started.elapsed() < ALERT_WINDOW,
            "{change:?} left a waiting step reporting {:?} after {:?}",
            telemetry.outcome,
            started.elapsed()
        );
        finished(on_screen).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_waiting_step_whose_show_is_cleared_fails_at_once() {
    let (harness, runtime) = wired_stage(vec![definition(STAGE, ALERT_KIND)]).await;
    let on_screen = harness.queue(STAGE, "on-screen").await;
    harness.until_on_screen(STAGE).await;
    let runner = send_step(&runtime);
    let stack = ArgStack::new();
    let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
    let id = OverlayId::new(STAGE);
    let waiting_step = step(true);
    let started = Instant::now();

    let ((telemetry, _), cleared) = tokio::join!(runner.execute(&waiting_step, &ctx), async {
        harness.until_waiting(&id).await;
        harness.service.clear_shows(&id)
    });

    assert!(
        cleared == 1
            && matches!(telemetry.outcome, SubActionOutcome::Failed(_))
            && started.elapsed() < ALERT_WINDOW,
        "a cleared show left its waiting step reporting {:?} after {:?}",
        telemetry.outcome,
        started.elapsed()
    );
    finished(on_screen).await;
}
