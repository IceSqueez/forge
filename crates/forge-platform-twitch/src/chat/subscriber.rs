use super::topic_catalog::{TOPICS, TopicSpec};
use crate::error::TwitchError;
use crate::helix::{CONFLICT, HelixMethod, HelixRequest, HelixTransport};
use crate::subscriptions::{
    SubStatus, SubscriptionFailure, SubscriptionRecord, SubscriptionTracker,
};
use crate::vocabulary::EventSubSubscriptionCreated;
use forge_events::{EventPublisher, EventSource, TypedEvent};
use forge_net::status::FORBIDDEN;
use futures_util::stream::{self, StreamExt};
use serde::Deserialize;
use std::sync::Arc;
use tracing::{debug, warn};

mod retry;

use retry::RetryingSettle;
pub(crate) use retry::{TopicRetries, TopicRetryRun};

const EVENTSUB_PATH: &str = "/helix/eventsub/subscriptions";
const SUBSCRIBE_CONCURRENCY: usize = 10;

enum TopicOutcome {
    Active,
    AlreadyExists,
    Failed,
    Retryable,
    ScopeRejected,
    Unauthorized,
}

pub(crate) struct SubscribePass {
    active: usize,
    scope_rejected: usize,
    retries: TopicRetries,
}

impl SubscribePass {
    pub(crate) fn any_live(&self) -> bool {
        self.active > 0
    }

    pub(crate) fn has_scope_gap(&self) -> bool {
        self.scope_rejected > 0
    }

    pub(crate) fn into_retries(self) -> TopicRetries {
        self.retries
    }
}

#[derive(Debug, Deserialize)]
struct SubscribeResponse {
    data: Vec<SubscriptionData>,
}

#[derive(Debug, Deserialize)]
struct SubscriptionData {
    id: String,
    #[serde(rename = "type")]
    subscription_type: String,
    condition: serde_json::Value,
}

#[derive(Clone)]
struct SubscribeCtx {
    helix: Arc<dyn HelixTransport>,
    session_id: String,
    broadcaster_id: String,
    bus: Arc<dyn EventPublisher>,
}

impl SubscribeCtx {
    fn on_session(&self, session_id: String) -> Self {
        Self {
            session_id,
            ..self.clone()
        }
    }

    fn condition(&self, topic: &TopicSpec) -> serde_json::Value {
        (topic.condition_fn)(&self.broadcaster_id, &self.broadcaster_id)
    }

    async fn create(&self, topic: &TopicSpec) -> Result<serde_json::Value, TwitchError> {
        let body = serde_json::json!({
            "type": topic.kind,
            "version": topic.version,
            "condition": self.condition(topic),
            "transport": {
                "method": "websocket",
                "session_id": self.session_id,
            }
        });
        let request = HelixRequest::new(HelixMethod::Post, EVENTSUB_PATH)
            .body(body)
            .expect_status(CONFLICT);
        self.helix.execute(request).await
    }
}

pub(crate) async fn subscribe_all(
    helix: &Arc<dyn HelixTransport>,
    session_id: &str,
    broadcaster_id: &str,
    bus: &Arc<dyn EventPublisher>,
    tracker: &SubscriptionTracker,
) -> Result<SubscribePass, TwitchError> {
    tracker.reset(
        TOPICS
            .iter()
            .map(|topic| SubscriptionRecord {
                kind: topic.kind.to_owned(),
                direction: topic.direction(),
                version: topic.version.to_owned(),
                status: SubStatus::Pending,
                subscription_id: None,
            })
            .collect(),
    );

    let ctx = SubscribeCtx {
        helix: Arc::clone(helix),
        session_id: session_id.to_owned(),
        broadcaster_id: broadcaster_id.to_owned(),
        bus: Arc::clone(bus),
    };

    let settle = RetryingSettle::new(tracker.clone());
    let pending: Vec<_> = TOPICS
        .iter()
        .enumerate()
        .map(|(index, topic)| {
            let ctx = ctx.clone();
            let tracker = tracker.clone();
            let settle = &settle;
            async move { subscribe_one(ctx, tracker, settle, index, topic).await }
        })
        .collect();

    debug!(
        topics = TOPICS.len(),
        concurrency = SUBSCRIBE_CONCURRENCY,
        "requesting eventsub subscriptions"
    );

    let mut outcomes = stream::iter(pending).buffer_unordered(SUBSCRIBE_CONCURRENCY);

    let mut active = 0usize;
    let mut already_exists = 0usize;
    let mut failed = 0usize;
    let mut scope_rejected = 0usize;
    let mut unauthorized = 0usize;
    let mut retryable = 0usize;
    while let Some(outcome) = outcomes.next().await {
        match outcome {
            TopicOutcome::Active => active += 1,
            TopicOutcome::AlreadyExists => already_exists += 1,
            TopicOutcome::Failed => failed += 1,
            TopicOutcome::Retryable => retryable += 1,
            TopicOutcome::ScopeRejected => scope_rejected += 1,
            TopicOutcome::Unauthorized => unauthorized += 1,
        }
    }

    debug!(
        topics = TOPICS.len(),
        active,
        already_exists,
        failed,
        retryable,
        scope_rejected,
        unauthorized,
        "eventsub subscription pass complete"
    );

    drop(outcomes);
    let retries = TopicRetries::new(ctx, settle);

    if unauthorized > 0 {
        return Err(TwitchError::TokenRejected);
    }
    if scope_rejected > 0 && active == 0 {
        return Err(TwitchError::ScopeMissing);
    }

    Ok(SubscribePass {
        active,
        scope_rejected,
        retries,
    })
}

