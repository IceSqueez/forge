use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use forge_events::Event;
use forge_net::DedupSet;
use forge_types::ChatPayload;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;

use super::*;
use crate::api::poll_health::{PollHealthTracker, PollLinkHealth};
use crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle;
use crate::broadcast::broadcast_check::CheckedChat;
use crate::broadcast::live_chat_id::LiveChatIdHandle;
use crate::chat::ban_ledger_test_support::MemoryBanLedger;
use crate::chat::chat_poller::{ChatPollTimings, ChatPollerConfig};
use crate::endpoints_test_support::unreachable_data_api;
use crate::vocabulary::event_kinds;

mod live;
mod receive_health;

const CHAT: &str = "lc-1";
const OTHER_CHAT: &str = "lc-2";
const BROADCAST: &str = "bc-1";
const PAGE_INTERVAL_MS: u64 = 5_000;
const RECONNECT: Duration = Duration::from_secs(5);
const QUIET_AFTER: Duration = Duration::from_secs(120);
const QUIET_RECONNECT: Duration = Duration::from_secs(20);
const SILENT_AFTER: Duration = Duration::from_secs(1_800);
const SILENT_RECONNECT: Duration = Duration::from_secs(60);
const REPROBE: Duration = Duration::from_secs(600);
const POLL_FLOOR: Duration = Duration::from_secs(3);
const LONG_INTERVAL: Duration = Duration::from_secs(60);
const UNTIL_RESET: Duration = Duration::from_secs(100);
const RESET_WAKE: Duration = Duration::from_secs(105);
const BACKOFF_CEILINGS: [Duration; 3] = [
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_millis(1000),
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Open(Option<String>),
    Poll(Option<String>),
    Refresh,
}

fn open(token: Option<&str>) -> Call {
    Call::Open(token.map(ToOwned::to_owned))
}

fn poll(token: Option<&str>) -> Call {
    Call::Poll(token.map(ToOwned::to_owned))
}

enum Item {
    Page(ChatMessagesResponse),
    End(StreamOutcome),
    Quiet(Duration),
    Hold,
    HoldUntil(Arc<Notify>),
}

#[derive(Default)]
struct Script {
    opens: VecDeque<Result<Vec<Item>, StreamOutcome>>,
    polls: VecDeque<Result<ChatMessagesResponse, StreamOutcome>>,
    refreshes: VecDeque<Result<(), PlatformError>>,
    calls: Vec<(Call, Instant)>,
    modes: Vec<(Call, ChatTransportMode, bool)>,
}

#[derive(Clone)]
struct Scripted {
    script: Arc<Mutex<Script>>,
    long_interval: bool,
    until_reset: Duration,
    opened: Arc<Notify>,
    start: Instant,
    mode_rx: Option<Arc<Mutex<watch::Receiver<ChatTransportMode>>>>,
}

impl Scripted {
    fn new() -> Self {
        Self {
            script: Arc::default(),
            long_interval: false,
            until_reset: UNTIL_RESET,
            opened: Arc::default(),
            start: Instant::now(),
            mode_rx: None,
        }
    }

    fn watching(mut self, modes: watch::Receiver<ChatTransportMode>) -> Self {
        self.mode_rx = Some(Arc::new(Mutex::new(modes)));
        self
    }

    fn mode_log(&self) -> Vec<(Call, ChatTransportMode, bool)> {
        self.script.lock().unwrap().modes.clone()
    }

    fn modes(&self) -> Vec<(Call, ChatTransportMode)> {
        self.mode_log()
            .into_iter()
            .map(|(call, mode, _)| (call, mode))
            .collect()
    }

    fn in_long_interval_mode(mut self) -> Self {
        self.long_interval = true;
        self
    }

    fn resetting_in(mut self, until_reset: Duration) -> Self {
        self.until_reset = until_reset;
        self
    }

    fn streams(self, items: Vec<Item>) -> Self {
        self.script.lock().unwrap().opens.push_back(Ok(items));
        self
    }

    fn refuses(self, outcome: StreamOutcome) -> Self {
        self.script.lock().unwrap().opens.push_back(Err(outcome));
        self
    }

    fn refuses_times(self, times: usize, outcome: impl Fn() -> StreamOutcome) -> Self {
        (0..times).fold(self, |script, _| script.refuses(outcome()))
    }

    fn polls(self, page: ChatMessagesResponse) -> Self {
        self.script.lock().unwrap().polls.push_back(Ok(page));
        self
    }

    fn poll_fails(self, outcome: StreamOutcome) -> Self {
        self.script.lock().unwrap().polls.push_back(Err(outcome));
        self
    }

    fn refresh_fails(self) -> Self {
        self.script
            .lock()
            .unwrap()
            .refreshes
            .push_back(Err(PlatformError::ReauthRequired {
                platform: "youtube".to_owned(),
            }));
        self
    }

