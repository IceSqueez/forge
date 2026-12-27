use std::sync::Arc;
use std::time::Duration;

use forge_events::{Event, EventSource};
use forge_net::DedupSet;
use forge_platform_core::{LiveViewerSource, PlatformError, ViewerReport, ViewerReportStream};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio_stream::wrappers::WatchStream;
use tracing::warn;

use crate::api::channel::{ChannelSnapshot, KickChannel};
use crate::api::rewards::{KickRewards, RedemptionRecord};
use crate::vocabulary::event_kinds;
use crate::vocabulary::fields::{reward as reward_fields, stream as stream_fields};

pub(crate) const CHANNEL_POLL_INTERVAL: Duration = Duration::from_secs(30);
pub(crate) const REDEMPTION_POLL_INTERVAL: Duration = Duration::from_secs(12);

pub(crate) use forge_platform_core::TokenSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PollerAuth {
    Authorized,
    AuthRequired,
}

pub struct KickViewerSource {
    reports: watch::Receiver<ViewerReport>,
    auth: watch::Receiver<PollerAuth>,
}

impl LiveViewerSource for KickViewerSource {
    fn viewer_reports(&self) -> ViewerReportStream {
        Box::pin(WatchStream::new(self.reports.clone()))
    }
}

impl KickViewerSource {
    pub(crate) fn subscribe(&self) -> watch::Receiver<ViewerReport> {
        self.reports.clone()
    }

    pub(crate) fn subscribe_auth(&self) -> watch::Receiver<PollerAuth> {
        self.auth.clone()
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        reports: watch::Receiver<ViewerReport>,
        auth: watch::Receiver<PollerAuth>,
    ) -> Self {
        Self { reports, auth }
    }
}

pub struct KickPollerHandle(AbortHandle);

impl KickPollerHandle {
    pub fn stop(&self) {
        self.0.abort();
    }
}

impl Drop for KickPollerHandle {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn spawn_kick_poller(
    channel: Arc<KickChannel>,
    rewards: Arc<KickRewards>,
    token_source: TokenSource,
    event_tx: mpsc::Sender<Event>,
) -> (KickViewerSource, KickPollerHandle) {
    let (viewer_tx, viewer_rx) = watch::channel(ViewerReport::Absent);
    let (auth_tx, auth_rx) = watch::channel(PollerAuth::Authorized);
    let task = tokio::spawn(run_loop(
        channel,
        rewards,
        token_source,
        event_tx,
        viewer_tx,
        auth_tx,
    ));
    (
        KickViewerSource {
            reports: viewer_rx,
            auth: auth_rx,
        },
        KickPollerHandle(task.abort_handle()),
    )
}

struct ChannelDelta {
    status_changed: bool,
    metadata_changed: bool,
}

fn diff_channel(prev: &ChannelSnapshot, next: &ChannelSnapshot) -> ChannelDelta {
    ChannelDelta {
        status_changed: prev.is_live != next.is_live,
        metadata_changed: prev.stream_title != next.stream_title
            || prev.category_id != next.category_id,
    }
}

fn status_payload(snapshot: &ChannelSnapshot) -> serde_json::Value {
    serde_json::json!({
        (stream_fields::IS_LIVE): snapshot.is_live,
        (stream_fields::STREAM_TITLE): snapshot.stream_title,
        (stream_fields::CATEGORY): {
            (stream_fields::CATEGORY_ID): snapshot.category_id,
            (stream_fields::CATEGORY_NAME): snapshot.category_name,
        },
    })
}

fn metadata_payload(snapshot: &ChannelSnapshot) -> serde_json::Value {
    serde_json::json!({
        (stream_fields::STREAM_TITLE): snapshot.stream_title,
        (stream_fields::CATEGORY): {
            (stream_fields::CATEGORY_ID): snapshot.category_id,
            (stream_fields::CATEGORY_NAME): snapshot.category_name,
        },
    })
}

fn redemption_payload(record: &RedemptionRecord) -> serde_json::Value {
    serde_json::json!({
        (reward_fields::ID): record.id,
        (reward_fields::REWARD): {
            (reward_fields::ID): record.reward_id,
            (reward_fields::REWARD_TITLE): record.reward_title,
        },
        (reward_fields::REDEEMER): {
            (reward_fields::REDEEMER_USER_ID): record.redeemer_user_id,
            (reward_fields::REDEEMER_USERNAME): record.redeemer_username,
        },
        (reward_fields::USER_INPUT): record.user_input,
    })
}

fn poll_failure(error: &PlatformError) -> String {
    match error {
        PlatformError::Http { status, .. } => format!("HTTP {status}"),
        PlatformError::Network { reason } => reason.clone(),
        other => other.to_string(),
    }
}

fn is_auth_loss(error: &PlatformError) -> bool {
    matches!(
        error,
        PlatformError::ReauthRequired { .. } | PlatformError::Auth { .. }
    )
}

#[derive(Debug, Clone, Copy)]
enum PollEndpoint {
    Channel,
    Redemptions,
}

impl PollEndpoint {
    fn name(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Redemptions => "redemptions",
        }
    }
}

struct AuthTracker {
    tx: watch::Sender<PollerAuth>,
    channel_lost: bool,
    redemptions_lost: bool,
}

impl AuthTracker {
    fn new(tx: watch::Sender<PollerAuth>) -> Self {
        Self {
            tx,
            channel_lost: false,
            redemptions_lost: false,
        }
    }