async fn subscribe_one(
    ctx: SubscribeCtx,
    tracker: SubscriptionTracker,
    settle: &RetryingSettle,
    index: usize,
    topic: &TopicSpec,
) -> TopicOutcome {
    let outcome = match ctx.create(topic).await {
        Ok(response) => record_created(&ctx, &tracker, index, topic, response),
        Err(error) => {
            let (reason, outcome) = classify_failure(&error);
            let status = match outcome {
                TopicOutcome::Retryable => {
                    debug!(kind = topic.kind, error = %error, "eventsub subscription failed; will retry");
                    SubStatus::Retrying(reason)
                }
                TopicOutcome::Failed | TopicOutcome::AlreadyExists => {
                    warn!(kind = topic.kind, error = %error, "eventsub subscription failed; continuing");
                    SubStatus::Failed(reason)
                }
                TopicOutcome::Active | TopicOutcome::ScopeRejected | TopicOutcome::Unauthorized => {
                    SubStatus::Failed(reason)
                }
            };
            tracker.set_status(index, status);
            outcome
        }
    };
    if matches!(outcome, TopicOutcome::Retryable) {
        settle.register(index);
    }
    outcome
}

fn classify_failure(error: &TwitchError) -> (SubscriptionFailure, TopicOutcome) {
    match error {
        TwitchError::ReauthRequired => (
            SubscriptionFailure::Unauthorized,
            TopicOutcome::Unauthorized,
        ),
        TwitchError::Http { status, .. } if *status == FORBIDDEN => (
            SubscriptionFailure::MissingScope,
            TopicOutcome::ScopeRejected,
        ),
        already if already.is_already_exists() => (
            SubscriptionFailure::AlreadyExists,
            TopicOutcome::AlreadyExists,
        ),
        TwitchError::Http { status, .. } if error.is_server_error() => (
            SubscriptionFailure::Refused(*status),
            TopicOutcome::Retryable,
        ),
        TwitchError::Http { status, .. } => {
            (SubscriptionFailure::Refused(*status), TopicOutcome::Failed)
        }
        TwitchError::UndecodableResponse(_) => (
            SubscriptionFailure::UnreadableResponse,
            TopicOutcome::Retryable,
        ),
        TwitchError::RateLimited => (SubscriptionFailure::RateLimited, TopicOutcome::Retryable),
        TwitchError::Transport(_) => (SubscriptionFailure::Transport, TopicOutcome::Retryable),
        TwitchError::Credentials(_) => (SubscriptionFailure::Credentials, TopicOutcome::Failed),
        _ => (SubscriptionFailure::Transport, TopicOutcome::Failed),
    }
}

fn record_created(
    ctx: &SubscribeCtx,
    tracker: &SubscriptionTracker,
    index: usize,
    topic: &TopicSpec,
    response: serde_json::Value,
) -> TopicOutcome {
    let created = serde_json::from_value::<SubscribeResponse>(response)
        .ok()
        .and_then(|parsed| parsed.data.into_iter().next());
    let Some(sub) = created else {
        debug!(
            kind = topic.kind,
            "eventsub subscription response unreadable; will retry"
        );
        tracker.set_status(
            index,
            SubStatus::Retrying(SubscriptionFailure::UnreadableResponse),
        );
        return TopicOutcome::Retryable;
    };
    mark_active(
        ctx,
        tracker,
        index,
        &sub.subscription_type,
        Some(sub.id),
        sub.condition,
    )
}