    fn record(&self, call: Call) {
        let mut script = self.script.lock().unwrap();
        if let Some(mode_rx) = &self.mode_rx {
            let mut mode_rx = mode_rx.lock().unwrap();
            let woke = mode_rx.has_changed().unwrap();
            let mode = *mode_rx.borrow_and_update();
            script.modes.push((call.clone(), mode, woke));
        }
        script.calls.push((call, Instant::now()));
    }

    fn calls(&self) -> Vec<Call> {
        self.timeline().into_iter().map(|(call, _)| call).collect()
    }

    fn timeline(&self) -> Vec<(Call, Duration)> {
        self.script
            .lock()
            .unwrap()
            .calls
            .iter()
            .map(|(call, at)| (call.clone(), *at - self.start))
            .collect()
    }

    fn gaps(&self) -> Vec<Duration> {
        self.timeline()
            .windows(2)
            .map(|pair| pair[1].1 - pair[0].1)
            .collect()
    }
}

struct ScriptedStream {
    items: VecDeque<Item>,
    resume: Option<String>,
}

impl PageStream for ScriptedStream {
    async fn next(&mut self) -> Option<StreamEvent> {
        loop {
            match self.items.pop_front() {
                Some(Item::Page(page)) => {
                    if let Some(token) = page.next_page_token.clone().filter(|t| !t.is_empty()) {
                        self.resume = Some(token);
                    }
                    return Some(StreamEvent::Page(page));
                }
                Some(Item::End(outcome)) => return Some(StreamEvent::Ended(outcome)),
                Some(Item::Quiet(span)) => tokio::time::sleep(span).await,
                Some(Item::Hold) => std::future::pending::<()>().await,
                Some(Item::HoldUntil(release)) => release.notified().await,
                None => return Some(StreamEvent::Ended(StreamOutcome::Cancelled)),
            }
        }
    }

    fn resume_token(&self) -> Option<String> {
        self.resume.clone()
    }
}

impl ChatTransports for Scripted {
    type Stream = ScriptedStream;

    async fn open_stream(
        &self,
        _live_chat_id: &str,
        page_token: Option<&str>,
        _cancel: &CancellationToken,
    ) -> Result<ScriptedStream, StreamOutcome> {
        self.record(open(page_token));
        self.opened.notify_one();
        let next = self.script.lock().unwrap().opens.pop_front();
        next.unwrap_or(Err(StreamOutcome::Cancelled))
            .map(|items| ScriptedStream {
                items: items.into(),
                resume: page_token.map(ToOwned::to_owned),
            })
    }

    async fn poll_page(
        &self,
        _live_chat_id: &str,
        page_token: Option<&str>,
        _cancel: &CancellationToken,
    ) -> Result<ChatMessagesResponse, StreamOutcome> {
        self.record(poll(page_token));
        let next = self.script.lock().unwrap().polls.pop_front();
        next.unwrap_or(Err(StreamOutcome::Cancelled))
    }

    async fn refresh_token(&self) -> Result<(), PlatformError> {
        self.record(Call::Refresh);
        let next = self.script.lock().unwrap().refreshes.pop_front();
        next.unwrap_or(Ok(()))
    }

    async fn long_interval_mode(&self) -> bool {
        self.long_interval
    }

    fn until_quota_reset(&self) -> Duration {
        self.until_reset
    }
}

fn text_item(id: &str) -> Value {
    json!({
        "id": id,
        "snippet": { "type": "textMessageEvent", "displayMessage": "hi" },
        "authorDetails": {
            "displayName": "Viewer",
            "channelId": "UCviewer",
            "isChatOwner": false,
            "isChatModerator": false,
            "isChatSponsor": false
        }
    })
}

fn ended_item(id: &str) -> Value {
    json!({ "id": id, "snippet": { "type": "chatEndedEvent" } })
}

fn page_of(token: &str, items: Vec<Value>, interval_ms: u64) -> ChatMessagesResponse {
    ChatMessagesResponse {
        items,
        next_page_token: Some(token.to_owned()),
        polling_interval_millis: interval_ms,
    }
}

fn page(token: &str, ids: &[&str]) -> ChatMessagesResponse {
    page_of(
        token,
        ids.iter().map(|id| text_item(id)).collect(),
        PAGE_INTERVAL_MS,
    )
}

fn page_every(interval_ms: u64, token: &str) -> ChatMessagesResponse {
    page_of(token, Vec::new(), interval_ms)
}

fn broken() -> StreamOutcome {
    StreamOutcome::Transport(PlatformError::Network {
        reason: "connection reset".to_owned(),
    })
}

fn throttled(retry_after: Duration) -> StreamOutcome {
    StreamOutcome::RateLimited { retry_after }
}

fn locally_throttled(retry_after: Duration) -> StreamOutcome {
    StreamOutcome::LocallyThrottled { retry_after }
}