    fn flag(&mut self, endpoint: PollEndpoint) -> &mut bool {
        match endpoint {
            PollEndpoint::Channel => &mut self.channel_lost,
            PollEndpoint::Redemptions => &mut self.redemptions_lost,
        }
    }

    fn publish(&self) {
        let next = if self.channel_lost || self.redemptions_lost {
            PollerAuth::AuthRequired
        } else {
            PollerAuth::Authorized
        };
        self.tx.send_if_modified(|current| {
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        });
    }

    fn mark_lost(&mut self, endpoint: PollEndpoint) {
        let flag = self.flag(endpoint);
        let newly_lost = !*flag;
        *flag = true;
        if newly_lost {
            warn!(
                endpoint = endpoint.name(),
                "kick poller authorization lost, sign in to Kick again"
            );
        }
        self.publish();
    }

    fn mark_authorized(&mut self, endpoint: PollEndpoint) {
        *self.flag(endpoint) = false;
        self.publish();
    }
}

fn clear_viewer_report(viewer_tx: &watch::Sender<ViewerReport>) {
    viewer_tx.send_if_modified(|current| {
        if matches!(current, ViewerReport::Absent) {
            false
        } else {
            *current = ViewerReport::Absent;
            true
        }
    });
}

fn note_poll_failure(
    error: &PlatformError,
    auth: &mut AuthTracker,
    endpoint: PollEndpoint,
    viewer_tx: Option<&watch::Sender<ViewerReport>>,
    context: &'static str,
) {
    if is_auth_loss(error) {
        auth.mark_lost(endpoint);
        if let Some(viewer_tx) = viewer_tx {
            clear_viewer_report(viewer_tx);
        }
    } else {
        warn!(error = %poll_failure(error), "{context}");
    }
}

#[derive(Debug)]
struct EventSinkClosed;

async fn emit(
    event_tx: &mpsc::Sender<Event>,
    kind: &'static str,
    payload: serde_json::Value,
) -> Result<(), EventSinkClosed> {
    event_tx
        .send(Event::new(EventSource::Kick, kind, payload))
        .await
        .map_err(|_| EventSinkClosed)
}

async fn poll_channel(
    channel: &KickChannel,
    token_source: &TokenSource,
    event_tx: &mpsc::Sender<Event>,
    viewer_tx: &watch::Sender<ViewerReport>,
    auth: &mut AuthTracker,
    last_snapshot: &mut Option<ChannelSnapshot>,
) -> Result<(), EventSinkClosed> {
    let token = match token_source().await {
        Ok(token) => token,
        Err(error) => {
            note_poll_failure(
                &error,
                auth,
                PollEndpoint::Channel,
                Some(viewer_tx),
                "kick token unavailable",
            );
            return Ok(());
        }
    };

    let snapshot = match channel.get_channel(&token).await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            note_poll_failure(
                &error,
                auth,
                PollEndpoint::Channel,
                Some(viewer_tx),
                "kick channel poll failed",
            );
            return Ok(());
        }
    };
    auth.mark_authorized(PollEndpoint::Channel);

    let report = if snapshot.is_live {
        ViewerReport::Live {
            count: snapshot.viewer_count,
        }
    } else {
        ViewerReport::Absent
    };
    viewer_tx.send_replace(report);

    if let Some(prev) = last_snapshot.as_ref() {
        let delta = diff_channel(prev, &snapshot);
        if delta.status_changed {
            emit(
                event_tx,
                event_kinds::LIVESTREAM_STATUS_UPDATED,
                status_payload(&snapshot),
            )
            .await?;
        }
        if delta.metadata_changed {
            emit(
                event_tx,
                event_kinds::LIVESTREAM_METADATA_UPDATED,
                metadata_payload(&snapshot),
            )
            .await?;
        }
    }

    *last_snapshot = Some(snapshot);
    Ok(())
}

async fn poll_redemptions(
    rewards: &KickRewards,
    token_source: &TokenSource,
    event_tx: &mpsc::Sender<Event>,
    auth: &mut AuthTracker,
    seen: &mut DedupSet,
    seeded: &mut bool,
) -> Result<(), EventSinkClosed> {
    let token = match token_source().await {
        Ok(token) => token,
        Err(error) => {
            note_poll_failure(
                &error,
                auth,
                PollEndpoint::Redemptions,
                None,
                "kick token unavailable",
            );
            return Ok(());
        }
    };

    let records = match rewards.list_pending_redemptions(&token).await {
        Ok(records) => records,
        Err(error) => {
            note_poll_failure(
                &error,
                auth,
                PollEndpoint::Redemptions,
                None,
                "kick redemption poll failed",
            );
            return Ok(());
        }
    };
    auth.mark_authorized(PollEndpoint::Redemptions);

    let emit_allowed = *seeded;
    for record in &records {
        if seen.try_insert(record.id.clone()) && emit_allowed {
            emit(
                event_tx,
                event_kinds::CHANNEL_REWARD_REDEMPTION_UPDATED,
                redemption_payload(record),
            )
            .await?;
        }
    }
    seen.retain_present(records.iter().map(|r| r.id.as_str()));
    *seeded = true;
    Ok(())
}

