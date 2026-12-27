use crate::endpoint_surfaces::{KICK_CHANNEL_API, KICK_PUBLIC_API, KICK_REALTIME_API};
use std::sync::Arc;
use std::time::Duration;

use forge_events::{EventPublisher, EventSource, RequestFailed, TypedEvent};
use forge_net::{
    CallClass, DEFAULT_RETRY_AFTER, FailureContext, FailureObserver, Gateway, GatewayBuildError,
    GatewayFailure, GatewayProfile, GatewayRequest, RateLimiter, RequestBody, ThrottleHintFamily,
};
use forge_platform_core::{EndpointSurface, PlatformEndpoints, PlatformError};
use forge_types::Secret;
use serde::Serialize;

pub const KICK_API_BUDGET_CAPACITY: u32 = 60;
pub const KICK_API_BUDGET_WINDOW: Duration = Duration::from_secs(60);

pub const KICK_CHANNEL_INFO_BUDGET_CAPACITY: u32 = 1;
pub const KICK_CHANNEL_INFO_BUDGET_WINDOW: Duration = CHANNEL_INFO_REFRESH_INTERVAL;

pub(crate) const CHANNEL_INFO_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

pub const KICK_REALTIME_BUDGET_CAPACITY: u32 = 1;
pub const KICK_REALTIME_BUDGET_WINDOW: Duration = Duration::from_secs(5);

const NO_RETRY_AFTER_WAIT: Duration = DEFAULT_RETRY_AFTER;
const BODY_SNIPPET_MAX_CHARS: usize = 200;

pub(crate) const KICK_GATEWAY_PROFILE: GatewayProfile = GatewayProfile::platform_api(
    CallClass::Interactive,
    ThrottleHintFamily::RetryAfter,
    NO_RETRY_AFTER_WAIT,
);

pub fn kick_api_gateway(
    endpoints: &PlatformEndpoints,
    limiter: Arc<dyn RateLimiter>,
    bus: Arc<dyn EventPublisher>,
) -> Result<Gateway, GatewayBuildError> {
    kick_gateway(endpoints, KICK_PUBLIC_API, limiter, bus)
}

pub fn kick_channel_info_gateway(
    endpoints: &PlatformEndpoints,
    limiter: Arc<dyn RateLimiter>,
    bus: Arc<dyn EventPublisher>,
) -> Result<Gateway, GatewayBuildError> {
    kick_gateway(endpoints, KICK_CHANNEL_API, limiter, bus)
}

pub fn kick_realtime_gateway(
    endpoints: &PlatformEndpoints,
    limiter: Arc<dyn RateLimiter>,
    bus: Arc<dyn EventPublisher>,
) -> Result<Gateway, GatewayBuildError> {
    kick_gateway(endpoints, KICK_REALTIME_API, limiter, bus)
}

fn kick_gateway(
    endpoints: &PlatformEndpoints,
    surface: EndpointSurface,
    limiter: Arc<dyn RateLimiter>,
    bus: Arc<dyn EventPublisher>,
) -> Result<Gateway, GatewayBuildError> {
    Gateway::new(
        endpoints.base_url(surface),
        limiter,
        KICK_GATEWAY_PROFILE,
        Some(Arc::new(RequestFailPublisher { bus })),
    )
}

struct RequestFailPublisher {
    bus: Arc<dyn EventPublisher>,
}

impl FailureObserver for RequestFailPublisher {
    fn on_failure(&self, failure: &GatewayFailure, context: FailureContext) {
        let Some(status) = failure.status() else {
            return;
        };
        let retry_after_secs = match failure {
            GatewayFailure::RateLimited { retry_after, .. } => Some(retry_after.as_secs()),
            _ => None,
        };
        let body_snippet: String = failure
            .excerpt()
            .map(|excerpt| {
                excerpt
                    .as_str()
                    .chars()
                    .take(BODY_SNIPPET_MAX_CHARS)
                    .collect()
            })
            .unwrap_or_default();
        self.bus.publish(
            RequestFailed {
                endpoint: context.label.unwrap_or_default().to_owned(),
                status_code: status,
                body_snippet,
                retry_after_secs,
            }
            .into_event(EventSource::Kick, None),
        );
    }
}

pub(crate) fn authorized(
    request: GatewayRequest,
    token: &str,
    label: &'static str,
) -> GatewayRequest {
    request.bearer(Secret::new(token)).label(label)
}