struct Rig {
    poller: YouTubeChatPoller,
    checked: Arc<watch::Sender<CheckedChat>>,
    checked_rx: watch::Receiver<CheckedChat>,
    bus: UnboundedReceiver<Event>,
    dedup: DedupSet,
    health: PollHealthTracker,
    reports: Arc<Mutex<Vec<PollLinkHealth>>>,
    is_live: bool,
    cancel: CancellationToken,
}

fn rig() -> Rig {
    let (tx, bus) = tokio::sync::mpsc::unbounded_channel();
    let reports = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&reports);
    let poller = YouTubeChatPoller::new(
        unreachable_data_api(),
        tx,
        MemoryBanLedger::shared(),
        ChatPollerConfig {
            channel_id: "UCbroadcaster".to_owned(),
            live_chat_id: LiveChatIdHandle::new(),
            active_broadcast_id: ActiveBroadcastIdHandle::new(),
            timings: ChatPollTimings::DEFAULT,
            ..crate::endpoints_test_support::chat_poller_config()
        },
    );
    let (checked, checked_rx) = watch::channel(CheckedChat::Open {
        live_chat_id: CHAT.to_owned(),
    });
    Rig {
        poller,
        checked: Arc::new(checked),
        checked_rx,
        bus,
        dedup: DedupSet::bounded(500),
        health: PollHealthTracker::new(Arc::new(move |health| {
            sink.lock().unwrap().push(health);
        })),
        reports,
        is_live: true,
        cancel: CancellationToken::new(),
    }
}

fn supervisor(transports: &Scripted) -> ReceiveSupervisor<Scripted> {
    let (mode_tx, _) = watch::channel(ChatTransportMode::Streaming);
    supervisor_reporting(transports, mode_tx)
}

fn supervisor_reporting(
    transports: &Scripted,
    mode_tx: watch::Sender<ChatTransportMode>,
) -> ReceiveSupervisor<Scripted> {
    ReceiveSupervisor::new(
        transports.clone(),
        ReceiveTimings::DEFAULT,
        TransportModeSink::new(mode_tx),
    )
}

fn mode_reporting(transports: Scripted) -> (Scripted, ReceiveSupervisor<Scripted>) {
    let (mode_tx, mode_rx) = watch::channel(ChatTransportMode::Polling);
    let transports = transports.watching(mode_rx);
    let supervisor = supervisor_reporting(&transports, mode_tx);
    (transports, supervisor)
}

impl Rig {
    async fn receive<T: ChatTransports>(
        &mut self,
        supervisor: &mut ReceiveSupervisor<T>,
    ) -> ReceiveExit {
        self.receive_on(supervisor, CHAT).await
    }

    async fn receive_on<T: ChatTransports>(
        &mut self,
        supervisor: &mut ReceiveSupervisor<T>,
        live_chat_id: &str,
    ) -> ReceiveExit {
        self.checked.send_replace(CheckedChat::Open {
            live_chat_id: live_chat_id.to_owned(),
        });
        self.receive_as_checked(supervisor, live_chat_id).await
    }

    async fn receive_as_checked<T: ChatTransports>(
        &mut self,
        supervisor: &mut ReceiveSupervisor<T>,
        live_chat_id: &str,
    ) -> ReceiveExit {
        let session = ChatSession {
            live_chat_id,
            broadcast_id: BROADCAST,
            checked_chat: &self.checked_rx,
            dedup: &mut self.dedup,
            health: &mut self.health,
            is_live: &mut self.is_live,
            cancel: &self.cancel,
        };
        supervisor.receive(&self.poller, session).await
    }

    fn published(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(event) = self.bus.try_recv() {
            events.push(event);
        }
        events
    }

    fn chat_ids(&mut self) -> Vec<String> {
        self.published()
            .into_iter()
            .filter(|event| event.kind == event_kinds::CHAT_MESSAGE)
            .map(|event| {
                serde_json::from_value::<ChatPayload>(event.payload[ChatPayload::KEY].clone())
                    .unwrap()
                    .platform_msg_id
            })
            .collect()
    }

    fn reports(&self) -> Vec<PollLinkHealth> {
        self.reports.lock().unwrap().clone()
    }
}

fn ids(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|id| (*id).to_owned()).collect()
}

fn polling_until_the_reprobe() -> Scripted {
    (1..=6).fold(
        Scripted::new().refuses(StreamOutcome::ProtocolNotOffered),
        |script, page| script.polls(page_every(100_000, &format!("p-{page}"))),
    )
}

const MOVED_ON_AT: Duration = Duration::from_secs(1);
const LONG_PAUSE: Duration = Duration::from_secs(1_000);

fn other_chat() -> CheckedChat {
    CheckedChat::Open {
        live_chat_id: OTHER_CHAT.to_owned(),
    }
}

fn long_poll_interval() -> Scripted {
    Scripted::new()
        .refuses(StreamOutcome::ProtocolNotOffered)
        .polls(page_every(
            u64::try_from(LONG_PAUSE.as_millis()).unwrap(),
            "p-1",
        ))
}

