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
use forge_overlay::motion::{DEFAULT_EXIT_MS, EXIT, EXIT_MS, NO_MOTION};
use forge_overlay::{SampleContext, effective_overlay_config};
use forge_overlay_delivery::{
    OverlayDelivery, OverlayDeliveryError, OverlayDispatch, OverlayFrameSink, OverlayReceivers,
    OverlaySampleSource, OverlaySendOptions, OverlayServiceHandle, OverlayServiceParts,
    SHOW_CEILING, SHOW_QUEUE_CAPACITY, ShowDepthWatch, ShowEnd, ShowTicket,
};
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo,
};
use forge_types::{ArgStack, Variant};
use rstest::rstest;
use tokio::time::Instant;

const ALERT_KIND: &str = "overlay.alert";
const CHAT_KIND: &str = "overlay.chat";
const GOAL_KIND: &str = "overlay.goal";
const STAGE: &str = "stage-alert";
const SIDE: &str = "side-alert";
const HEADLINE_KEY: &str = "headline";
const IDLE_TICK: Duration = Duration::from_millis(1);
const ALERT_WINDOW: Duration =
    Duration::from_secs(forge_overlay::DEFAULT_DISPLAY_SECS.unsigned_abs());
const ALERT_EXIT_TAIL: Duration = Duration::from_millis(DEFAULT_EXIT_MS.unsigned_abs());
const ALERT_SPAN: Duration = ALERT_WINDOW.saturating_add(ALERT_EXIT_TAIL);
const NEVER: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone)]
struct Frame {
    identity: OverlayId,
    headline: Option<String>,
    duration_ms: Option<u64>,
    at: Duration,
}

struct TimedSink {
    started: Instant,
    frames: Mutex<Vec<Frame>>,
    absent_for: AtomicUsize,
}

impl TimedSink {
    fn frames(&self) -> Vec<Frame> {
        self.frames.lock().unwrap().clone()
    }

    fn arrivals(&self, identity: &str) -> Vec<(String, Duration)> {
        self.frames()
            .into_iter()
            .filter(|frame| frame.identity.as_str() == identity)
            .map(|frame| (frame.headline.unwrap_or_default(), frame.at))
            .collect()
    }

    fn texts(&self, identity: &str) -> Vec<String> {
        self.arrivals(identity)
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    }
}