fn mark_active(
    ctx: &SubscribeCtx,
    tracker: &SubscriptionTracker,
    index: usize,
    subscription_type: &str,
    subscription_id: Option<String>,
    condition: serde_json::Value,
) -> TopicOutcome {
    EventSubSubscriptionCreated {
        subscription_type: subscription_type.to_owned(),
        subscription_id: subscription_id.clone(),
        condition,
    }
    .publish(ctx.bus.as_ref(), EventSource::Twitch, None);
    tracker.mark_active(index, subscription_id);
    TopicOutcome::Active
}

#[cfg(test)]
mod tests {
    use super::TOPICS;
    use super::{
        EVENTSUB_PATH, SubStatus, SubscribePass, SubscriptionFailure, SubscriptionTracker,
        TwitchError, subscribe_all,
    };
    use crate::helix::{FixedTokenSource, HelixHttpTransport, HelixTransport};
    use crate::test_support::bot_account::RecordingBus;
    use crate::vocabulary::RaidDirection;
    use forge_events::EventPublisher;
    use forge_net::RateLimiter;
    use forge_net::test_support::RecordingRateLimiter;
    use forge_types::OAuthToken;
    use reqwest::StatusCode;
    use std::sync::Arc;
    use std::time::Duration;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TOKEN_SENTINEL: &str = "FAKE_EVENTSUB_TOKEN_SENTINEL_k41";
    const PROBED_TOPIC: &str = "stream.online";

    struct PassRun {
        result: Result<SubscribePass, TwitchError>,
        tracker: SubscriptionTracker,
        bus: Arc<RecordingBus>,
        limiter: Arc<RecordingRateLimiter>,
    }

    impl PassRun {
        fn status_of(&self, kind: &str) -> SubStatus {
            record_status(&self.tracker, kind).0
        }

        fn request_fails(&self) -> Vec<forge_events::Event> {
            self.bus.of_kind("request.fail")
        }
    }

    async fn pass_against(api_url: &str, limiter: RecordingRateLimiter) -> PassRun {
        let bus = Arc::new(RecordingBus::default());
        let limiter = Arc::new(limiter);
        let publisher: Arc<dyn EventPublisher> = bus.clone();
        let endpoints =
            crate::test_support::endpoints_with(&[(crate::endpoint_surfaces::TWITCH_API, api_url)]);
        let gateway = crate::helix_gateway::helix_gateway(
            &endpoints,
            Arc::clone(&limiter) as Arc<dyn RateLimiter>,
            Arc::clone(&publisher),
        )
        .unwrap();
        let helix: Arc<dyn HelixTransport> = Arc::new(HelixHttpTransport::new(
            gateway,
            "client_id".to_owned(),
            Arc::new(FixedTokenSource::new(OAuthToken::new(TOKEN_SENTINEL))),
        ));
        let tracker = SubscriptionTracker::default();
        let result =
            subscribe_all(&helix, "session_id", "broadcaster_id", &publisher, &tracker).await;
        PassRun {
            result,
            tracker,
            bus,
            limiter,
        }
    }

    async fn run_subscribe(server: &MockServer) -> PassRun {
        pass_against(&server.uri(), RecordingRateLimiter::granting()).await
    }