fn quiet_then_closed(token: &str, ids: &[&str], quiet: Duration) -> Vec<Item> {
    vec![
        Item::Page(page(token, ids)),
        Item::Quiet(quiet),
        Item::End(StreamOutcome::Closed),
    ]
}

mod streaming {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn receives_live_stream_without_polling() {
        let transports = Scripted::new().streams(vec![Item::Page(page("s-1", &["m-1", "m-2"]))]);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            (transports.calls(), rig.chat_ids()),
            (vec![open(None)], ids(&["m-1", "m-2"]))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn reopens_closed_stream_from_resume_token_after_reconnect_pause() {
        let transports = Scripted::new().streams(vec![
            Item::Page(page("s-1", &["m-1"])),
            Item::End(StreamOutcome::Closed),
        ]);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            transports.timeline(),
            [(open(None), Duration::ZERO), (open(Some("s-1")), RECONNECT)]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn long_interval_mode_stretches_reconnect_pause() {
        let transports = Scripted::new()
            .in_long_interval_mode()
            .streams(vec![Item::End(StreamOutcome::Closed)]);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(transports.gaps(), [LONG_INTERVAL]);
    }

    #[tokio::test(start_paused = true)]
    async fn new_live_chat_opens_without_previous_resume_token() {
        let transports = Scripted::new().streams(vec![Item::Page(page("s-1", &["m-1"]))]);
        let mut rig = rig();
        let mut supervisor = supervisor(&transports);

        rig.receive_on(&mut supervisor, CHAT).await;
        rig.receive_on(&mut supervisor, OTHER_CHAT).await;

        assert_eq!(transports.calls(), [open(None), open(None)]);
    }
}

mod fallback {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::page_interval(10_000, false, Duration::from_secs(10))]
    #[case::floor(1_000, false, POLL_FLOOR)]
    #[case::long_interval(10_000, true, LONG_INTERVAL)]
    #[tokio::test(start_paused = true)]
    async fn polls_at_interval_when_stream_is_not_offered(
        #[case] interval_ms: u64,
        #[case] long_interval: bool,
        #[case] wait: Duration,
    ) {
        let mut transports = Scripted::new()
            .refuses(StreamOutcome::ProtocolNotOffered)
            .polls(page_every(interval_ms, "p-1"))
            .polls(page_every(interval_ms, "p-2"));
        if long_interval {
            transports = transports.in_long_interval_mode();
        }
        let mut rig = rig();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            (exit, transports.timeline()),
            (
                ReceiveExit::Stop,
                vec![
                    (open(None), Duration::ZERO),
                    (poll(None), Duration::ZERO),
                    (poll(Some("p-1")), wait),
                    (poll(Some("p-2")), wait * 2),
                ]
            )
        );
    }