pub(crate) fn json_body<T: Serialize + ?Sized>(value: &T) -> Result<RequestBody, PlatformError> {
    RequestBody::json(value).map_err(|error| PlatformError::Network {
        reason: error.to_string(),
    })
}

pub(crate) fn malformed(error: impl std::fmt::Display) -> PlatformError {
    PlatformError::MalformedResponse {
        reason: error.to_string(),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RefusalReasons {
    pub(crate) unauthorized: &'static str,
    pub(crate) forbidden: Option<&'static str>,
}

pub(crate) fn platform_error(failure: GatewayFailure, reasons: RefusalReasons) -> PlatformError {
    match (failure, reasons.forbidden) {
        (GatewayFailure::Unauthorized { .. }, _) => PlatformError::Auth {
            reason: reasons.unauthorized.to_owned(),
        },
        (GatewayFailure::Forbidden { .. }, Some(forbidden)) => PlatformError::Auth {
            reason: forbidden.to_owned(),
        },
        (other, _) => gateway_error(other),
    }
}

pub(crate) fn gateway_error(failure: GatewayFailure) -> PlatformError {
    match failure {
        GatewayFailure::RateLimited { retry_after, .. } => {
            PlatformError::RateLimited { retry_after }
        }
        GatewayFailure::BudgetExhausted { .. } => PlatformError::RateLimitExhausted,
        other => match (other.status(), other.excerpt()) {
            (Some(status), Some(excerpt)) => PlatformError::Http {
                status,
                body: excerpt.as_str().to_owned(),
            },
            _ => PlatformError::Network {
                reason: other.to_string(),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use forge_net::{RateLimitError, RateLimitOutcome, TokenBucketRateLimiter};
    use wiremock::matchers::{any, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::api::categories::KickCategories;
    use crate::api::channel::KickChannel;
    use crate::api::chat_messages::{ChatAuthor, KickSendChat};
    use crate::api::moderation::{BanNote, BanSubject, KickModeration};
    use crate::api::rewards::{CreateRewardParams, KickRewards};
    use crate::pusher::error::KickError;
    use crate::test_support::{
        CapturingPublisher, api_at, api_limited_by, api_with, channel_info_with, exhausted_limiter,
        gateway_waiting_at_most,
    };
    use forge_platform_core::ChatSendFailure;

    const TOKEN: &str = "kick-secret-token-9f3a";
    const BROADCASTER_AUTHOR: ChatAuthor = ChatAuthor::Broadcaster { user_id: 42 };

    #[derive(Debug)]
    enum CallFailure {
        Call(PlatformError),
        Send(ChatSendFailure),
    }

    impl CallFailure {
        fn cause(&self) -> &PlatformError {
            match self {
                Self::Call(cause) => cause,
                Self::Send(failure) => failure.cause(),
            }
        }
    }

    type Outcome = Result<(), CallFailure>;

    fn call(result: Result<(), PlatformError>) -> Outcome {
        result.map_err(CallFailure::Call)
    }

    const BAN_SUBJECT: BanSubject = BanSubject {
        target_user_id: 99,
        broadcaster_user_id: 42,
    };

    struct Clients {
        send: KickSendChat,
        categories: KickCategories,
        channel: KickChannel,
        moderation: KickModeration,
        rewards: KickRewards,
    }

    impl Clients {
        fn over(api: &Gateway) -> Self {
            Self {
                send: KickSendChat::new(api.clone()),
                categories: KickCategories::new(api.clone()),
                channel: KickChannel::new(api.clone()),
                moderation: KickModeration::new(
                    api.clone(),
                    crate::test_support::MemoryBanLedger::shared(),
                ),
                rewards: KickRewards::new(api.clone()),
            }
        }

        async fn every_call(&self) -> Vec<(&'static str, Outcome)> {
            let (send, delete, categories, update, get, ban, unban, reward, pending) = tokio::join!(
                async {
                    self.send
                        .send("hi", TOKEN, BROADCASTER_AUTHOR, None)
                        .await
                        .map(drop)
                        .map_err(CallFailure::Send)
                },
                self.send.delete("msg-1", TOKEN),
                self.categories.search(TOKEN, "q"),
                self.channel
                    .update_info(TOKEN, Some("t".to_owned()), None, None),
                self.channel.get_channel(TOKEN),
                self.moderation.ban(BAN_SUBJECT, BanNote::default(), TOKEN),
                self.moderation.unban(BAN_SUBJECT, TOKEN),
                self.rewards.create(reward(), TOKEN),
                self.rewards.list_pending_redemptions(TOKEN),
            );
            vec![
                ("send", send),
                ("delete chat", call(delete)),
                ("categories", call(categories.map(drop))),
                ("channel update", call(update)),
                ("channel get", call(get.map(drop))),
                ("ban", call(ban)),
                ("unban", call(unban)),
                ("reward create", call(reward.map(drop))),
                ("pending redemptions", call(pending.map(drop))),
            ]
        }
    }

    fn reward() -> CreateRewardParams {
        CreateRewardParams {
            title: "Hydrate".to_owned(),
            cost: 500,
            description: None,
        }
    }

    async fn answering(template: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(template)
            .mount(&server)
            .await;
        server
    }

    fn sent_chat_answer(status: u16) -> ResponseTemplate {
        ResponseTemplate::new(status)
            .set_body_json(serde_json::json!({ "data": { "is_sent": true } }))
    }

    async fn mount_sent_chat(server: &MockServer, status: u16) {
        Mock::given(method("POST"))
            .and(path("/chat"))
            .respond_with(sent_chat_answer(status))
            .with_priority(1)
            .mount(server)
            .await;
    }

    async fn request_count(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    struct GrantsThenExhausts {
        remaining: Mutex<usize>,
    }

    impl GrantsThenExhausts {
        fn granting(grants: usize) -> Self {
            Self {
                remaining: Mutex::new(grants),
            }
        }
    }

    #[async_trait]
    impl RateLimiter for GrantsThenExhausts {
        async fn acquire(&self, _weight: u32) -> Result<RateLimitOutcome, RateLimitError> {
            let mut remaining = self.remaining.lock().unwrap();
            if *remaining == 0 {
                return Ok(RateLimitOutcome::Exhausted);
            }
            *remaining -= 1;
            Ok(RateLimitOutcome::Granted)
        }

        async fn observe_remote_throttle(&self, _retry_after: Duration) {}
    }

    fn official_bucket() -> Arc<dyn RateLimiter> {
        Arc::new(TokenBucketRateLimiter::new(
            KICK_API_BUDGET_CAPACITY,
            KICK_API_BUDGET_WINDOW,
        ))
    }

    fn channel_info_bucket() -> Arc<dyn RateLimiter> {
        Arc::new(TokenBucketRateLimiter::new(
            KICK_CHANNEL_INFO_BUDGET_CAPACITY,
            KICK_CHANNEL_INFO_BUDGET_WINDOW,
        ))
    }

    mod status {
        use rstest::rstest;

        use super::*;

        type Check = fn(&PlatformError) -> bool;

        #[rstest]
        #[case::ok(200)]
        #[case::created(201)]
        #[case::accepted(202)]
        #[tokio::test]
        async fn success_counts_for_every_client(#[case] status: u16) {
            let server = answering(
                ResponseTemplate::new(status)
                    .set_body_string(r#"{"data":[{"broadcaster_user_id":1}]}"#),
            )
            .await;
            mount_sent_chat(&server, status).await;
            let clients = Clients::over(&api_at(&server.uri()));

            for (label, outcome) in clients.every_call().await {
                assert!(outcome.is_ok(), "{label}: {outcome:?}");
            }
        }

        #[tokio::test]
        async fn no_content_counts_for_calls_reading_no_body() {
            let reads_a_body = ["send", "categories", "channel get", "pending redemptions"];
            let server = answering(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT)).await;
            let clients = Clients::over(&api_at(&server.uri()));

            for (label, outcome) in clients.every_call().await {
                if !reads_a_body.contains(&label) {
                    assert!(outcome.is_ok(), "{label}: {outcome:?}");
                }
            }
        }

        #[rstest]
        #[case::throttled_with_hint(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
                .insert_header("retry-after", "42"),
            |e: &PlatformError| matches!(
                e,
                PlatformError::RateLimited { retry_after } if *retry_after == Duration::from_secs(42)
            ),
        )]
        #[case::throttled_without_hint(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS),
            |e: &PlatformError| matches!(
                e,
                PlatformError::RateLimited { retry_after } if *retry_after == forge_net::DEFAULT_RETRY_AFTER
            ),
        )]
        #[case::unprocessable(
            ResponseTemplate::new(reqwest::StatusCode::UNPROCESSABLE_ENTITY)
                .set_body_string("bad title"),
            |e: &PlatformError| matches!(
                e,
                PlatformError::Http { status: 422, body } if body == "bad title"
            ),
        )]
        #[case::not_found(
            ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND),
            |e: &PlatformError| matches!(e, PlatformError::Http { status: 404, .. }),
        )]
        #[tokio::test]
        async fn failure_maps_to_platform_error_for_every_client(
            #[case] template: ResponseTemplate,
            #[case] check: Check,
        ) {
            let server = answering(template).await;
            let clients = Clients::over(&api_at(&server.uri()));

            for (label, outcome) in clients.every_call().await {
                let err = outcome.unwrap_err();
                assert!(check(err.cause()), "{label}: {err:?}");
            }
        }

        #[tokio::test]
        async fn unauthorized_is_auth_for_every_client() {
            let server = answering(ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED)).await;
            let clients = Clients::over(&api_at(&server.uri()));

            for (label, outcome) in clients.every_call().await {
                assert!(
                    matches!(
                        outcome.as_ref().map_err(CallFailure::cause),
                        Err(PlatformError::Auth { .. })
                    ),
                    "{label}: {outcome:?}"
                );
            }
        }

        const SCOPE_HINTS: [(&str, &str); 7] = [
            ("delete chat", "moderation:chat_message:manage"),
            ("channel update", "channel scope"),
            ("channel get", "channel scope"),
            ("ban", "moderation:ban"),
            ("unban", "moderation:ban"),
            ("reward create", "channel:rewards:write"),
            ("pending redemptions", "channel:rewards:write"),
        ];

        async fn forbidden_outcomes() -> Vec<(&'static str, Outcome)> {
            let server = answering(
                ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN).set_body_string("nope"),
            )
            .await;
            Clients::over(&api_at(&server.uri())).every_call().await
        }

        #[tokio::test]
        async fn forbidden_is_auth_naming_scope_for_scoped_clients() {
            for (label, outcome) in forbidden_outcomes().await {
                let Some((_, hint)) = SCOPE_HINTS.iter().find(|(hinted, _)| *hinted == label)
                else {
                    continue;
                };
                let failure = outcome.unwrap_err();
                assert!(
                    matches!(failure.cause(), PlatformError::Auth { reason } if reason.contains(hint)),
                    "{label}: {failure:?}"
                );
            }
        }

        #[tokio::test]
        async fn forbidden_stays_http_for_send_or_categories() {
            for (label, outcome) in forbidden_outcomes().await {
                if SCOPE_HINTS.iter().any(|(hinted, _)| *hinted == label) {
                    continue;
                }
                let failure = outcome.unwrap_err();
                assert!(
                    matches!(failure.cause(), PlatformError::Http { status: 403, body } if body == "nope"),
                    "{label}: {failure:?}"
                );
            }
        }
    }

    mod budget {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn exhausted_budget_fails_every_client() {
            let server = answering(ResponseTemplate::new(reqwest::StatusCode::OK)).await;
            let clients = Clients::over(&api_limited_by(&server.uri(), exhausted_limiter()));

            for (label, outcome) in clients.every_call().await {
                assert!(
                    matches!(
                        outcome.as_ref().map_err(CallFailure::cause),
                        Err(PlatformError::RateLimitExhausted)
                    ),
                    "{label}: {outcome:?}"
                );
            }
        }

        #[tokio::test]
        async fn is_shared_by_every_official_client() {
            let server = answering(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_string(r#"{"data":[{"broadcaster_user_id":1}]}"#),
            )
            .await;
            mount_sent_chat(&server, reqwest::StatusCode::OK.as_u16()).await;
            let calls = Clients::over(&api_at(&server.uri()))
                .every_call()
                .await
                .len();
            let shared = Clients::over(&api_limited_by(
                &server.uri(),
                Arc::new(GrantsThenExhausts::granting(calls)),
            ));

            let first_round = shared.every_call().await;
            let second_round = shared.every_call().await;

            assert!(first_round.iter().all(|(_, outcome)| outcome.is_ok()));
            for (label, outcome) in second_round {
                assert!(
                    matches!(
                        outcome.as_ref().map_err(CallFailure::cause),
                        Err(PlatformError::RateLimitExhausted)
                    ),
                    "{label}: {outcome:?}"
                );
            }
            assert_eq!(request_count(&server).await, calls * 2);
        }

        #[tokio::test]
        async fn remote_throttle_cools_every_official_client() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/chat"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
                        .insert_header("retry-after", "3600"),
                )
                .mount(&server)
                .await;
            let clients = Clients::over(&gateway_waiting_at_most(
                &server.uri(),
                official_bucket(),
                std::time::Duration::from_millis(1),
            ));
            let throttled = clients
                .send
                .send("hi", TOKEN, BROADCASTER_AUTHOR, None)
                .await;

            let after = clients.every_call().await;

            assert!(
                matches!(
                    throttled.as_ref().map_err(ChatSendFailure::cause),
                    Err(PlatformError::RateLimited { retry_after }) if *retry_after == Duration::from_secs(3600)
                ),
                "{throttled:?}"
            );
            for (label, outcome) in after {
                assert!(
                    matches!(
                        outcome.as_ref().map_err(CallFailure::cause),
                        Err(PlatformError::RateLimitExhausted)
                    ),
                    "{label}: {outcome:?}"
                );
            }
            assert_eq!(request_count(&server).await, 1);
        }

        #[rstest]
        #[case::rate_limited(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
                .insert_header("retry-after", "600")
        )]
        #[case::cloudflare_forbidden(
            ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)
                .set_body_string("<html>Just a moment...</html>")
        )]
        #[tokio::test]
        async fn channel_info_refusal_spares_official_calls(#[case] refusal: ResponseTemplate) {
            let channel_api = answering(refusal).await;
            let official = answering(sent_chat_answer(reqwest::StatusCode::OK.as_u16())).await;
            let bus = Arc::new(CapturingPublisher::default());
            let fetcher = channel_info_with(&channel_api.uri(), channel_info_bucket(), bus.clone());
            let send = KickSendChat::new(api_with(&official.uri(), official_bucket(), bus));

            let refused = fetcher.fetch("streamer").await;
            let sent = send.send("hi", TOKEN, BROADCASTER_AUTHOR, None).await;

            assert!(
                matches!(refused, Err(KickError::Http { .. })),
                "{refused:?}"
            );
            assert!(sent.is_ok(), "{sent:?}");
            assert_eq!(request_count(&official).await, 1);
        }
    }

    mod request_fail {
        use rstest::rstest;

        use super::*;

        fn recording_send(
            base: &str,
            limiter: Arc<dyn RateLimiter>,
        ) -> (KickSendChat, Arc<CapturingPublisher>) {
            let bus = Arc::new(CapturingPublisher::default());
            let send = KickSendChat::new(api_with(base, limiter, bus.clone()));
            (send, bus)
        }

        #[rstest]
        #[case::server_error(
            ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                .set_body_string("boom"),
            serde_json::json!({
                "endpoint": "/chat/{message_id}",
                "status_code": 500,
                "body_snippet": "boom",
                "retry_after_secs": null,
            }),
        )]
        #[case::throttled(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
                .insert_header("retry-after", "42")
                .set_body_string("slow down"),
            serde_json::json!({
                "endpoint": "/chat/{message_id}",
                "status_code": 429,
                "body_snippet": "slow down",
                "retry_after_secs": 42,
            }),
        )]
        #[tokio::test]
        async fn carries_endpoint_template(
            #[case] template: ResponseTemplate,
            #[case] expected: serde_json::Value,
        ) {
            let server = answering(template).await;
            let (send, bus) =
                recording_send(&server.uri(), crate::test_support::granting_limiter());

            send.delete("msg-77", TOKEN).await.unwrap_err();

            let published: Vec<(EventSource, serde_json::Value)> = bus
                .of_kind(RequestFailed::KIND)
                .into_iter()
                .map(|event| (event.source, event.payload))
                .collect();
            assert_eq!(published, vec![(EventSource::Kick, expected)]);
        }

        #[rstest]
        #[case::unauthorized(401)]
        #[case::forbidden(403)]
        #[case::not_found(404)]
        #[case::unprocessable(422)]
        #[tokio::test]
        async fn is_published_for_every_client(#[case] status: u16) {
            let server = answering(ResponseTemplate::new(status)).await;
            let bus = Arc::new(CapturingPublisher::default());
            let clients = Clients::over(&api_with(
                &server.uri(),
                crate::test_support::granting_limiter(),
                bus.clone(),
            ));

            let calls = clients.every_call().await.len();

            assert_eq!(bus.of_kind(RequestFailed::KIND).len(), calls);
        }

        #[derive(Clone, Copy)]
        enum StatuslessOutcome {
            Unreachable,
            ExhaustedBudget,
            Delivered,
        }

        #[rstest]
        #[case::unreachable(StatuslessOutcome::Unreachable)]
        #[case::exhausted_budget(StatuslessOutcome::ExhaustedBudget)]
        #[case::delivered(StatuslessOutcome::Delivered)]
        #[tokio::test]
        async fn is_not_published_without_status(#[case] outcome: StatuslessOutcome) {
            let server = answering(sent_chat_answer(reqwest::StatusCode::OK.as_u16())).await;
            let (send, bus) = match outcome {
                StatuslessOutcome::Unreachable => recording_send(
                    "http://127.0.0.1:0",
                    crate::test_support::granting_limiter(),
                ),
                StatuslessOutcome::ExhaustedBudget => {
                    recording_send("http://127.0.0.1:0", exhausted_limiter())
                }
                StatuslessOutcome::Delivered => {
                    recording_send(&server.uri(), crate::test_support::granting_limiter())
                }
            };

            let sent = send.send("hi", TOKEN, BROADCASTER_AUTHOR, None).await;

            assert_eq!(
                sent.is_ok(),
                matches!(outcome, StatuslessOutcome::Delivered),
                "{sent:?}"
            );
            assert!(bus.of_kind(RequestFailed::KIND).is_empty());
        }

        #[rstest]
        #[case::below_limit(BODY_SNIPPET_MAX_CHARS - 1, BODY_SNIPPET_MAX_CHARS - 1)]
        #[case::at_limit(BODY_SNIPPET_MAX_CHARS, BODY_SNIPPET_MAX_CHARS)]
        #[case::above_limit(BODY_SNIPPET_MAX_CHARS + 1, BODY_SNIPPET_MAX_CHARS)]
        #[tokio::test]
        async fn caps_body_snippet_at_char_limit(
            #[case] body_chars: usize,
            #[case] expected_chars: usize,
        ) {
            let server = answering(
                ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                    .set_body_string("\u{456}".repeat(body_chars)),
            )
            .await;
            let (send, bus) =
                recording_send(&server.uri(), crate::test_support::granting_limiter());

            send.send("hi", TOKEN, BROADCASTER_AUTHOR, None)
                .await
                .unwrap_err();

            let events = bus.of_kind(RequestFailed::KIND);
            let snippet = events[0].payload["body_snippet"].as_str().unwrap();
            assert_eq!(snippet.chars().count(), expected_chars);
        }
    }

    mod echoed_token {
        use rstest::rstest;

        use super::*;

        async fn echoing_calls(
            status: u16,
        ) -> (Vec<(&'static str, Outcome)>, Arc<CapturingPublisher>) {
            let echo = format!("invalid token {TOKEN} for Bearer {TOKEN}");
            let server = answering(ResponseTemplate::new(status).set_body_string(echo)).await;
            let bus = Arc::new(CapturingPublisher::default());
            let clients = Clients::over(&api_with(
                &server.uri(),
                crate::test_support::granting_limiter(),
                bus.clone(),
            ));
            (clients.every_call().await, bus)
        }

        #[rstest]
        #[case::unauthorized(401)]
        #[case::forbidden(403)]
        #[case::throttled(429)]
        #[case::server_error(500)]
        #[tokio::test]
        async fn stays_out_of_errors(#[case] status: u16) {
            let (outcomes, _bus) = echoing_calls(status).await;

            for (label, outcome) in outcomes {
                let failure = outcome.unwrap_err();
                let err = failure.cause();
                assert!(
                    !format!("{err} {err:?}").contains(TOKEN),
                    "{label} leaked the token: {err:?}"
                );
            }
        }

        #[rstest]
        #[case::unauthorized(401)]
        #[case::forbidden(403)]
        #[case::throttled(429)]
        #[case::server_error(500)]
        #[tokio::test]
        async fn stays_out_of_request_fail(#[case] status: u16) {
            let (_outcomes, bus) = echoing_calls(status).await;

            for event in bus.of_kind(RequestFailed::KIND) {
                assert!(
                    !event.payload.to_string().contains(TOKEN),
                    "request.fail leaked the token: {}",
                    event.payload
                );
            }
        }
    }

    #[tokio::test]
    async fn transport_failure_is_tokenless_network_error() {
        let clients = Clients::over(&api_at("http://127.0.0.1:0"));

        for (label, outcome) in clients.every_call().await {
            let failure = outcome.unwrap_err();
            let err = failure.cause();
            let rendered = format!("{err} {err:?}");
            assert!(
                matches!(err, PlatformError::Network { .. }) && !rendered.contains(TOKEN),
                "{label}: {rendered}"
            );
        }
    }
}