#[async_trait]
impl OverlayFrameSink for TimedSink {
    async fn deliver_content(
        &self,
        identity: &OverlayId,
        content: serde_json::Value,
        duration_ms: Option<u64>,
    ) -> OverlayReceivers {
        self.frames.lock().unwrap().push(Frame {
            identity: identity.clone(),
            headline: content[HEADLINE_KEY].as_str().map(str::to_owned),
            duration_ms,
            at: self.started.elapsed(),
        });
        let absent = self
            .absent_for
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        OverlayReceivers {
            sources: usize::from(!absent),
            preview_tabs: 0,
        }
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

struct NeutralSamples;

#[async_trait]
impl OverlaySampleSource for NeutralSamples {
    async fn sample(&self, _: &OverlayId) -> SampleContext {
        SampleContext::neutral()
    }
}

fn definition(id: &str, kind_id: &str) -> OverlayDefinition {
    support::overlay_definition(id, kind_id, OverlayConfig::new())
}

fn leaving_by(exit: &str, exit_ms: i64) -> OverlayDefinition {
    support::overlay_definition(
        STAGE,
        ALERT_KIND,
        OverlayConfig::from([
            (EXIT.to_owned(), Variant::String(exit.to_owned())),
            (EXIT_MS.to_owned(), Variant::Int(exit_ms)),
        ]),
    )
}

fn headline(text: &str) -> OverlayConfig {
    OverlayConfig::from([(HEADLINE_KEY.to_owned(), Variant::String(text.to_owned()))])
}

fn ceiling_ms() -> u64 {
    u64::try_from(SHOW_CEILING.as_millis()).unwrap()
}

struct Harness {
    sink: Arc<TimedSink>,
    service: OverlayServiceHandle,
    tasks: forge_net::TaskOwner,
}

fn harness_with(definitions: Vec<OverlayDefinition>, absent_for: usize) -> Harness {
    let mut repo = MockOverlayRepo::new();
    repo.expect_get()
        .returning(move |id| Ok(definitions.iter().find(|d| &d.id == id).cloned()));
    repo.expect_set_retained_content().returning(|_, _| Ok(()));
    repo.expect_get_retained_content().returning(|_| Ok(None));
    repo.expect_delete().returning(|_| Ok(true));
    repo.expect_set_enabled().returning(|_, _| Ok(true));
    let sink = Arc::new(TimedSink {
        started: Instant::now(),
        frames: Mutex::new(Vec::new()),
        absent_for: AtomicUsize::new(absent_for),
    });
    let tasks = forge_net::TaskOwner::new();
    let service = OverlayServiceHandle::new(OverlayServiceParts {
        default_root: std::path::PathBuf::new(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: tasks.clone(),
        repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
        settings: Arc::new(MemorySettings::new()) as Arc<dyn SettingsRepo>,
        kinds: support::builtin_kinds(),
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        frames: Arc::clone(&sink) as Arc<dyn OverlayFrameSink>,
        media: None,
        speaker: None,
        latest: None,
    });
    Harness {
        sink,
        service,
        tasks,
    }
}

fn harness(definitions: Vec<OverlayDefinition>) -> Harness {
    harness_with(definitions, 0)
}

fn stage() -> Harness {
    harness(vec![definition(STAGE, ALERT_KIND)])
}

impl Harness {
    async fn try_dispatch(
        &self,
        id: &str,
        text: &str,
        duration_ms: Option<u64>,
    ) -> Result<OverlayDispatch, OverlayDeliveryError> {
        self.service
            .send_to(
                &OverlayId::new(id),
                &headline(text),
                &ArgStack::new(),
                OverlaySendOptions {
                    duration_ms,
                    caused_by: None,
                },
            )
            .await
    }

    async fn dispatch(&self, id: &str, text: &str, duration_ms: Option<u64>) -> OverlayDispatch {
        self.try_dispatch(id, text, duration_ms)
            .await
            .expect("a stored overlay of a shipped look accepts a send")
    }

    async fn queue(&self, id: &str, text: &str, duration_ms: Option<u64>) -> ShowTicket {
        match self.dispatch(id, text, duration_ms).await {
            OverlayDispatch::Queued(ticket) => ticket,
            other => panic!("a transient show was not queued: {other:?}"),
        }
    }

    async fn until_on_screen(&self, id: &str, shown: usize) {
        tokio::time::timeout(NEVER, async {
            while self.sink.arrivals(id).len() < shown {
                tokio::time::sleep(IDLE_TICK).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the presenter never put show {shown} of '{id}' on the page"));
    }

    async fn play(&self, texts: &[&str], duration_ms: Option<u64>) -> Vec<ShowEnd> {
        let mut tickets = Vec::new();
        for text in texts {
            tickets.push(self.queue(STAGE, text, duration_ms).await);
        }
        let mut ends = Vec::new();
        for ticket in tickets {
            ends.push(finished(ticket).await);
        }
        ends
    }
}

async fn finished(ticket: ShowTicket) -> ShowEnd {
    tokio::time::timeout(NEVER, ticket.finished())
        .await
        .expect("a queued show never ended, so its presenter is stuck or gone")
}

mod order {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn shows_reach_page_one_after_another_in_arrival_order() {
        let harness = stage();

        harness.play(&["first", "second", "third"], None).await;

        assert_eq!(
            harness.sink.arrivals(STAGE),
            vec![
                ("first".to_owned(), Duration::ZERO),
                ("second".to_owned(), ALERT_SPAN),
                ("third".to_owned(), ALERT_SPAN * 2),
            ]
        );
    }

    #[rstest]
    #[case::no_motion(NO_MOTION, 2_000, ALERT_WINDOW)]
    #[case::burst("burst", 1_200, ALERT_WINDOW + Duration::from_millis(1_200))]
    #[case::fade("fade", 100, ALERT_WINDOW + Duration::from_millis(100))]
    #[tokio::test(start_paused = true)]
    async fn next_show_waits_window_then_exit_tail(
        #[case] exit: &str,
        #[case] exit_ms: i64,
        #[case] next_at: Duration,
    ) {
        let harness = harness(vec![leaving_by(exit, exit_ms)]);

        harness.play(&["head", "next"], None).await;

        assert_eq!(harness.sink.arrivals(STAGE)[1].1, next_at);
    }

    #[tokio::test(start_paused = true)]
    async fn show_cut_at_ceiling_releases_lane_without_exit_tail() {
        let harness = harness(vec![leaving_by("smoke", 3_000)]);
        let past_ceiling =
            u64::try_from((SHOW_CEILING - Duration::from_secs(1)).as_millis()).unwrap();

        let head = harness.queue(STAGE, "head", Some(past_ceiling)).await;
        let next = harness.queue(STAGE, "next", None).await;
        finished(head).await;
        finished(next).await;

        assert_eq!(harness.sink.arrivals(STAGE)[1].1, SHOW_CEILING);
    }

    #[tokio::test(start_paused = true)]
    async fn backlog_on_one_overlay_never_delays_another() {
        let harness = harness(vec![
            definition(STAGE, ALERT_KIND),
            definition(SIDE, ALERT_KIND),
        ]);

        let busy = [
            harness.queue(STAGE, "stage-1", None).await,
            harness.queue(STAGE, "stage-2", None).await,
        ];
        let side = harness.queue(SIDE, "side-1", None).await;
        finished(side).await;
        for ticket in busy {
            finished(ticket).await;
        }

        assert_eq!(
            harness.sink.arrivals(SIDE),
            vec![("side-1".to_owned(), Duration::ZERO)]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn show_that_waited_past_any_staleness_bound_is_still_shown() {
        let harness = stage();

        harness
            .play(&["one", "two", "three", "late"], Some(ceiling_ms()))
            .await;

        assert_eq!(
            harness.sink.arrivals(STAGE).pop(),
            Some(("late".to_owned(), SHOW_CEILING * 3))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn idle_overlay_presents_next_show_at_once() {
        let harness = stage();
        finished(harness.queue(STAGE, "before", None).await).await;
        tokio::time::advance(Duration::from_secs(60)).await;

        finished(harness.queue(STAGE, "after", None).await).await;

        assert_eq!(
            harness.sink.arrivals(STAGE).last(),
            Some(&("after".to_owned(), ALERT_SPAN + Duration::from_secs(60)))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn briefly_absent_page_does_not_flush_rest_of_burst() {
        let harness = harness_with(vec![definition(STAGE, ALERT_KIND)], 1);

        harness
            .play(&["during-reload", "after-reload", "later"], None)
            .await;

        let arrivals = harness.sink.arrivals(STAGE);
        assert!(
            arrivals
                .windows(2)
                .all(|pair| pair[1].1 >= pair[0].1 + ALERT_WINDOW),
            "{arrivals:?}"
        );
    }
}

mod step_duration {
    use super::*;

    async fn played_with(duration_ms: u64) -> Harness {
        let harness = stage();
        let head = harness.queue(STAGE, "head", Some(duration_ms)).await;
        let next = harness.queue(STAGE, "next", None).await;
        finished(head).await;
        finished(next).await;
        harness
    }

    #[rstest]
    #[case::below_ceiling(2_000, 2_000)]
    #[case::far_past_ceiling(ceiling_ms() * 5, ceiling_ms())]
    #[tokio::test(start_paused = true)]
    async fn page_is_told_hide_time_bounded_by_ceiling(
        #[case] duration_ms: u64,
        #[case] timed_ms: u64,
    ) {
        let harness = played_with(duration_ms).await;

        assert_eq!(harness.sink.frames()[0].duration_ms, Some(timed_ms));
    }

    #[rstest]
    #[case::below_ceiling(2_000, Duration::from_secs(2) + ALERT_EXIT_TAIL)]
    #[case::far_past_ceiling(ceiling_ms() * 5, SHOW_CEILING)]
    #[tokio::test(start_paused = true)]
    async fn holds_overlay_for_step_duration_bounded_by_ceiling(
        #[case] duration_ms: u64,
        #[case] next_at: Duration,
    ) {
        let harness = played_with(duration_ms).await;

        assert_eq!(harness.sink.frames()[1].at, next_at);
    }
}

mod capacity {
    use super::*;

    const EXCESS: usize = 3;

    struct Burst {
        harness: Harness,
        accepted: Vec<ShowTicket>,
        refused: Vec<(usize, OverlayDeliveryError)>,
    }

    async fn burst() -> Burst {
        let harness = stage();
        let mut accepted = vec![harness.queue(STAGE, "0", None).await];
        harness.until_on_screen(STAGE, 1).await;
        let mut refused = Vec::new();
        for index in 1..=SHOW_QUEUE_CAPACITY + EXCESS {
            match harness.try_dispatch(STAGE, &index.to_string(), None).await {
                Ok(OverlayDispatch::Queued(ticket)) => accepted.push(ticket),
                Ok(other) => panic!("show {index} bypassed the queue ({other:?})"),
                Err(error) => refused.push((index, error)),
            }
        }
        Burst {
            harness,
            accepted,
            refused,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn refuses_only_shows_past_capacity() {
        let burst = burst().await;

        assert_eq!(
            burst
                .refused
                .iter()
                .map(|(index, _)| *index)
                .collect::<Vec<_>>(),
            (SHOW_QUEUE_CAPACITY + 1..=SHOW_QUEUE_CAPACITY + EXCESS).collect::<Vec<_>>()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn reports_overflow_as_full_show_queue() {
        let burst = burst().await;

        assert!(
            burst.refused.iter().all(|(_, error)| matches!(
                error,
                OverlayDeliveryError::ShowQueueFull { id, capacity }
                    if id.as_str() == STAGE && *capacity == SHOW_QUEUE_CAPACITY
            )),
            "{:?}",
            burst.refused
        );
    }

    #[tokio::test(start_paused = true)]
    async fn every_accepted_show_ends_shown() {
        let burst = burst().await;

        let mut ends = Vec::new();
        for ticket in burst.accepted {
            ends.push(finished(ticket).await);
        }

        assert!(
            ends.iter()
                .all(|end| *end == ShowEnd::Shown(OverlayDelivery::Delivered { sources: 1 })),
            "{ends:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn page_receives_every_accepted_show_once_in_order() {
        let burst = burst().await;

        for ticket in burst.accepted {
            finished(ticket).await;
        }

        assert_eq!(
            burst.harness.sink.texts(STAGE),
            (0..=SHOW_QUEUE_CAPACITY)
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
        );
    }
}

mod clear {
    use super::*;

    struct Cleared {
        harness: Harness,
        on_screen: ShowTicket,
        waiting: [ShowTicket; 2],
        dropped: usize,
    }

    async fn cleared() -> Cleared {
        let harness = stage();
        let on_screen = harness.queue(STAGE, "on-screen", None).await;
        let waiting = [
            harness.queue(STAGE, "waiting-1", None).await,
            harness.queue(STAGE, "waiting-2", None).await,
        ];
        harness.until_on_screen(STAGE, 1).await;
        let dropped = harness.service.clear_shows(&OverlayId::new(STAGE));
        Cleared {
            harness,
            on_screen,
            waiting,
            dropped,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn drops_exactly_waiting_shows() {
        let cleared = cleared().await;

        assert_eq!(
            (
                cleared.dropped,
                cleared
                    .harness
                    .service
                    .watch_pending_shows(&OverlayId::new(STAGE))
                    .depth()
            ),
            (2, 0)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ends_waiting_shows_as_cleared() {
        let cleared = cleared().await;

        let mut ends = Vec::new();
        for ticket in cleared.waiting {
            ends.push(finished(ticket).await);
        }

        assert_eq!(ends, [ShowEnd::Cleared, ShowEnd::Cleared]);
    }

    #[tokio::test(start_paused = true)]
    async fn lets_show_on_screen_finish() {
        let cleared = cleared().await;

        assert_eq!(
            finished(cleared.on_screen).await,
            ShowEnd::Shown(OverlayDelivery::Delivered { sources: 1 })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cleared_show_never_reaches_page() {
        let cleared = cleared().await;

        finished(cleared.on_screen).await;

        assert_eq!(cleared.harness.sink.texts(STAGE), ["on-screen"]);
    }
}

mod bypass {
    use super::*;

    #[rstest]
    #[case::goal(GOAL_KIND)]
    #[case::chat(CHAT_KIND)]
    #[tokio::test(start_paused = true)]
    async fn look_applying_on_arrival_is_never_queued(#[case] kind: &str) {
        let harness = harness(vec![definition(STAGE, kind)]);

        let mut dispatches = Vec::new();
        for text in ["one", "two", "three"] {
            dispatches.push(harness.dispatch(STAGE, text, Some(5_000)).await);
        }

        assert!(
            dispatches.iter().all(|dispatch| matches!(
                dispatch,
                OverlayDispatch::Applied(OverlayDelivery::Delivered { sources: 1 })
            )),
            "{dispatches:?}"
        );
    }

    async fn busy_stage() -> (Harness, [ShowTicket; 2]) {
        let harness = stage();
        let on_screen = harness.queue(STAGE, "on-screen", None).await;
        let waiting = harness.queue(STAGE, "waiting", None).await;
        harness.until_on_screen(STAGE, 1).await;
        (harness, [on_screen, waiting])
    }

    async fn deliver_audio(harness: &Harness) -> OverlayDelivery {
        harness
            .service
            .deliver_audio(&OverlayId::new(STAGE), headline("announcement"))
            .await
            .expect("an alert can carry audio")
    }

    async fn test_fire(harness: &Harness) -> OverlayDelivery {
        let stored = definition(STAGE, ALERT_KIND);
        let kinds = support::builtin_kinds();
        let sample = effective_overlay_config(kinds.get(ALERT_KIND).unwrap(), &stored.config);
        harness
            .service
            .test_fire_sample(&stored.id, &sample, &NeutralSamples)
            .await
            .expect("an alert can be test-fired")
            .delivery
    }

    #[tokio::test(start_paused = true)]
    async fn audio_reaches_busy_page_at_once() {
        let (harness, _shows) = busy_stage().await;

        assert_eq!(
            deliver_audio(&harness).await,
            OverlayDelivery::Delivered { sources: 1 }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn test_fire_reaches_busy_page_at_once() {
        let (harness, _shows) = busy_stage().await;

        assert_eq!(
            test_fire(&harness).await,
            OverlayDelivery::Delivered { sources: 1 }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn bypassing_frames_leave_waiting_show_queued() {
        let (harness, _shows) = busy_stage().await;

        deliver_audio(&harness).await;
        test_fire(&harness).await;

        assert_eq!(
            harness
                .service
                .watch_pending_shows(&OverlayId::new(STAGE))
                .depth(),
            1
        );
    }
}

mod depth_watch {
    use super::*;

    async fn next_depth(watch: &mut ShowDepthWatch) -> Option<usize> {
        tokio::time::timeout(NEVER, watch.changed())
            .await
            .expect("the waiting count moved but the watch never woke")
    }

    async fn on_screen_with_backlog(harness: &Harness) {
        for text in ["on-screen", "waiting-1", "waiting-2"] {
            harness.queue(STAGE, text, None).await;
        }
        harness.until_on_screen(STAGE, 1).await;
    }

    #[tokio::test(start_paused = true)]
    async fn opened_over_backlog_starts_from_waiting_count() {
        let harness = stage();
        on_screen_with_backlog(&harness).await;

        let watch = harness.service.watch_pending_shows(&OverlayId::new(STAGE));

        assert_eq!(watch.depth(), 2);
    }

    async fn watched_backlog() -> (Harness, ShowDepthWatch, ShowTicket) {
        let harness = stage();
        let watch = harness.service.watch_pending_shows(&OverlayId::new(STAGE));
        let on_screen = harness.queue(STAGE, "on-screen", None).await;
        harness.until_on_screen(STAGE, 1).await;
        harness.queue(STAGE, "waiting-1", None).await;
        harness.queue(STAGE, "waiting-2", None).await;
        (harness, watch, on_screen)
    }

    #[tokio::test(start_paused = true)]
    async fn rises_with_each_queued_show() {
        let (_harness, mut watch, _on_screen) = watched_backlog().await;

        assert_eq!(next_depth(&mut watch).await, Some(2));
    }

    #[tokio::test(start_paused = true)]
    async fn falls_as_queue_drains() {
        let (_harness, mut watch, on_screen) = watched_backlog().await;
        next_depth(&mut watch).await;

        finished(on_screen).await;

        assert_eq!(next_depth(&mut watch).await, Some(1));
    }

    #[tokio::test(start_paused = true)]
    async fn clear_wakes_watch_while_show_on_screen_runs() {
        let harness = stage();
        on_screen_with_backlog(&harness).await;
        let mut watch = harness.service.watch_pending_shows(&OverlayId::new(STAGE));

        harness.service.clear_shows(&OverlayId::new(STAGE));
        let woke = tokio::time::timeout(ALERT_WINDOW / 2, watch.changed()).await;

        assert_eq!(woke.ok(), Some(Some(0)));
    }

    #[tokio::test(start_paused = true)]
    async fn ignores_other_overlays_queue() {
        let harness = harness(vec![
            definition(STAGE, ALERT_KIND),
            definition(SIDE, ALERT_KIND),
        ]);
        let mut watch = harness.service.watch_pending_shows(&OverlayId::new(SIDE));
        let mut tickets = Vec::new();
        for text in ["on-screen", "waiting-1", "waiting-2"] {
            tickets.push(harness.queue(STAGE, text, None).await);
        }

        let woke = tokio::time::timeout(ALERT_WINDOW * 4, watch.changed()).await;

        assert!(woke.is_err(), "{woke:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn ends_once_service_is_gone() {
        let harness = stage();
        let mut watch = harness.service.watch_pending_shows(&OverlayId::new(STAGE));

        drop(harness);

        assert_eq!(next_depth(&mut watch).await, None);
    }
}

mod owner_shutdown {
    use super::*;

    async fn stopped_mid_show() -> (Harness, ShowTicket, forge_net::TaskShutdown) {
        let harness = stage();
        let showing = harness.queue(STAGE, "showing", None).await;
        let waiting = harness.queue(STAGE, "waiting", None).await;
        tokio::time::sleep(IDLE_TICK).await;
        let stopped = harness.tasks.shutdown(Duration::from_secs(1)).await;
        drop(waiting);
        (harness, showing, stopped)
    }

    #[tokio::test(start_paused = true)]
    async fn drains_presenter() {
        let (_harness, _showing, stopped) = stopped_mid_show().await;

        assert_eq!(stopped, forge_net::TaskShutdown::Drained);
    }

    #[tokio::test(start_paused = true)]
    async fn presents_no_waiting_show() {
        let (harness, _showing, _) = stopped_mid_show().await;

        assert_eq!(harness.sink.texts(STAGE), ["showing"]);
    }

    #[tokio::test(start_paused = true)]
    async fn withdraws_show_on_screen() {
        let (_harness, showing, _) = stopped_mid_show().await;

        assert!(matches!(finished(showing).await, ShowEnd::Withdrawn));
    }
}

mod lifecycle {
    use super::*;

    #[derive(Debug, Clone, Copy)]
    enum Change {
        Delete,
        Disable,
        Enable,
    }

    async fn waiting_show_end_after(change: Change) -> ShowEnd {
        let harness = stage();
        let id = OverlayId::new(STAGE);
        let on_screen = harness.queue(STAGE, "on-screen", None).await;
        let waiting = harness.queue(STAGE, "waiting", None).await;
        harness.until_on_screen(STAGE, 1).await;
        match change {
            Change::Delete => harness.service.delete(&id).await,
            Change::Disable => harness.service.set_enabled(&id, false).await,
            Change::Enable => harness.service.set_enabled(&id, true).await,
        }
        .expect("the store answers the change");
        let end = finished(waiting).await;
        finished(on_screen).await;
        end
    }

    #[rstest]
    #[case::delete(Change::Delete)]
    #[case::disable(Change::Disable)]
    #[tokio::test(start_paused = true)]
    async fn withdraws_waiting_shows_when_overlay_goes(#[case] change: Change) {
        assert_eq!(waiting_show_end_after(change).await, ShowEnd::Withdrawn);
    }

    #[tokio::test(start_paused = true)]
    async fn shows_waiting_shows_when_overlay_is_enabled() {
        assert_eq!(
            waiting_show_end_after(Change::Enable).await,
            ShowEnd::Shown(OverlayDelivery::Delivered { sources: 1 })
        );
    }
}