    async fn mount_success(server: &MockServer, kind: &str, id: &str) {
        Mock::given(method("POST"))
            .and(path(EVENTSUB_PATH))
            .and(body_string_contains(format!(r#""type":"{kind}""#)))
            .respond_with(
                ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(serde_json::json!({
                    "data": [{ "id": id, "type": kind, "condition": {} }]
                })),
            )
            .with_priority(1)
            .mount(server)
            .await;
    }

    async fn mount_reply(server: &MockServer, kind: &str, reply: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path(EVENTSUB_PATH))
            .and(body_string_contains(format!(r#""type":"{kind}""#)))
            .respond_with(reply)
            .with_priority(1)
            .mount(server)
            .await;
    }

    async fn mount_status(server: &MockServer, kind: &str, status: StatusCode) {
        mount_reply(
            server,
            kind,
            ResponseTemplate::new(status.as_u16()).set_body_string("rejected"),
        )
        .await;
    }

    async fn mount_catch_all_success(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path(EVENTSUB_PATH))
            .respond_with(
                ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(serde_json::json!({
                    "data": [{ "id": "sub-generic", "type": "generic", "condition": {} }]
                })),
            )
            .mount(server)
            .await;
    }

    async fn mount_catch_all_status(server: &MockServer, status: StatusCode) {
        Mock::given(method("POST"))
            .and(path(EVENTSUB_PATH))
            .respond_with(ResponseTemplate::new(status.as_u16()).set_body_string("rejected"))
            .mount(server)
            .await;
    }

    async fn mount_catch_all_conflict(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path(EVENTSUB_PATH))
            .respond_with(
                ResponseTemplate::new(StatusCode::CONFLICT.as_u16()).set_body_json(
                    serde_json::json!({
                        "error": "Conflict",
                        "message": "subscription already exists",
                        "status": StatusCode::CONFLICT.as_u16(),
                    }),
                ),
            )
            .mount(server)
            .await;
    }

    async fn pass_with_probed_topic_replying(reply: ResponseTemplate) -> PassRun {
        let server = MockServer::start().await;
        mount_reply(&server, PROBED_TOPIC, reply).await;
        mount_catch_all_success(&server).await;
        run_subscribe(&server).await
    }

    fn record_status(tracker: &SubscriptionTracker, kind: &str) -> (SubStatus, Option<String>) {
        let records = tracker.snapshot();
        let rec = records.iter().find(|r| r.kind == kind).unwrap();
        (rec.status.clone(), rec.subscription_id.clone())
    }

    fn failed(reason: SubscriptionFailure) -> SubStatus {
        SubStatus::Failed(reason)
    }

    fn retrying(reason: SubscriptionFailure) -> SubStatus {
        SubStatus::Retrying(reason)
    }

    async fn mixed_outcome_pass() -> PassRun {
        let server = MockServer::start().await;
        mount_success(&server, "channel.chat.message", "sub-chat").await;
        mount_success(&server, "channel.follow", "sub-follow").await;
        mount_success(&server, "channel.cheer", "sub-cheer").await;
        mount_status(&server, "channel.ban", StatusCode::UNAUTHORIZED).await;
        mount_status(&server, "channel.subscribe", StatusCode::FORBIDDEN).await;
        mount_status(&server, "stream.online", StatusCode::INTERNAL_SERVER_ERROR).await;
        mount_catch_all_success(&server).await;
        run_subscribe(&server).await
    }

    fn auth_rejection(status: StatusCode) -> ResponseTemplate {
        ResponseTemplate::new(status.as_u16()).set_body_string(format!(
            r#"{{"message":"Missing scope for {TOKEN_SENTINEL}"}}"#
        ))
    }

    mod subscribe_all {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn debits_shared_limiter_once_per_topic() {
            let server = MockServer::start().await;
            mount_catch_all_success(&server).await;

            let run = run_subscribe(&server).await;

            assert_eq!(run.limiter.acquire_count(), TOPICS.len());
        }

        #[tokio::test]
        async fn token_rejection_outranks_scope_gap() {
            let run = mixed_outcome_pass().await;

            assert!(matches!(run.result, Err(TwitchError::TokenRejected)));
        }

        #[rstest]
        #[case::chat_message("channel.chat.message", "sub-chat")]
        #[case::follow("channel.follow", "sub-follow")]
        #[case::cheer("channel.cheer", "sub-cheer")]
        #[tokio::test]
        async fn records_each_success_with_its_own_subscription_id(
            #[case] kind: &str,
            #[case] expected_id: &str,
        ) {
            let run = mixed_outcome_pass().await;

            assert_eq!(
                record_status(&run.tracker, kind),
                (SubStatus::Active, Some(expected_id.to_owned()))
            );
        }

        #[rstest]
        #[case::unauthorized("channel.ban", failed(SubscriptionFailure::Unauthorized))]
        #[case::forbidden("channel.subscribe", failed(SubscriptionFailure::MissingScope))]
        #[case::server_error("stream.online", failed(SubscriptionFailure::Refused(500)))]
        #[tokio::test]
        async fn records_each_failure_on_its_own_topic_after_token_rejection(
            #[case] kind: &str,
            #[case] expected: SubStatus,
        ) {
            let run = mixed_outcome_pass().await;

            assert_eq!(run.status_of(kind), expected);
        }

        #[rstest]
        #[case::server_error(
            ResponseTemplate::new(StatusCode::INTERNAL_SERVER_ERROR.as_u16()),
            retrying(SubscriptionFailure::Refused(500))
        )]
        #[case::rate_limited(
            ResponseTemplate::new(StatusCode::TOO_MANY_REQUESTS.as_u16()).insert_header("Retry-After", "7"),
            retrying(SubscriptionFailure::RateLimited)
        )]
        #[case::unavailable_with_hint(
            ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()).insert_header("Retry-After", "4"),
            retrying(SubscriptionFailure::Refused(503))
        )]
        #[case::unavailable(
            ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()),
            retrying(SubscriptionFailure::Refused(503))
        )]
        #[case::conflict(
            ResponseTemplate::new(StatusCode::CONFLICT.as_u16()),
            failed(SubscriptionFailure::AlreadyExists)
        )]
        #[case::accepted_empty_body(
            ResponseTemplate::new(StatusCode::ACCEPTED.as_u16()),
            retrying(SubscriptionFailure::UnreadableResponse)
        )]
        #[case::accepted_without_data(
            ResponseTemplate::new(StatusCode::ACCEPTED.as_u16()).set_body_json(serde_json::json!({ "data": [] })),
            retrying(SubscriptionFailure::UnreadableResponse)
        )]
        #[case::accepted_not_json(
            ResponseTemplate::new(StatusCode::ACCEPTED.as_u16()).set_body_string("not-json"),
            retrying(SubscriptionFailure::UnreadableResponse)
        )]
        #[tokio::test]
        async fn records_failure_class_of_non_auth_failure(
            #[case] reply: ResponseTemplate,
            #[case] expected: SubStatus,
        ) {
            let run = pass_with_probed_topic_replying(reply).await;

            assert_eq!(run.status_of(PROBED_TOPIC), expected);
        }

        #[rstest]
        #[case::server_error(ResponseTemplate::new(StatusCode::INTERNAL_SERVER_ERROR.as_u16()))]
        #[case::rate_limited(ResponseTemplate::new(StatusCode::TOO_MANY_REQUESTS.as_u16()))]
        #[case::unavailable(ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()))]
        #[case::conflict(ResponseTemplate::new(StatusCode::CONFLICT.as_u16()))]
        #[case::accepted_empty_body(ResponseTemplate::new(StatusCode::ACCEPTED.as_u16()))]
        #[case::accepted_without_data(
            ResponseTemplate::new(StatusCode::ACCEPTED.as_u16()).set_body_json(serde_json::json!({ "data": [] }))
        )]
        #[case::accepted_not_json(
            ResponseTemplate::new(StatusCode::ACCEPTED.as_u16()).set_body_string("not-json")
        )]
        #[tokio::test]
        async fn non_auth_failure_keeps_pass_live_without_scope_gap(
            #[case] reply: ResponseTemplate,
        ) {
            let run = pass_with_probed_topic_replying(reply).await;

            assert_eq!(
                (
                    matches!(&run.result, Ok(pass) if pass.any_live() && !pass.has_scope_gap()),
                    run.status_of("channel.chat.message")
                ),
                (true, SubStatus::Active)
            );
        }

        #[rstest]
        #[case::too_many_requests_with_hint(
            ResponseTemplate::new(StatusCode::TOO_MANY_REQUESTS.as_u16()).insert_header("Retry-After", "7"),
            vec![Duration::from_secs(7)]
        )]
        #[case::too_many_requests_without_hint(
            ResponseTemplate::new(StatusCode::TOO_MANY_REQUESTS.as_u16()),
            vec![Duration::from_secs(5)]
        )]
        #[case::unavailable_with_hint(
            ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()).insert_header("Retry-After", "4"),
            vec![Duration::from_secs(4)]
        )]
        #[case::unavailable_without_hint(
            ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()),
            Vec::new()
        )]
        #[tokio::test]
        async fn remote_throttling_pauses_shared_limiter(
            #[case] reply: ResponseTemplate,
            #[case] expected_pauses: Vec<Duration>,
        ) {
            let run = pass_with_probed_topic_replying(reply).await;

            assert_eq!(run.limiter.observed_throttles(), expected_pauses);
        }

        #[rstest]
        #[case::too_many_requests_with_hint(
            ResponseTemplate::new(StatusCode::TOO_MANY_REQUESTS.as_u16()).insert_header("Retry-After", "7"),
            serde_json::json!(7)
        )]
        #[case::too_many_requests_without_hint(
            ResponseTemplate::new(StatusCode::TOO_MANY_REQUESTS.as_u16()),
            serde_json::json!(5)
        )]
        #[case::unavailable_with_hint(
            ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()).insert_header("Retry-After", "4"),
            serde_json::json!(4)
        )]
        #[case::unavailable_without_hint(
            ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()),
            serde_json::Value::Null
        )]
        #[tokio::test]
        async fn remote_throttling_publishes_one_request_fail_for_eventsub(
            #[case] reply: ResponseTemplate,
            #[case] expected_retry_after: serde_json::Value,
        ) {
            let run = pass_with_probed_topic_replying(reply).await;

            let fails = run.request_fails();
            let published: Vec<_> = fails
                .iter()
                .map(|fail| {
                    (
                        fail.payload["endpoint"].clone(),
                        fail.payload["retry_after_secs"].clone(),
                    )
                })
                .collect();
            assert_eq!(
                published,
                vec![(serde_json::json!(EVENTSUB_PATH), expected_retry_after)]
            );
        }

        #[rstest]
        #[case::conflict(
            ResponseTemplate::new(StatusCode::CONFLICT.as_u16()).set_body_json(serde_json::json!({
                "error": "Conflict",
                "status": StatusCode::CONFLICT.as_u16(),
                "message": "subscription already exists",
            })),
            failed(SubscriptionFailure::AlreadyExists),
            0
        )]
        #[case::bad_request_lookalike(
            ResponseTemplate::new(StatusCode::BAD_REQUEST.as_u16()).set_body_string("subscription already exists"),
            failed(SubscriptionFailure::Refused(400)),
            1
        )]
        #[tokio::test]
        async fn only_conflict_is_kept_out_of_request_fail(
            #[case] reply: ResponseTemplate,
            #[case] expected: SubStatus,
            #[case] request_fails: usize,
        ) {
            let run = pass_with_probed_topic_replying(reply).await;

            assert_eq!(
                (run.status_of(PROBED_TOPIC), run.request_fails().len()),
                (expected, request_fails)
            );
        }

        async fn exhausted_budget_pass() -> PassRun {
            let server = MockServer::start().await;
            mount_catch_all_success(&server).await;
            pass_against(&server.uri(), RecordingRateLimiter::exhausted()).await
        }

        #[tokio::test]
        async fn exhausted_budget_marks_every_topic_retrying_rate_limited() {
            let run = exhausted_budget_pass().await;

            let records = run.tracker.snapshot();
            assert!(
                records
                    .iter()
                    .all(|record| record.status == retrying(SubscriptionFailure::RateLimited)),
                "got {records:?}"
            );
        }

        #[tokio::test]
        async fn exhausted_budget_publishes_no_request_fail() {
            let run = exhausted_budget_pass().await;

            assert!(run.request_fails().is_empty());
        }

        #[rstest]
        #[case::unauthorized(StatusCode::UNAUTHORIZED, SubscriptionFailure::Unauthorized)]
        #[case::forbidden(StatusCode::FORBIDDEN, SubscriptionFailure::MissingScope)]
        #[tokio::test]
        async fn records_auth_rejection_verdict(
            #[case] status: StatusCode,
            #[case] verdict: SubscriptionFailure,
        ) {
            let run = pass_with_probed_topic_replying(auth_rejection(status)).await;

            assert_eq!(run.status_of(PROBED_TOPIC), failed(verdict));
        }

        #[rstest]
        #[case::unauthorized(StatusCode::UNAUTHORIZED)]
        #[case::forbidden(StatusCode::FORBIDDEN)]
        #[tokio::test]
        async fn auth_rejection_publishes_one_request_fail_with_status(#[case] status: StatusCode) {
            let run = pass_with_probed_topic_replying(auth_rejection(status)).await;

            let codes: Vec<_> = run
                .request_fails()
                .iter()
                .map(|fail| fail.payload["status_code"].clone())
                .collect();
            assert_eq!(codes, vec![serde_json::json!(status.as_u16())]);
        }

        #[rstest]
        #[case::unauthorized(StatusCode::UNAUTHORIZED)]
        #[case::forbidden(StatusCode::FORBIDDEN)]
        #[tokio::test]
        async fn auth_rejection_request_fail_never_carries_token(#[case] status: StatusCode) {
            let run = pass_with_probed_topic_replying(auth_rejection(status)).await;

            let fails = run.request_fails();
            assert!(
                fails
                    .iter()
                    .all(|fail| !fail.payload.to_string().contains(TOKEN_SENTINEL)),
                "{fails:?}"
            );
        }

        #[tokio::test]
        async fn one_forbidden_topic_keeps_pass_live_with_scope_gap() {
            let run = pass_with_probed_topic_replying(ResponseTemplate::new(
                StatusCode::FORBIDDEN.as_u16(),
            ))
            .await;

            assert!(matches!(&run.result, Ok(pass) if pass.any_live() && pass.has_scope_gap()));
        }

        #[tokio::test]
        async fn one_live_topic_among_forbidden_keeps_pass_live_with_scope_gap() {
            let server = MockServer::start().await;
            mount_success(&server, "channel.chat.message", "sub-chat").await;
            mount_catch_all_status(&server, StatusCode::FORBIDDEN).await;

            let run = run_subscribe(&server).await;

            assert!(matches!(&run.result, Ok(pass) if pass.any_live() && pass.has_scope_gap()));
        }

        #[rstest]
        #[case::rest_forbidden(StatusCode::FORBIDDEN)]
        #[case::rest_conflict(StatusCode::CONFLICT)]
        #[tokio::test]
        async fn forbidden_without_live_topic_fails_as_scope_missing(
            #[case] rest_of_topics: StatusCode,
        ) {
            let server = MockServer::start().await;
            mount_status(&server, PROBED_TOPIC, StatusCode::FORBIDDEN).await;
            mount_catch_all_status(&server, rest_of_topics).await;

            let run = run_subscribe(&server).await;

            assert!(matches!(run.result, Err(TwitchError::ScopeMissing)));
        }

        #[tokio::test]
        async fn tracks_raid_directions_under_bare_wire_type() {
            let server = MockServer::start().await;
            mount_catch_all_success(&server).await;

            let run = run_subscribe(&server).await;

            let directed: Vec<_> = run
                .tracker
                .snapshot()
                .into_iter()
                .filter_map(|record| record.direction.map(|direction| (record.kind, direction)))
                .collect();
            assert_eq!(
                directed,
                vec![
                    ("channel.raid".to_owned(), RaidDirection::Received),
                    ("channel.raid".to_owned(), RaidDirection::Sent),
                ]
            );
        }

        #[tokio::test]
        async fn transport_failure_marks_every_topic_retrying_as_transport() {
            let run = pass_against("http://127.0.0.1:1", RecordingRateLimiter::granting()).await;

            let records = run.tracker.snapshot();
            assert!(
                records
                    .iter()
                    .all(|record| record.status == retrying(SubscriptionFailure::Transport)),
                "got {records:?}"
            );
        }

        #[tokio::test]
        async fn all_conflicts_leave_pass_standing_but_not_live() {
            let server = MockServer::start().await;
            mount_catch_all_conflict(&server).await;

            let run = run_subscribe(&server).await;

            assert!(matches!(&run.result, Ok(pass) if !pass.any_live()));
        }

        #[test]
        fn summary_counts_each_outcome_class_apart() {
            let (result, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::DEBUG, async {
                    let server = MockServer::start().await;
                    mount_success(&server, "channel.chat.message", "sub-chat").await;
                    mount_status(&server, "stream.online", StatusCode::INTERNAL_SERVER_ERROR).await;
                    mount_status(&server, "stream.offline", StatusCode::BAD_REQUEST).await;
                    mount_catch_all_conflict(&server).await;

                    run_subscribe(&server).await.result
                });

            assert!(matches!(&result, Ok(pass) if pass.any_live()));
            let summary = forge_test_support::log_capture::forge_lines(&lines)
                .into_iter()
                .find(|line| line.message() == "eventsub subscription pass complete")
                .expect("the pass must log its summary");
            let counted = |name: &str| summary.field(name).unwrap_or_default().to_owned();
            assert_eq!(
                (
                    counted("active"),
                    counted("failed"),
                    counted("retryable"),
                    counted("scope_rejected"),
                    counted("already_exists"),
                ),
                (
                    "1".to_owned(),
                    "1".to_owned(),
                    "1".to_owned(),
                    "0".to_owned(),
                    (TOPICS.len() - 3).to_string(),
                ),
                "got {:?}",
                summary.fields
            );
        }
    }
}