    #[tokio::test(start_paused = true)]
    async fn polls_after_three_failures_with_backoff() {
        let transports = Scripted::new()
            .refuses_times(3, broken)
            .polls(page("p-1", &[]));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        let gaps = transports.gaps();
        assert_eq!(
            transports.calls()[..4],
            [open(None), open(None), open(None), poll(None)]
        );
        for (gap, ceiling) in gaps.iter().zip(BACKOFF_CEILINGS) {
            assert!(*gap <= ceiling, "{gaps:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn page_resets_failure_count() {
        let transports = Scripted::new()
            .refuses_times(2, broken)
            .streams(vec![Item::Page(page("s-1", &["m-1"])), Item::End(broken())])
            .refuses(broken());
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert!(
            transports
                .calls()
                .iter()
                .all(|call| matches!(call, Call::Open(_))),
            "{:?}",
            transports.calls()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_republish_stream_messages_after_handover() {
        let transports = Scripted::new()
            .streams(vec![
                Item::Page(page("s-1", &["m-1", "m-2"])),
                Item::End(broken()),
            ])
            .refuses_times(2, broken)
            .polls(page("p-1", &["m-1", "m-2", "m-3"]));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            (rig.chat_ids(), transports.calls().get(3).cloned()),
            (ids(&["m-1", "m-2", "m-3"]), Some(poll(None)))
        );
    }
}

mod reprobe {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn opens_stream_without_poll_token_after_reprobe_interval() {
        let transports = polling_until_the_reprobe();
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        let timeline = transports.timeline();
        assert_eq!(
            (timeline.len(), timeline.last().cloned()),
            (8, Some((open(None), REPROBE)))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn switches_to_streaming_on_success() {
        let transports = polling_until_the_reprobe().streams(vec![
            Item::Page(page("s-1", &["m-1"])),
            Item::End(StreamOutcome::Closed),
        ]);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        let timeline = transports.timeline();
        assert_eq!(
            timeline[7..],
            [
                (open(None), REPROBE),
                (open(Some("s-1")), REPROBE + RECONNECT)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn returns_to_polling_after_one_failure() {
        let transports = polling_until_the_reprobe()
            .refuses(broken())
            .polls(page_every(100_000, "p-7"));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        let calls = transports.calls();
        assert!(
            matches!(calls[7..9], [Call::Open(None), Call::Poll(_)]),
            "{calls:?}"
        );
    }
}

mod quota {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_until_reset_margin_then_resolves() {
        let transports = Scripted::new().refuses(StreamOutcome::QuotaExhausted);
        let mut rig = rig();
        let started = Instant::now();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            (exit, started.elapsed()),
            (ReceiveExit::Resolve, RESET_WAKE)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn resumes_on_stream_after_exhaustion_while_polling() {
        let transports = Scripted::new()
            .refuses(StreamOutcome::ProtocolNotOffered)
            .poll_fails(StreamOutcome::QuotaExhausted);
        let mut rig = rig();
        let mut supervisor = supervisor(&transports);

        rig.receive(&mut supervisor).await;
        rig.receive(&mut supervisor).await;

        assert_eq!(transports.calls(), [open(None), poll(None), open(None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn reset_wait_ignores_check_moving_on() {
        let transports = Scripted::new().refuses(StreamOutcome::QuotaExhausted);
        let mut rig = rig();
        let checked = Arc::clone(&rig.checked);
        let mut supervisor = supervisor(&transports);
        let started = Instant::now();

        let (exit, ()) = tokio::join!(rig.receive(&mut supervisor), async {
            tokio::time::sleep(MOVED_ON_AT).await;
            checked.send_replace(CheckedChat::Ended);
        });

        assert_eq!(
            (exit, started.elapsed()),
            (ReceiveExit::Resolve, RESET_WAKE)
        );
    }
}

mod throttle {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_retry_after_before_reopening() {
        let transports = Scripted::new().refuses(throttled(Duration::from_secs(30)));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(transports.gaps(), [Duration::from_secs(30)]);
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_retrying_through_five_in_row() {
        let transports = Scripted::new().refuses_times(5, || throttled(Duration::from_secs(1)));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(transports.gaps(), [Duration::from_secs(1); 5]);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_quota_reset_on_sixth_in_row() {
        let transports = Scripted::new().refuses_times(6, || throttled(Duration::from_secs(1)));
        let mut rig = rig();
        let started = Instant::now();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        let last_open = transports.timeline().last().unwrap().1;
        assert_eq!(
            (
                exit,
                transports.calls().len(),
                started.elapsed() - last_open
            ),
            (ReceiveExit::Resolve, 6, RESET_WAKE)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn reports_link_lost() {
        let transports = Scripted::new().refuses_times(3, || throttled(Duration::from_secs(1)));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(rig.reports(), [PollLinkHealth::Lost]);
    }
}

mod local_limiter {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_hint_before_reopening() {
        let hint = Duration::from_secs(12);
        let transports = Scripted::new().refuses(locally_throttled(hint));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(transports.gaps(), [hint]);
    }

    #[tokio::test(start_paused = true)]
    async fn never_waits_for_quota_reset() {
        let transports =
            Scripted::new().refuses_times(7, || locally_throttled(Duration::from_secs(1)));
        let mut rig = rig();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            (exit, transports.gaps()),
            (ReceiveExit::Stop, vec![Duration::from_secs(1); 7])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn never_reports_link_lost() {
        let transports =
            Scripted::new().refuses_times(7, || locally_throttled(Duration::from_secs(1)));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(rig.reports(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn leaves_throttle_streak_unchanged() {
        let second = Duration::from_secs(1);
        let transports = Scripted::new()
            .refuses_times(3, || throttled(second))
            .refuses_times(3, || locally_throttled(second))
            .refuses_times(3, || throttled(second));
        let mut rig = rig();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        assert_eq!((exit, transports.calls().len()), (ReceiveExit::Resolve, 9));
    }
}

mod unauthorized {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn refreshes_token_then_reopens_at_once() {
        let transports = Scripted::new().refuses(StreamOutcome::Unauthorized);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            transports.timeline(),
            [
                (open(None), Duration::ZERO),
                (Call::Refresh, Duration::ZERO),
                (open(None), Duration::ZERO),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn backs_off_without_refresh_on_second_in_row() {
        let transports = Scripted::new().refuses_times(2, || StreamOutcome::Unauthorized);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        let gaps = transports.gaps();
        assert_eq!(
            transports.calls(),
            [open(None), Call::Refresh, open(None), open(None)]
        );
        assert!(gaps[2] <= BACKOFF_CEILINGS[0], "{gaps:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn page_rearms_refresh() {
        let transports = Scripted::new()
            .refuses(StreamOutcome::Unauthorized)
            .streams(vec![
                Item::Page(page("s-1", &["m-1"])),
                Item::End(StreamOutcome::Unauthorized),
            ]);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            transports.calls(),
            [
                open(None),
                Call::Refresh,
                open(None),
                Call::Refresh,
                open(Some("s-1"))
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_refresh_counts_as_stream_failure() {
        let transports = Scripted::new()
            .refuses(StreamOutcome::Unauthorized)
            .refresh_fails()
            .refuses_times(2, broken)
            .polls(page("p-1", &[]));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            transports.calls()[..5],
            [
                open(None),
                Call::Refresh,
                open(None),
                open(None),
                poll(None)
            ]
        );
    }
}

mod chat_end {
    use rstest::rstest;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stream_event_publishes_one_offline_and_ends_broadcast() {
        let transports = Scripted::new().streams(vec![
            Item::Page(page_of(
                "s-1",
                vec![text_item("m-1"), ended_item("end-1")],
                PAGE_INTERVAL_MS,
            )),
            Item::End(StreamOutcome::ChatEnded),
        ]);
        let mut rig = rig();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        let offline = rig
            .published()
            .into_iter()
            .filter(|event| event.kind == event_kinds::STREAM_OFFLINE)
            .count();
        assert_eq!(
            (exit, offline, rig.is_live),
            (ReceiveExit::BroadcastEnded, 1, false)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stream_outcome_ends_broadcast() {
        let transports = Scripted::new().streams(vec![
            Item::Page(page("s-1", &["m-1"])),
            Item::End(StreamOutcome::ChatEnded),
        ]);
        let mut rig = rig();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(exit, ReceiveExit::BroadcastEnded);
    }

    #[tokio::test(start_paused = true)]
    async fn stream_outcome_forgets_resume_token() {
        let transports = Scripted::new().streams(vec![
            Item::Page(page("s-1", &["m-1"])),
            Item::End(StreamOutcome::ChatEnded),
        ]);
        let mut rig = rig();
        let mut supervisor = supervisor(&transports);

        rig.receive(&mut supervisor).await;
        rig.receive(&mut supervisor).await;

        assert_eq!(transports.calls(), [open(None), open(None)]);
    }

    #[rstest]
    #[case::refusal(Scripted::new()
        .refuses(StreamOutcome::ProtocolNotOffered)
        .poll_fails(StreamOutcome::ChatEnded))]
    #[case::event(Scripted::new()
        .refuses(StreamOutcome::ProtocolNotOffered)
        .polls(page_of("p-1", vec![ended_item("end-1")], PAGE_INTERVAL_MS)))]
    #[tokio::test(start_paused = true)]
    async fn ends_broadcast_while_polling(#[case] transports: Scripted) {
        let mut rig = rig();

        let exit = rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(exit, ReceiveExit::BroadcastEnded);
    }
}

mod cancel {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::held_stream(Scripted::new().streams(vec![Item::Hold]))]
    #[case::quota_wait(Scripted::new()
        .resetting_in(Duration::from_secs(3600))
        .refuses(StreamOutcome::QuotaExhausted))]
    #[tokio::test(start_paused = true)]
    async fn stops_at_once(#[case] transports: Scripted) {
        let mut rig = rig();
        let cancel = rig.cancel.clone();
        let opened = Arc::clone(&transports.opened);
        let mut supervisor = supervisor(&transports);
        let started = Instant::now();

        let (exit, ()) = tokio::join!(rig.receive(&mut supervisor), async {
            opened.notified().await;
            cancel.cancel();
        });

        assert_eq!(
            (exit, started.elapsed()),
            (ReceiveExit::Stop, Duration::ZERO)
        );
    }
}

mod broadcast_check {
    use rstest::rstest;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_for_open_stream_to_end_when_check_moves_on() {
        const HELD_FOR: Duration = Duration::from_secs(60);
        let release = Arc::new(Notify::new());
        let transports = Scripted::new().streams(vec![
            Item::Page(page("s-1", &["m-1"])),
            Item::HoldUntil(Arc::clone(&release)),
            Item::End(StreamOutcome::Closed),
        ]);
        let mut rig = rig();
        let checked = Arc::clone(&rig.checked);
        let opened = Arc::clone(&transports.opened);
        let mut supervisor = supervisor(&transports);
        let started = Instant::now();

        let (exit, ()) = tokio::join!(rig.receive(&mut supervisor), async {
            opened.notified().await;
            checked.send_replace(CheckedChat::Ended);
            tokio::time::sleep(HELD_FOR).await;
            release.notify_one();
        });

        assert_eq!(
            (exit, started.elapsed(), transports.calls()),
            (ReceiveExit::Resolve, HELD_FOR, vec![open(None)])
        );
    }

    #[rstest]
    #[case::poll_interval(long_poll_interval(), vec![open(None), poll(None)])]
    #[case::reconnect(Scripted::new().streams(vec![Item::End(StreamOutcome::Closed)]), vec![open(None)])]
    #[case::throttle(Scripted::new().refuses(throttled(LONG_PAUSE)), vec![open(None)])]
    #[case::local_throttle(Scripted::new().refuses(locally_throttled(LONG_PAUSE)), vec![open(None)])]
    #[tokio::test(start_paused = true)]
    async fn cuts_pause_short_when_check_moves_on(
        #[case] transports: Scripted,
        #[case] expected_calls: Vec<Call>,
        #[values(CheckedChat::Ended, other_chat())] moved_to: CheckedChat,
    ) {
        let mut rig = rig();
        let checked = Arc::clone(&rig.checked);
        let mut supervisor = supervisor(&transports);
        let started = Instant::now();

        let (exit, ()) = tokio::join!(rig.receive(&mut supervisor), async {
            tokio::time::sleep(MOVED_ON_AT).await;
            checked.send_replace(moved_to);
        });

        assert_eq!(
            (exit, started.elapsed(), transports.calls()),
            (ReceiveExit::Resolve, MOVED_ON_AT, expected_calls)
        );
    }

    #[rstest]
    #[case::ended(CheckedChat::Ended)]
    #[case::new_chat(other_chat())]
    #[tokio::test(start_paused = true)]
    async fn skips_backoff_after_check_moves_on(#[case] moved_to: CheckedChat) {
        const HELD_FOR: Duration = Duration::from_secs(60);
        let release = Arc::new(Notify::new());
        let transports = Scripted::new().streams(vec![
            Item::HoldUntil(Arc::clone(&release)),
            Item::End(broken()),
        ]);
        let mut rig = rig();
        let checked = Arc::clone(&rig.checked);
        let opened = Arc::clone(&transports.opened);
        let mut supervisor = supervisor(&transports);
        let started = Instant::now();

        let (exit, ()) = tokio::join!(rig.receive(&mut supervisor), async {
            opened.notified().await;
            tokio::time::sleep(HELD_FOR).await;
            checked.send_replace(moved_to);
            release.notify_one();
        });

        assert_eq!(
            (exit, started.elapsed(), transports.calls()),
            (ReceiveExit::Resolve, HELD_FOR, vec![open(None)])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn dropped_check_never_cuts_pause_short() {
        const INTERVAL: Duration = Duration::from_secs(10);
        let transports = Scripted::new()
            .refuses(StreamOutcome::ProtocolNotOffered)
            .polls(page_every(
                u64::try_from(INTERVAL.as_millis()).unwrap(),
                "p-1",
            ));
        let mut rig = rig();
        let unwatched = Arc::new(watch::channel(CheckedChat::Ended).0);
        let checked = std::mem::replace(&mut rig.checked, unwatched);
        let mut supervisor = supervisor(&transports);

        let (exit, ()) = tokio::join!(rig.receive_as_checked(&mut supervisor, CHAT), async {
            tokio::time::sleep(MOVED_ON_AT).await;
            drop(checked);
        });

        assert_eq!(
            (exit, transports.timeline()),
            (
                ReceiveExit::Stop,
                vec![
                    (open(None), Duration::ZERO),
                    (poll(None), Duration::ZERO),
                    (poll(Some("p-1")), INTERVAL),
                ]
            )
        );
    }

    #[rstest]
    #[case::ended(CheckedChat::Ended)]
    #[case::new_chat(other_chat())]
    #[tokio::test(start_paused = true)]
    async fn resolves_without_opening_when_check_names_other_chat(#[case] checked: CheckedChat) {
        let transports = Scripted::new().streams(vec![Item::Hold]);
        let mut rig = rig();
        rig.checked.send_replace(checked);

        let exit = rig
            .receive_as_checked(&mut supervisor(&transports), CHAT)
            .await;

        assert_eq!(
            (exit, transports.calls()),
            (ReceiveExit::Resolve, Vec::new())
        );
    }
}

mod silence_tiers {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::one_second_short_of_quiet(
        false,
        quiet_then_closed("s-1", &["m-1"], QUIET_AFTER - Duration::from_secs(1)),
        None,
        vec![QUIET_AFTER - Duration::from_secs(1) + RECONNECT],
    )]
    #[case::quiet_with_no_item_ever(
        false,
        quiet_then_closed("s-1", &[], QUIET_AFTER),
        None,
        vec![QUIET_AFTER + QUIET_RECONNECT],
    )]
    #[case::quiet_since_last_item(
        false,
        quiet_then_closed("s-1", &["m-1"], QUIET_AFTER),
        None,
        vec![QUIET_AFTER + QUIET_RECONNECT],
    )]
    #[case::fresh_item_after_quiet_spell(
        false,
        quiet_then_closed("s-1", &["m-1"], QUIET_AFTER),
        Some(quiet_then_closed("s-2", &["m-2"], Duration::ZERO)),
        vec![QUIET_AFTER + QUIET_RECONNECT, RECONNECT],
    )]
    #[case::only_repeated_item_after_quiet_spell(
        false,
        quiet_then_closed("s-1", &["m-1"], QUIET_AFTER),
        Some(quiet_then_closed("s-2", &["m-1"], Duration::ZERO)),
        vec![QUIET_AFTER + QUIET_RECONNECT, QUIET_RECONNECT],
    )]
    #[case::one_second_short_of_silent(
        false,
        quiet_then_closed("s-1", &["m-1"], SILENT_AFTER - Duration::from_secs(1)),
        None,
        vec![SILENT_AFTER - Duration::from_secs(1) + QUIET_RECONNECT],
    )]
    #[case::silent_since_last_item(
        false,
        quiet_then_closed("s-1", &["m-1"], SILENT_AFTER),
        None,
        vec![SILENT_AFTER + SILENT_RECONNECT],
    )]
    #[case::fresh_item_after_silent_spell(
        false,
        quiet_then_closed("s-1", &["m-1"], SILENT_AFTER),
        Some(quiet_then_closed("s-2", &["m-2"], Duration::ZERO)),
        vec![SILENT_AFTER + SILENT_RECONNECT, RECONNECT],
    )]
    #[case::quiet_in_long_interval_mode(
        true,
        quiet_then_closed("s-1", &["m-1"], QUIET_AFTER),
        None,
        vec![QUIET_AFTER + LONG_INTERVAL],
    )]
    #[tokio::test(start_paused = true)]
    async fn reconnect_pause_follows_silence_tier(
        #[case] long_interval: bool,
        #[case] first: Vec<Item>,
        #[case] second: Option<Vec<Item>>,
        #[case] expected_gaps: Vec<Duration>,
    ) {
        let mut transports = Scripted::new().streams(first);
        if let Some(second) = second {
            transports = transports.streams(second);
        }
        if long_interval {
            transports = transports.in_long_interval_mode();
        }
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(transports.gaps(), expected_gaps);
    }
}

mod link_health {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn follows_link_state_across_transports() {
        let transports = Scripted::new()
            .streams(vec![Item::Page(page("s-1", &["m-1"])), Item::End(broken())])
            .refuses_times(2, broken)
            .polls(page("p-1", &[]));
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            rig.reports(),
            [
                PollLinkHealth::Healthy,
                PollLinkHealth::Lost,
                PollLinkHealth::Healthy
            ]
        );
    }
}

mod transport_mode {
    use rstest::rstest;

    use super::*;

    #[test]
    fn starts_as_streaming() {
        let (mode_tx, mode_rx) = watch::channel(ChatTransportMode::Polling);

        let _supervisor = supervisor_reporting(&Scripted::new(), mode_tx);

        assert_eq!(*mode_rx.borrow(), ChatTransportMode::Streaming);
    }

    #[rstest]
    #[case::protocol_not_offered(
        Scripted::new().refuses(StreamOutcome::ProtocolNotOffered),
        vec![
            (open(None), ChatTransportMode::Streaming),
            (poll(None), ChatTransportMode::Polling),
            (poll(Some("p-1")), ChatTransportMode::Polling),
        ],
    )]
    #[case::three_transport_failures(
        Scripted::new().refuses_times(3, broken),
        vec![
            (open(None), ChatTransportMode::Streaming),
            (open(None), ChatTransportMode::Streaming),
            (open(None), ChatTransportMode::Streaming),
            (poll(None), ChatTransportMode::Polling),
            (poll(Some("p-1")), ChatTransportMode::Polling),
        ],
    )]
    #[tokio::test(start_paused = true)]
    async fn publishes_polling_before_first_poll(
        #[case] script: Scripted,
        #[case] expected: Vec<(Call, ChatTransportMode)>,
    ) {
        let (transports, mut supervisor) = mode_reporting(script.polls(page("p-1", &[])));
        let mut rig = rig();

        rig.receive(&mut supervisor).await;

        assert_eq!(transports.modes(), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn publishes_streaming_on_first_page_after_polling() {
        let (transports, mut supervisor) =
            mode_reporting(polling_until_the_reprobe().streams(vec![
                Item::Page(page("s-1", &["m-1"])),
                Item::End(StreamOutcome::Closed),
            ]));
        let mut rig = rig();

        rig.receive(&mut supervisor).await;

        assert_eq!(
            transports.modes()[7..],
            [
                (open(None), ChatTransportMode::Polling),
                (open(Some("s-1")), ChatTransportMode::Streaming)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_reprobe_keeps_polling() {
        let (transports, mut supervisor) = mode_reporting(
            polling_until_the_reprobe()
                .refuses(broken())
                .polls(page_every(100_000, "p-7")),
        );
        let mut rig = rig();

        rig.receive(&mut supervisor).await;

        let after_fallback: Vec<_> = transports
            .mode_log()
            .into_iter()
            .skip(2)
            .map(|(_, mode, woke)| (mode, woke))
            .collect();
        assert_eq!(after_fallback, [(ChatTransportMode::Polling, false); 8]);
    }
}