async fn run_loop(
    channel: Arc<KickChannel>,
    rewards: Arc<KickRewards>,
    token_source: TokenSource,
    event_tx: mpsc::Sender<Event>,
    viewer_tx: watch::Sender<ViewerReport>,
    auth_tx: watch::Sender<PollerAuth>,
) {
    let mut auth = AuthTracker::new(auth_tx);
    let mut channel_interval = tokio::time::interval(CHANNEL_POLL_INTERVAL);
    channel_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut redemption_interval = tokio::time::interval(REDEMPTION_POLL_INTERVAL);
    redemption_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_snapshot: Option<ChannelSnapshot> = None;
    let mut seen = DedupSet::unbounded();
    let mut redemptions_seeded = false;

    loop {
        tokio::select! {
            _ = channel_interval.tick() => {
                if poll_channel(
                    &channel,
                    &token_source,
                    &event_tx,
                    &viewer_tx,
                    &mut auth,
                    &mut last_snapshot,
                )
                    .await
                    .is_err()
                {
                    break;
                }
            }
            _ = redemption_interval.tick() => {
                if poll_redemptions(
                    &rewards,
                    &token_source,
                    &event_tx,
                    &mut auth,
                    &mut seen,
                    &mut redemptions_seeded,
                )
                .await
                .is_err()
                {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::future::BoxFuture;
    use std::time::Duration as StdDuration;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TOKEN_SENTINEL: &str = "kick_token_sentinel";

    fn ok_token() -> TokenSource {
        Arc::new(|| {
            Box::pin(async { Ok::<_, PlatformError>(TOKEN_SENTINEL.to_owned()) })
                as BoxFuture<'static, _>
        })
    }

    fn failing_token(make: fn() -> PlatformError) -> TokenSource {
        Arc::new(move || Box::pin(async move { Err::<String, _>(make()) }) as BoxFuture<'static, _>)
    }

    fn auth_rejected() -> PlatformError {
        PlatformError::Auth {
            reason: "not authorized".to_owned(),
        }
    }

    fn reauth_required() -> PlatformError {
        PlatformError::ReauthRequired {
            platform: "kick".to_owned(),
        }
    }

    fn storage_unreadable() -> PlatformError {
        PlatformError::Storage {
            reason: "credential store unreadable".to_owned(),
        }
    }

    fn network_down() -> PlatformError {
        PlatformError::Network {
            reason: "error sending request".to_owned(),
        }
    }

    fn err_token() -> TokenSource {
        failing_token(auth_rejected)
    }

    fn viewer_sender() -> watch::Sender<ViewerReport> {
        watch::channel(ViewerReport::Absent).0
    }

    fn live_viewer_sender() -> watch::Sender<ViewerReport> {
        watch::channel(ViewerReport::Live { count: 5 }).0
    }

    fn tracker() -> AuthTracker {
        AuthTracker::new(watch::channel(PollerAuth::Authorized).0)
    }

    fn tracker_lost(endpoints: &[PollEndpoint]) -> AuthTracker {
        let mut tracker = AuthTracker::new(watch::channel(PollerAuth::AuthRequired).0);
        for endpoint in endpoints {
            *tracker.flag(*endpoint) = true;
        }
        tracker
    }

    fn published(tracker: &AuthTracker) -> PollerAuth {
        *tracker.tx.borrow()
    }

    const AUTH_LOST_MESSAGE: &str = "kick poller authorization lost, sign in to Kick again";

    const CHANNELS_ROUTE: &str = "/channels";
    const REDEMPTIONS_ROUTE: &str = "/channels/rewards/redemptions";

    async fn mount_status(server: &MockServer, route: &'static str, status: reqwest::StatusCode) {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(status.as_u16()))
            .mount(server)
            .await;
    }

    async fn mount_live_channel(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path(CHANNELS_ROUTE))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(channel_body(true, "T", 1, "C")),
            )
            .mount(server)
            .await;
    }

    async fn mount_no_redemptions(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path(REDEMPTIONS_ROUTE))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(serde_json::json!({ "data": [] })),
            )
            .mount(server)
            .await;
    }

    fn snapshot(
        is_live: bool,
        title: &str,
        category_id: u64,
        category_name: &str,
    ) -> ChannelSnapshot {
        ChannelSnapshot {
            broadcaster_user_id: 0,
            slug: String::new(),
            is_live,
            stream_title: title.to_owned(),
            category_id: Some(category_id),
            category_name: category_name.to_owned(),
            viewer_count: 0,
            started_at: None,
        }
    }

    fn record(id: &str) -> RedemptionRecord {
        RedemptionRecord {
            id: id.to_owned(),
            reward_id: "rw_1".to_owned(),
            reward_title: "Hydrate".to_owned(),
            redeemer_user_id: 42,
            redeemer_username: "alice".to_owned(),
            user_input: "drink water".to_owned(),
        }
    }

    fn channel_on(server: &MockServer) -> KickChannel {
        KickChannel::new(crate::test_support::api_at(&server.uri()))
    }

    fn rewards_on(server: &MockServer) -> KickRewards {
        KickRewards::new(crate::test_support::api_at(&server.uri()))
    }

    fn channel_body(
        is_live: bool,
        title: &str,
        category_id: u64,
        category_name: &str,
    ) -> serde_json::Value {
        serde_json::json!({
            "data": [{
                "broadcaster_user_id": 1,
                "stream_title": title,
                "category": { "id": category_id, "name": category_name },
                "stream": { "is_live": is_live }
            }]
        })
    }

    fn auth_lost_warnings(lines: &[crate::test_support::CapturedLine]) -> usize {
        auth_lost_endpoints(lines).len()
    }

    fn auth_lost_endpoints(lines: &[crate::test_support::CapturedLine]) -> Vec<String> {
        crate::test_support::forge_lines(lines)
            .iter()
            .filter(|line| {
                line.level == tracing::Level::WARN && line.message() == AUTH_LOST_MESSAGE
            })
            .filter_map(|line| line.field("endpoint").map(str::to_owned))
            .collect()
    }

    mod diff_channel {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::live_flip(
            snapshot(false, "Title", 1, "Cat"),
            snapshot(true, "Title", 1, "Cat"),
            true,
            false
        )]
        #[case::title_change(
            snapshot(true, "Old", 1, "Cat"),
            snapshot(true, "New", 1, "Cat"),
            false,
            true
        )]
        #[case::category_change(
            snapshot(true, "Title", 1, "Cat"),
            snapshot(true, "Title", 2, "Cat"),
            false,
            true
        )]
        #[case::identical(
            snapshot(true, "Title", 1, "Cat"),
            snapshot(true, "Title", 1, "Cat"),
            false,
            false
        )]
        fn reports_only_changed_parts(
            #[case] prev: ChannelSnapshot,
            #[case] next: ChannelSnapshot,
            #[case] status_changed: bool,
            #[case] metadata_changed: bool,
        ) {
            let delta = diff_channel(&prev, &next);

            assert_eq!(
                (delta.status_changed, delta.metadata_changed),
                (status_changed, metadata_changed)
            );
        }
    }

    mod payloads {
        use super::*;

        #[test]
        fn status_nests_category_beside_live_flag() {
            let payload = status_payload(&snapshot(true, "Stream Title", 77, "Just Chatting"));

            assert_eq!(
                payload,
                serde_json::json!({
                    "is_live": true,
                    "stream_title": "Stream Title",
                    "category": { "id": 77, "name": "Just Chatting" }
                })
            );
        }

        #[test]
        fn metadata_omits_live_flag() {
            let payload = metadata_payload(&snapshot(true, "Stream Title", 77, "Just Chatting"));

            assert_eq!(
                payload,
                serde_json::json!({
                    "stream_title": "Stream Title",
                    "category": { "id": 77, "name": "Just Chatting" }
                })
            );
        }

        #[test]
        fn redemption_nests_reward_and_redeemer() {
            let payload = redemption_payload(&record("rd_9"));

            assert_eq!(
                payload,
                serde_json::json!({
                    "id": "rd_9",
                    "reward": { "id": "rw_1", "title": "Hydrate" },
                    "redeemer": { "user_id": 42, "username": "alice" },
                    "user_input": "drink water"
                })
            );
        }
    }

    mod poll_channel {
        use rstest::rstest;

        use super::*;

        const BODY_SENTINEL: &str = "kick_poll_body_sentinel";

        async fn channel_serving(body: serde_json::Value) -> MockServer {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path(CHANNELS_ROUTE))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body))
                .mount(&server)
                .await;
            server
        }

        #[tokio::test]
        async fn first_poll_seeds_snapshot_silently() {
            let server = channel_serving(channel_body(true, "T", 1, "C")).await;
            let (tx, mut rx) = mpsc::channel(4);
            let mut last = None;

            poll_channel(
                &channel_on(&server),
                &ok_token(),
                &tx,
                &viewer_sender(),
                &mut tracker(),
                &mut last,
            )
            .await
            .unwrap();

            assert_eq!((last.is_some(), rx.try_recv().is_err()), (true, true));
        }

        #[tokio::test]
        async fn unchanged_data_emits_nothing() {
            let server = channel_serving(channel_body(true, "T", 1, "C")).await;
            let (tx, mut rx) = mpsc::channel(4);
            let mut last = Some(snapshot(true, "T", 1, "C"));

            poll_channel(
                &channel_on(&server),
                &ok_token(),
                &tx,
                &viewer_sender(),
                &mut tracker(),
                &mut last,
            )
            .await
            .unwrap();

            assert!(rx.try_recv().is_err());
        }

        #[rstest]
        #[case::live_flip(
            snapshot(false, "T", 1, "C"),
            channel_body(true, "T", 1, "C"),
            event_kinds::LIVESTREAM_STATUS_UPDATED,
            "is_live",
            serde_json::json!(true)
        )]
        #[case::title_change(
            snapshot(true, "Old", 1, "C"),
            channel_body(true, "New", 1, "C"),
            event_kinds::LIVESTREAM_METADATA_UPDATED,
            "stream_title",
            serde_json::json!("New")
        )]
        #[tokio::test]
        async fn change_emits_one_event(
            #[case] previous: ChannelSnapshot,
            #[case] body: serde_json::Value,
            #[case] expected_kind: &str,
            #[case] key: &str,
            #[case] expected_value: serde_json::Value,
        ) {
            let server = channel_serving(body).await;
            let (tx, mut rx) = mpsc::channel(4);
            let mut last = Some(previous);

            poll_channel(
                &channel_on(&server),
                &ok_token(),
                &tx,
                &viewer_sender(),
                &mut tracker(),
                &mut last,
            )
            .await
            .unwrap();

            let event = rx.try_recv().unwrap();
            assert_eq!(
                (
                    event.kind.as_str(),
                    &event.payload[key],
                    rx.try_recv().is_err()
                ),
                (expected_kind, &expected_value, true)
            );
        }

        #[rstest]
        #[case::token_rejected(failing_token(auth_rejected), None)]
        #[case::reauth_required(failing_token(reauth_required), None)]
        #[case::unauthorized(ok_token(), Some(reqwest::StatusCode::UNAUTHORIZED))]
        #[case::forbidden(ok_token(), Some(reqwest::StatusCode::FORBIDDEN))]
        #[tokio::test]
        async fn auth_loss_flags_auth_required_clearing_viewer_report(
            #[case] token_source: TokenSource,
            #[case] api_status: Option<reqwest::StatusCode>,
        ) {
            let server = MockServer::start().await;
            if let Some(status) = api_status {
                mount_status(&server, CHANNELS_ROUTE, status).await;
            }
            let (tx, mut rx) = mpsc::channel(4);
            let viewer_tx = live_viewer_sender();
            let mut auth = tracker();
            let mut last = None;

            let result = poll_channel(
                &channel_on(&server),
                &token_source,
                &tx,
                &viewer_tx,
                &mut auth,
                &mut last,
            )
            .await;

            assert!(result.is_ok(), "auth loss must not stop the loop");
            assert_eq!(
                (
                    published(&auth),
                    *viewer_tx.borrow(),
                    last.is_none(),
                    rx.try_recv().is_err()
                ),
                (PollerAuth::AuthRequired, ViewerReport::Absent, true, true)
            );
        }

        #[test]
        fn failure_log_omits_response_body() {
            let (result, lines) =
                crate::test_support::capture_blocking(tracing::Level::TRACE, async {
                    let server = MockServer::start().await;
                    Mock::given(method("GET"))
                        .and(path(CHANNELS_ROUTE))
                        .respond_with(
                            ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                                .set_body_string(format!("<html>{BODY_SENTINEL}")),
                        )
                        .mount(&server)
                        .await;
                    let (tx, _rx) = mpsc::channel(4);
                    poll_channel(
                        &channel_on(&server),
                        &ok_token(),
                        &tx,
                        &viewer_sender(),
                        &mut tracker(),
                        &mut None,
                    )
                    .await
                });

            assert!(result.is_ok(), "a failed poll must not stop the loop");
            let forge_lines: Vec<_> = crate::test_support::forge_lines(&lines)
                .into_iter()
                .filter(|line| !line.target.starts_with("forge_net"))
                .collect();
            assert!(
                forge_lines
                    .iter()
                    .any(|line| line.message() == "kick channel poll failed"),
                "the failure must still be reported: {forge_lines:?}"
            );
            for line in forge_lines {
                assert!(
                    !line.mentions(BODY_SENTINEL),
                    "response body reached a {} line: {:?}",
                    line.level,
                    line.fields
                );
            }
        }

        #[rstest]
        #[case::storage(storage_unreadable)]
        #[case::network(network_down)]
        fn non_auth_token_failure_warns_keeping_auth_and_viewers(
            #[case] make: fn() -> PlatformError,
        ) {
            let ((auth, viewers), lines) =
                crate::test_support::capture_blocking(tracing::Level::TRACE, async move {
                    let server = MockServer::start().await;
                    let (tx, _rx) = mpsc::channel(4);
                    let viewer_tx = live_viewer_sender();
                    let mut auth = tracker();
                    poll_channel(
                        &channel_on(&server),
                        &failing_token(make),
                        &tx,
                        &viewer_tx,
                        &mut auth,
                        &mut None,
                    )
                    .await
                    .unwrap();
                    (published(&auth), *viewer_tx.borrow())
                });

            assert_eq!(
                (auth, viewers, auth_lost_warnings(&lines)),
                (PollerAuth::Authorized, ViewerReport::Live { count: 5 }, 0)
            );
            assert!(
                crate::test_support::forge_lines(&lines).iter().any(|line| {
                    line.level == tracing::Level::WARN && line.message() == "kick token unavailable"
                }),
                "{lines:?}"
            );
        }
    }

    mod poll_failure_text {
        use rstest::rstest;

        use super::*;

        #[test]
        fn drops_response_body() {
            let rendered = poll_failure(&PlatformError::Http {
                status: 500,
                body: "<html>kick_poll_body_sentinel</html>".to_owned(),
            });

            assert!(
                !rendered.contains("kick_poll_body_sentinel"),
                "response body leaked into {rendered:?}"
            );
        }

        #[rstest]
        #[case::http(
            PlatformError::Http {
                status: 500,
                body: "<html>kick_poll_body_sentinel</html>".to_owned(),
            },
            "HTTP 500"
        )]
        #[case::network(
            PlatformError::Network {
                reason: "error sending request".to_owned(),
            },
            "error sending request"
        )]
        #[case::auth(
            PlatformError::Auth {
                reason: "channel token rejected (401)".to_owned(),
            },
            "channel token rejected (401)"
        )]
        #[case::rate_limited(
            PlatformError::RateLimited {
                retry_after: Duration::from_secs(30),
            },
            "30"
        )]
        fn keeps_diagnostic(#[case] error: PlatformError, #[case] must_keep: &str) {
            let rendered = poll_failure(&error);

            assert!(
                rendered.contains(must_keep),
                "lost diagnostic {must_keep:?} in {rendered:?}"
            );
        }
    }

    mod poll_redemptions {
        use rstest::rstest;

        use super::*;

        fn pending(ids: &[&str]) -> serde_json::Value {
            let data: Vec<serde_json::Value> = ids
                .iter()
                .map(|id| {
                    serde_json::json!({ "id": id, "reward": { "id": "rw_1", "title": "Hydrate" } })
                })
                .collect();
            serde_json::json!({ "data": data })
        }

        async fn answering_in_turn(bodies: &[serde_json::Value]) -> MockServer {
            let server = MockServer::start().await;
            for body in bodies {
                Mock::given(method("GET"))
                    .and(path(REDEMPTIONS_ROUTE))
                    .respond_with(
                        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body.clone()),
                    )
                    .up_to_n_times(1)
                    .mount(&server)
                    .await;
            }
            server
        }

        struct Polling {
            rewards: KickRewards,
            tx: mpsc::Sender<Event>,
            rx: mpsc::Receiver<Event>,
            seen: DedupSet,
            seeded: bool,
        }

        impl Polling {
            fn over(server: &MockServer) -> Self {
                let (tx, rx) = mpsc::channel(8);
                Self {
                    rewards: rewards_on(server),
                    tx,
                    rx,
                    seen: DedupSet::unbounded(),
                    seeded: false,
                }
            }

            async fn poll(&mut self) {
                poll_redemptions(
                    &self.rewards,
                    &ok_token(),
                    &self.tx,
                    &mut tracker(),
                    &mut self.seen,
                    &mut self.seeded,
                )
                .await
                .unwrap();
            }

            fn emitted_ids(&mut self) -> Vec<String> {
                let mut ids = Vec::new();
                while let Ok(event) = self.rx.try_recv() {
                    assert_eq!(event.kind, event_kinds::CHANNEL_REWARD_REDEMPTION_UPDATED);
                    ids.push(event.payload["id"].as_str().unwrap_or_default().to_owned());
                }
                ids
            }
        }

        #[rstest]
        #[case::token_rejected(failing_token(auth_rejected), None)]
        #[case::reauth_required(failing_token(reauth_required), None)]
        #[case::unauthorized(ok_token(), Some(reqwest::StatusCode::UNAUTHORIZED))]
        #[case::forbidden(ok_token(), Some(reqwest::StatusCode::FORBIDDEN))]
        #[tokio::test]
        async fn auth_loss_flags_auth_required_without_seeding(
            #[case] token_source: TokenSource,
            #[case] api_status: Option<reqwest::StatusCode>,
        ) {
            let server = MockServer::start().await;
            if let Some(status) = api_status {
                mount_status(&server, REDEMPTIONS_ROUTE, status).await;
            }
            let (tx, mut rx) = mpsc::channel(4);
            let mut auth = tracker();
            let mut seeded = false;

            let result = poll_redemptions(
                &rewards_on(&server),
                &token_source,
                &tx,
                &mut auth,
                &mut DedupSet::unbounded(),
                &mut seeded,
            )
            .await;

            assert!(result.is_ok(), "auth loss must not stop the loop");
            assert_eq!(
                (published(&auth), seeded, rx.try_recv().is_err()),
                (PollerAuth::AuthRequired, false, true)
            );
        }

        #[tokio::test]
        async fn first_poll_seeds_silently_marking_ids() {
            let server = answering_in_turn(&[pending(&["rd_1", "rd_2"])]).await;
            let mut polling = Polling::over(&server);

            polling.poll().await;

            assert_eq!(
                (
                    polling.emitted_ids(),
                    polling.seeded,
                    polling.seen.contains("rd_1"),
                    polling.seen.contains("rd_2")
                ),
                (Vec::<String>::new(), true, true, true)
            );
        }

        #[tokio::test]
        async fn emits_only_new_ids_after_seed() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path(REDEMPTIONS_ROUTE))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                        "data": [
                            { "id": "rd_1", "reward": { "id": "rw_1", "title": "Hydrate" },
                              "redeemer": { "user_id": 42, "username": "alice" }, "user_input": "" },
                            { "id": "rd_new", "reward": { "id": "rw_1", "title": "Hydrate" },
                              "redeemer": { "user_id": 7, "username": "bob" }, "user_input": "hi" }
                        ]
                    })),
                )
                .mount(&server)
                .await;
            let mut polling = Polling::over(&server);
            polling.seen.try_insert("rd_1".to_owned());
            polling.seeded = true;

            polling.poll().await;

            assert_eq!(polling.emitted_ids(), vec!["rd_new".to_owned()]);
        }

        #[tokio::test]
        async fn never_re_emits_still_pending_id() {
            let server =
                answering_in_turn(&[pending(&["a", "b"]), pending(&["a", "b", "c"])]).await;
            let mut polling = Polling::over(&server);
            polling.poll().await;
            assert!(
                polling.emitted_ids().is_empty(),
                "the seeding poll must emit nothing"
            );

            polling.poll().await;

            assert_eq!(polling.emitted_ids(), vec!["c".to_owned()]);
        }

        #[tokio::test]
        async fn prunes_resolved_ids() {
            let server = answering_in_turn(&[
                pending(&["a", "b"]),
                pending(&["a", "b", "c"]),
                pending(&["a"]),
            ])
            .await;
            let mut polling = Polling::over(&server);
            polling.poll().await;
            polling.poll().await;

            polling.poll().await;

            assert_eq!(
                (
                    polling.seen.contains("a"),
                    polling.seen.contains("b"),
                    polling.seen.contains("c")
                ),
                (true, false, false)
            );
        }
    }

    mod auth_tracker {
        use rstest::rstest;

        use super::*;

        async fn run_cycles(
            channel_server: &MockServer,
            redemptions_server: &MockServer,
            auth: &mut AuthTracker,
            cycles: usize,
        ) {
            let (tx, _rx) = mpsc::channel(4);
            let viewer_tx = viewer_sender();
            let mut last = None;
            let mut seen = DedupSet::unbounded();
            let mut seeded = false;
            for _ in 0..cycles {
                poll_channel(
                    &channel_on(channel_server),
                    &ok_token(),
                    &tx,
                    &viewer_tx,
                    auth,
                    &mut last,
                )
                .await
                .unwrap();
                poll_redemptions(
                    &rewards_on(redemptions_server),
                    &ok_token(),
                    &tx,
                    auth,
                    &mut seen,
                    &mut seeded,
                )
                .await
                .unwrap();
            }
        }

        #[derive(Clone, Copy, Debug)]
        enum Endpoint {
            Channel,
            Redemptions,
        }

        #[rstest]
        #[case::channel(Endpoint::Channel)]
        #[case::redemptions(Endpoint::Redemptions)]
        #[tokio::test]
        async fn successful_poll_restores_authorized(#[case] endpoint: Endpoint) {
            let server = MockServer::start().await;
            mount_live_channel(&server).await;
            mount_no_redemptions(&server).await;
            let (tx, _rx) = mpsc::channel(4);

            let auth = match endpoint {
                Endpoint::Channel => {
                    let mut auth = tracker_lost(&[PollEndpoint::Channel]);
                    poll_channel(
                        &channel_on(&server),
                        &ok_token(),
                        &tx,
                        &viewer_sender(),
                        &mut auth,
                        &mut None,
                    )
                    .await
                    .unwrap();
                    auth
                }
                Endpoint::Redemptions => {
                    let mut auth = tracker_lost(&[PollEndpoint::Redemptions]);
                    poll_redemptions(
                        &rewards_on(&server),
                        &ok_token(),
                        &tx,
                        &mut auth,
                        &mut DedupSet::unbounded(),
                        &mut false,
                    )
                    .await
                    .unwrap();
                    auth
                }
            };

            assert_eq!(published(&auth), PollerAuth::Authorized);
        }

        fn repeatedly_unauthorized()
        -> ((PollerAuth, String), Vec<crate::test_support::CapturedLine>) {
            crate::test_support::capture_blocking(tracing::Level::TRACE, async {
                let server = MockServer::start().await;
                mount_status(&server, CHANNELS_ROUTE, reqwest::StatusCode::UNAUTHORIZED).await;
                mount_status(
                    &server,
                    REDEMPTIONS_ROUTE,
                    reqwest::StatusCode::UNAUTHORIZED,
                )
                .await;
                let mut auth = tracker();
                run_cycles(&server, &server, &mut auth, 3).await;
                (published(&auth), server.uri())
            })
        }

        #[test]
        fn warns_once_per_lost_endpoint() {
            let ((auth, _uri), lines) = repeatedly_unauthorized();

            let mut endpoints = auth_lost_endpoints(&lines);
            endpoints.sort();
            assert_eq!(
                (auth, endpoints),
                (
                    PollerAuth::AuthRequired,
                    vec!["channel".to_owned(), "redemptions".to_owned()]
                ),
                "{lines:?}"
            );
        }

        #[test]
        fn logs_leak_neither_token_nor_url() {
            let ((_auth, uri), lines) = repeatedly_unauthorized();

            for line in crate::test_support::forge_lines(&lines) {
                assert!(
                    !line.mentions(TOKEN_SENTINEL) && !line.mentions(&uri),
                    "token or URL reached a {} line: {:?}",
                    line.level,
                    line.fields
                );
            }
        }

        #[test]
        fn healthy_endpoint_never_masks_lost_one() {
            let ((states, tracker_state), lines) =
                crate::test_support::capture_blocking(tracing::Level::TRACE, async {
                    let healthy = MockServer::start().await;
                    mount_live_channel(&healthy).await;
                    let rejected = MockServer::start().await;
                    mount_status(&rejected, REDEMPTIONS_ROUTE, reqwest::StatusCode::FORBIDDEN)
                        .await;
                    let mut auth = tracker();
                    let mut observed = Vec::new();
                    for _ in 0..3 {
                        run_cycles(&healthy, &rejected, &mut auth, 1).await;
                        observed.push(published(&auth));
                    }
                    (observed, auth.redemptions_lost && !auth.channel_lost)
                });

            assert_eq!(
                (states, tracker_state, auth_lost_endpoints(&lines)),
                (
                    vec![PollerAuth::AuthRequired; 3],
                    true,
                    vec!["redemptions".to_owned()]
                ),
                "{lines:?}"
            );
        }

        #[test]
        fn stays_required_until_every_lost_endpoint_recovers() {
            let (states, _) = crate::test_support::capture_blocking(tracing::Level::TRACE, async {
                let healthy = MockServer::start().await;
                mount_live_channel(&healthy).await;
                mount_no_redemptions(&healthy).await;
                let rejected = MockServer::start().await;
                mount_status(&rejected, CHANNELS_ROUTE, reqwest::StatusCode::UNAUTHORIZED).await;
                mount_status(
                    &rejected,
                    REDEMPTIONS_ROUTE,
                    reqwest::StatusCode::UNAUTHORIZED,
                )
                .await;
                let channel_back = MockServer::start().await;
                mount_live_channel(&channel_back).await;
                mount_status(
                    &channel_back,
                    REDEMPTIONS_ROUTE,
                    reqwest::StatusCode::UNAUTHORIZED,
                )
                .await;

                let mut auth = tracker();
                let mut observed = Vec::new();
                for server in [&rejected, &channel_back, &healthy] {
                    run_cycles(server, server, &mut auth, 1).await;
                    observed.push(published(&auth));
                }
                observed
            });

            assert_eq!(
                states,
                vec![
                    PollerAuth::AuthRequired,
                    PollerAuth::AuthRequired,
                    PollerAuth::Authorized
                ]
            );
        }

        #[test]
        fn warns_again_after_recovery() {
            let (_, lines) = crate::test_support::capture_blocking(tracing::Level::TRACE, async {
                let rejected = MockServer::start().await;
                mount_status(&rejected, CHANNELS_ROUTE, reqwest::StatusCode::UNAUTHORIZED).await;
                let healthy = MockServer::start().await;
                mount_live_channel(&healthy).await;
                let (tx, _rx) = mpsc::channel(4);
                let viewer_tx = viewer_sender();
                let mut auth = tracker();
                for server in [&rejected, &healthy, &rejected] {
                    poll_channel(
                        &channel_on(server),
                        &ok_token(),
                        &tx,
                        &viewer_tx,
                        &mut auth,
                        &mut None,
                    )
                    .await
                    .unwrap();
                }
            });

            assert_eq!(auth_lost_warnings(&lines), 2, "{lines:?}");
        }

        #[test]
        fn recovery_logs_no_warning() {
            let ((), lines) = crate::test_support::capture_blocking(tracing::Level::TRACE, async {
                let server = MockServer::start().await;
                mount_live_channel(&server).await;
                let (tx, _rx) = mpsc::channel(4);
                let mut auth = tracker_lost(&[PollEndpoint::Channel]);
                poll_channel(
                    &channel_on(&server),
                    &ok_token(),
                    &tx,
                    &viewer_sender(),
                    &mut auth,
                    &mut None,
                )
                .await
                .unwrap();
            });

            assert!(
                crate::test_support::forge_lines(&lines)
                    .iter()
                    .all(|line| line.level != tracing::Level::WARN),
                "{lines:?}"
            );
        }
    }

    mod poller_task {
        use super::*;

        fn idle_poller_parts(
            server_uri: &str,
        ) -> (Arc<KickChannel>, Arc<KickRewards>, mpsc::Sender<Event>) {
            let (event_tx, _events) = mpsc::channel(4);
            let api = crate::test_support::api_at(server_uri);
            (
                Arc::new(KickChannel::new(api.clone())),
                Arc::new(KickRewards::new(api)),
                event_tx,
            )
        }

        #[tokio::test]
        async fn stop_closes_both_outputs() {
            let (event_tx, mut event_rx) = mpsc::channel(8);
            let (source, poller) = spawn_kick_poller(
                Arc::new(KickChannel::new(crate::test_support::unreachable_api())),
                Arc::new(KickRewards::new(crate::test_support::unreachable_api())),
                err_token(),
                event_tx,
            );
            let mut reports = source.subscribe();
            assert!(
                matches!(event_rx.try_recv(), Err(mpsc::error::TryRecvError::Empty)),
                "a running poller keeps its event channel open"
            );

            poller.stop();

            let closed = tokio::time::timeout(forge_test_support::HANG_GUARD, async {
                while reports.changed().await.is_ok() {}
                event_rx.recv().await
            })
            .await;
            assert!(
                matches!(closed, Ok(None)),
                "the poller task outlived stop()"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn resumes_after_stall_without_catch_up_burst() {
            const STALL: StdDuration = StdDuration::from_secs(120);
            const WINDOW: StdDuration = StdDuration::from_secs(1);
            let started_at = tokio::time::Instant::now();
            let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
            let recorded = Arc::clone(&calls);
            let source: TokenSource = Arc::new(move || {
                let mut calls = recorded.lock().unwrap();
                let first = calls.is_empty();
                calls.push(tokio::time::Instant::now() - started_at);
                Box::pin(async move {
                    if first {
                        tokio::time::sleep(STALL).await;
                    }
                    Err::<String, _>(network_down())
                }) as BoxFuture<'static, _>
            });
            let (channel, rewards, event_tx) = idle_poller_parts("http://127.0.0.1:0");
            let (_viewers, _handle) = spawn_kick_poller(channel, rewards, source, event_tx);

            tokio::time::sleep(STALL + WINDOW).await;

            let calls = calls.lock().unwrap();
            let after_the_stall = calls.iter().filter(|at| **at >= STALL).count();
            assert_eq!(
                after_the_stall, 2,
                "one resumed poll per interval, not one per missed tick: {calls:?}"
            );
        }

        #[tokio::test]
        async fn dropping_handle_aborts_task() {
            let started = Arc::new(tokio::sync::Notify::new());
            let signal = Arc::clone(&started);
            let (guard_tx, guard_rx) = tokio::sync::oneshot::channel::<()>();
            let guard = Arc::new(std::sync::Mutex::new(Some(guard_tx)));
            let source: TokenSource = Arc::new(move || {
                let held = guard.lock().unwrap().take();
                signal.notify_one();
                Box::pin(async move {
                    let _held = held;
                    std::future::pending::<Result<String, PlatformError>>().await
                }) as BoxFuture<'static, _>
            });
            let (channel, rewards, event_tx) = idle_poller_parts("http://127.0.0.1:0");
            let (_viewers, handle) = spawn_kick_poller(channel, rewards, source, event_tx);
            started.notified().await;

            drop(handle);

            let released = tokio::time::timeout(StdDuration::from_secs(30), guard_rx).await;
            assert!(
                matches!(released, Ok(Err(_))),
                "the in-flight poll must be dropped with the task"
            );
        }
    }
}
