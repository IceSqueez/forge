use crate::error::TwitchError;
use std::sync::Arc;

use async_trait::async_trait;
pub(crate) use forge_net::status::CONFLICT;
use forge_net::status::{NOT_FOUND, TOO_MANY_REQUESTS};
use forge_net::{ExpectedRefusal, Gateway, GatewayFailure, GatewayRequest, Method, RequestBody};
use forge_types::OAuthToken;
use forge_types::Secret;
use tracing::{debug, warn};

pub(crate) const CLIENT_ID_HEADER: &str = "Client-Id";
const SERVER_ERROR_STATUSES: std::ops::RangeInclusive<u16> = 500..=599;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelixMethod {
    Get,
    Post,
    Patch,
    Put,
    Delete,
}

impl From<HelixMethod> for Method {
    fn from(method: HelixMethod) -> Self {
        match method {
            HelixMethod::Get => Self::Get,
            HelixMethod::Post => Self::Post,
            HelixMethod::Patch => Self::Patch,
            HelixMethod::Put => Self::Put,
            HelixMethod::Delete => Self::Delete,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HelixRequest {
    pub method: HelixMethod,
    pub path: &'static str,
    pub query: Vec<(String, String)>,
    pub body: Option<serde_json::Value>,
    pub expected_refusals: Vec<ExpectedRefusal>,
}

impl HelixRequest {
    pub fn new(method: HelixMethod, path: &'static str) -> Self {
        Self {
            method,
            path,
            query: Vec::new(),
            body: None,
            expected_refusals: Vec::new(),
        }
    }

    pub fn query(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((key.into(), value.into()));
        self
    }

    pub fn body(mut self, body: serde_json::Value) -> Self {
        self.body = Some(body);
        self
    }

    pub(crate) fn expect_status(mut self, status: u16) -> Self {
        self.expected_refusals.push(ExpectedRefusal::status(status));
        self
    }

    pub(crate) fn expect_status_with_excerpt(mut self, status: u16, marker: &'static str) -> Self {
        self.expected_refusals
            .push(ExpectedRefusal::status_with_excerpt(status, marker));
        self
    }
}

impl TwitchError {
    pub(crate) fn is_already_exists(&self) -> bool {
        matches!(self, Self::Http { status, .. } if *status == CONFLICT)
    }

    pub(crate) fn is_not_found(&self) -> bool {
        matches!(self, Self::Http { status, .. } if *status == NOT_FOUND)
    }

    pub(crate) fn is_server_error(&self) -> bool {
        matches!(self, Self::Http { status, .. } if SERVER_ERROR_STATUSES.contains(status))
    }
}

impl From<GatewayFailure> for TwitchError {
    fn from(failure: GatewayFailure) -> Self {
        match failure {
            GatewayFailure::Unauthorized { .. } => Self::ReauthRequired,
            GatewayFailure::BudgetExhausted { .. } => Self::RateLimited,
            GatewayFailure::RateLimited { status, .. } if status == TOO_MANY_REQUESTS => {
                Self::RateLimited
            }
            other => match other.status() {
                Some(status) => Self::Http {
                    status,
                    body: other
                        .excerpt()
                        .map(|excerpt| excerpt.as_str().to_owned())
                        .unwrap_or_default(),
                },
                None => Self::Transport(other.to_string()),
            },
        }
    }
}

#[async_trait]
pub trait HelixTokenSource: Send + Sync {
    async fn access_token(&self) -> Result<OAuthToken, TwitchError>;
}

#[async_trait]
pub(crate) trait HelixTokenRefresher: Send + Sync {
    async fn refresh(&self, failed_token: &OAuthToken) -> Result<OAuthToken, TwitchError>;
}

pub(crate) struct FixedTokenSource(OAuthToken);

impl FixedTokenSource {
    pub(crate) fn new(token: OAuthToken) -> Self {
        Self(token)
    }
}

#[async_trait]
impl HelixTokenSource for FixedTokenSource {
    async fn access_token(&self) -> Result<OAuthToken, TwitchError> {
        Ok(self.0.clone())
    }
}

#[derive(Debug, Clone)]
pub enum HelixStage {
    NotSent,
    Refused,
    Dispatched(Box<GatewayFailure>),
    Unreadable,
}

#[derive(Debug)]
pub struct HelixFailure {
    stage: HelixStage,
    error: TwitchError,
}

impl HelixFailure {
    fn not_sent(error: TwitchError) -> Self {
        Self::staged(HelixStage::NotSent, error)
    }

    fn refused(error: TwitchError) -> Self {
        Self::staged(HelixStage::Refused, error)
    }

    fn dispatched(failure: GatewayFailure) -> Self {
        let error = failure.clone().into();
        Self::staged(HelixStage::Dispatched(Box::new(failure)), error)
    }

    fn unreadable(error: TwitchError) -> Self {
        Self::staged(HelixStage::Unreadable, error)
    }

    pub fn staged(stage: HelixStage, error: TwitchError) -> Self {
        Self { stage, error }
    }

    fn token_rejected(&self) -> bool {
        matches!(&self.stage, HelixStage::Dispatched(failure) if matches!(**failure, GatewayFailure::Unauthorized { .. }))
    }

    pub(crate) fn into_parts(self) -> (HelixStage, TwitchError) {
        (self.stage, self.error)
    }

    pub fn into_error(self) -> TwitchError {
        self.error
    }
}

#[async_trait]
pub trait HelixTransport: Send + Sync {
    async fn dispatch(&self, request: HelixRequest) -> Result<serde_json::Value, HelixFailure>;

    async fn execute(&self, request: HelixRequest) -> Result<serde_json::Value, TwitchError> {
        self.dispatch(request)
            .await
            .map_err(HelixFailure::into_error)
    }
}

pub struct HelixHttpTransport {
    gateway: Gateway,
    client_id: String,
    tokens: Arc<dyn HelixTokenSource>,
    refresher: Option<Arc<dyn HelixTokenRefresher>>,
}

impl HelixHttpTransport {
    pub fn new(gateway: Gateway, client_id: String, tokens: Arc<dyn HelixTokenSource>) -> Self {
        Self {
            gateway,
            client_id,
            tokens,
            refresher: None,
        }
    }

    pub(crate) fn with_refresher(mut self, refresher: Arc<dyn HelixTokenRefresher>) -> Self {
        self.refresher = Some(refresher);
        self
    }

    fn outbound(
        &self,
        request: &HelixRequest,
        token: &OAuthToken,
    ) -> Result<GatewayRequest, TwitchError> {
        let mut outbound = GatewayRequest::new(request.method.into(), request.path)
            .label(request.path)
            .header(CLIENT_ID_HEADER, self.client_id.as_str())
            .bearer(Secret::new(token.expose()));
        for (name, value) in &request.query {
            outbound = outbound.query(name.as_str(), value.as_str());
        }
        for refusal in &request.expected_refusals {
            outbound = outbound.expect_refusal(refusal.clone());
        }
        if let Some(body) = &request.body {
            let body = RequestBody::json(body)
                .map_err(|error| TwitchError::Transport(error.to_string()))?;
            outbound = outbound.body(body);
        }
        Ok(outbound)
    }

    async fn attempt(
        &self,
        request: &HelixRequest,
        token: &OAuthToken,
    ) -> Result<serde_json::Value, HelixFailure> {
        let outbound = self
            .outbound(request, token)
            .map_err(HelixFailure::not_sent)?;
        let response = match self.gateway.send(outbound).await {
            Ok(response) => response,
            Err(failure @ GatewayFailure::Unauthorized { .. }) => {
                debug!(path = request.path, "helix rejected the token");
                return Err(HelixFailure::dispatched(failure));
            }
            Err(failure) => {
                warn!(path = request.path, error = %failure, "helix request failed");
                return Err(HelixFailure::dispatched(failure));
            }
        };
        debug!(method = ?request.method, path = request.path, status = response.status(), "helix response");
        if response.body().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        response.json().map_err(|error| {
            HelixFailure::unreadable(TwitchError::UndecodableResponse(error.to_string()))
        })
    }
}

#[async_trait]
impl HelixTransport for HelixHttpTransport {
    async fn dispatch(&self, request: HelixRequest) -> Result<serde_json::Value, HelixFailure> {
        let token = self
            .tokens
            .access_token()
            .await
            .map_err(HelixFailure::not_sent)?;
        match self.attempt(&request, &token).await {
            Err(failure) if failure.token_rejected() => match &self.refresher {
                Some(refresher) => {
                    debug!(
                        path = request.path,
                        "helix rejected the token; refreshing once and retrying"
                    );
                    let fresh = refresher
                        .refresh(&token)
                        .await
                        .map_err(HelixFailure::refused)?;
                    self.attempt(&request, &fresh).await
                }
                None => Err(failure),
            },
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::bot_account::RecordingBus;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use rstest::rstest;

    use super::*;
    use crate::helix_gateway::helix_gateway;
    use crate::test_support::endpoints_with;
    use forge_events::{Event, EventPublisher, EventSource};
    use forge_net::RateLimiter;
    use forge_net::test_support::RecordingRateLimiter;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const SENTINEL: &str = "FAKE_HELIX_TOKEN_SENTINEL_qq123";
    const FRESH: &str = "FAKE_HELIX_FRESH_TOKEN_zz789";
    const CLIENT_ID: &str = "test-client-id";
    const INTERACTIVE_BODY_CAP: usize = 4 * 1024 * 1024;

    struct StaticTokenSource;

    #[async_trait]
    impl HelixTokenSource for StaticTokenSource {
        async fn access_token(&self) -> Result<OAuthToken, TwitchError> {
            Ok(OAuthToken::new(SENTINEL))
        }
    }

    struct FailingTokenSource;

    #[async_trait]
    impl HelixTokenSource for FailingTokenSource {
        async fn access_token(&self) -> Result<OAuthToken, TwitchError> {
            Err(TwitchError::Credentials("no twitch credentials".to_owned()))
        }
    }

    #[derive(Default)]
    struct CountingRefresher {
        calls: AtomicU32,
    }

    #[async_trait]
    impl HelixTokenRefresher for CountingRefresher {
        async fn refresh(&self, _failed_token: &OAuthToken) -> Result<OAuthToken, TwitchError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(OAuthToken::new(FRESH))
        }
    }

    struct FailingRefresher;

    #[async_trait]
    impl HelixTokenRefresher for FailingRefresher {
        async fn refresh(&self, _failed_token: &OAuthToken) -> Result<OAuthToken, TwitchError> {
            Err(TwitchError::ReauthRequired)
        }
    }

    fn request_fails(bus: &RecordingBus) -> Vec<Event> {
        bus.of_kind("request.fail")
    }

    fn single_request_fail(bus: &RecordingBus) -> Event {
        let mut events = request_fails(bus);
        assert_eq!(events.len(), 1, "expected exactly one request.fail");
        events.remove(0)
    }

    struct Harness {
        transport: HelixHttpTransport,
        limiter: Arc<RecordingRateLimiter>,
        bus: Arc<RecordingBus>,
    }

    fn harness_with(
        base_url: &str,
        limiter: Arc<RecordingRateLimiter>,
        tokens: Arc<dyn HelixTokenSource>,
    ) -> Harness {
        let bus = Arc::new(RecordingBus::default());
        let endpoints = endpoints_with(&[(crate::endpoint_surfaces::TWITCH_API, base_url)]);
        let gateway = helix_gateway(
            &endpoints,
            Arc::clone(&limiter) as Arc<dyn RateLimiter>,
            Arc::clone(&bus) as Arc<dyn EventPublisher>,
        )
        .unwrap();
        Harness {
            transport: HelixHttpTransport::new(gateway, CLIENT_ID.to_owned(), tokens),
            limiter,
            bus,
        }
    }

    fn harness(base_url: &str) -> Harness {
        harness_with(
            base_url,
            Arc::new(RecordingRateLimiter::granting()),
            Arc::new(StaticTokenSource),
        )
    }

    fn users() -> HelixRequest {
        HelixRequest::new(HelixMethod::Get, "/helix/users")
    }

    async fn server_answering(response: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(response)
            .mount(&server)
            .await;
        server
    }

    fn status(code: reqwest::StatusCode) -> ResponseTemplate {
        ResponseTemplate::new(code)
    }

    fn oversized() -> ResponseTemplate {
        status(reqwest::StatusCode::OK).set_body_bytes(vec![b' '; INTERACTIVE_BODY_CAP + 1])
    }

    fn with_headers(code: reqwest::StatusCode, headers: &[(&str, &str)]) -> ResponseTemplate {
        headers
            .iter()
            .fold(status(code), |response, (name, value)| {
                response.insert_header(*name, *value)
            })
    }

    fn exhausted_at(base_url: &str) -> Harness {
        harness_with(
            base_url,
            Arc::new(RecordingRateLimiter::exhausted()),
            Arc::new(StaticTokenSource),
        )
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn sends_auth_headers_with_query() {
            let server = MockServer::start().await;
            let payload = serde_json::json!({"data": [{"id": "42"}]});
            Mock::given(method("GET"))
                .and(path("/helix/users"))
                .and(query_param("login", "someone"))
                .and(header(
                    "Authorization",
                    format!("Bearer {SENTINEL}").as_str(),
                ))
                .and(header("Client-Id", CLIENT_ID))
                .respond_with(status(reqwest::StatusCode::OK).set_body_json(payload.clone()))
                .mount(&server)
                .await;
            let h = harness(&server.uri());

            let value = h
                .transport
                .execute(users().query("login", "someone"))
                .await
                .unwrap();

            assert_eq!(value, payload);
        }

        #[tokio::test]
        async fn sends_json_body_on_writes() {
            let server = MockServer::start().await;
            let body = serde_json::json!({"data": {"user_id": "7", "reason": "spam"}});
            Mock::given(method("POST"))
                .and(path("/helix/moderation/bans"))
                .and(wiremock::matchers::body_json(body.clone()))
                .respond_with(
                    status(reqwest::StatusCode::OK).set_body_json(serde_json::json!({"ok": 1})),
                )
                .mount(&server)
                .await;
            let h = harness(&server.uri());

            let value = h
                .transport
                .execute(HelixRequest::new(HelixMethod::Post, "/helix/moderation/bans").body(body))
                .await
                .unwrap();

            assert_eq!(value["ok"], 1);
        }

        #[tokio::test]
        async fn returns_null_for_empty_success_body() {
            let server = MockServer::start().await;
            Mock::given(method("DELETE"))
                .and(path("/helix/moderation/bans"))
                .respond_with(status(reqwest::StatusCode::NO_CONTENT))
                .mount(&server)
                .await;
            let h = harness(&server.uri());

            let value = h
                .transport
                .execute(HelixRequest::new(
                    HelixMethod::Delete,
                    "/helix/moderation/bans",
                ))
                .await
                .unwrap();

            assert_eq!(value, serde_json::Value::Null);
        }

        #[tokio::test]
        async fn maps_malformed_body_to_undecodable_response() {
            let server =
                server_answering(status(reqwest::StatusCode::OK).set_body_string("not-json")).await;
            let h = harness(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(
                matches!(err, TwitchError::UndecodableResponse(_)),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn maps_oversized_body_to_transport_error() {
            let server = server_answering(oversized()).await;
            let h = harness(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(matches!(err, TwitchError::Transport(_)), "{err:?}");
        }

        #[tokio::test]
        async fn maps_forbidden_to_http_error_carrying_body() {
            let server = server_answering(
                status(reqwest::StatusCode::FORBIDDEN).set_body_string(r#"{"error":"Forbidden"}"#),
            )
            .await;
            let h = harness(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(
                matches!(&err, TwitchError::Http { status: 403, body } if body.contains("Forbidden")),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn never_echoes_bearer_in_http_error_body() {
            let echoed = format!("{{\"echo\":\"{SENTINEL}\"}}");
            let server = server_answering(
                status(reqwest::StatusCode::INTERNAL_SERVER_ERROR).set_body_string(echoed),
            )
            .await;
            let h = harness(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(
                matches!(&err, TwitchError::Http { status: 500, body } if !body.contains(SENTINEL)),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn maps_exhausted_local_budget_to_rate_limited() {
            let server = MockServer::start().await;
            let h = exhausted_at(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(matches!(err, TwitchError::RateLimited), "{err:?}");
        }

        #[tokio::test]
        async fn propagates_token_source_failure_without_request() {
            let server = MockServer::start().await;
            let h = harness_with(
                &server.uri(),
                Arc::new(RecordingRateLimiter::granting()),
                Arc::new(FailingTokenSource),
            );

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(
                matches!(err, TwitchError::Credentials(_))
                    && server.received_requests().await.unwrap().is_empty(),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn hides_credentials_in_transport_error() {
            let h = harness("http://127.0.0.1:1");

            let err = h.transport.execute(users()).await.unwrap_err();

            let display = err.to_string();
            assert!(
                matches!(err, TwitchError::Transport(_))
                    && !display.contains("127.0.0.1")
                    && !display.contains(SENTINEL),
                "{display}"
            );
        }
    }

    mod too_many_requests {
        use super::*;

        #[tokio::test]
        async fn maps_to_rate_limited() {
            let server = server_answering(status(reqwest::StatusCode::TOO_MANY_REQUESTS)).await;
            let h = harness(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(matches!(err, TwitchError::RateLimited), "{err:?}");
        }

        #[rstest]
        #[case::ratelimit_reset_wins(&[("Ratelimit-Reset", "1"), ("Retry-After", "7")], 0)]
        #[case::retry_after(&[("Retry-After", "7")], 7)]
        #[case::no_hint(&[], 5)]
        #[tokio::test]
        async fn cools_limiter_by_hinted_wait(
            #[case] headers: &[(&str, &str)],
            #[case] expected_secs: u64,
        ) {
            let server = server_answering(with_headers(
                reqwest::StatusCode::TOO_MANY_REQUESTS,
                headers,
            ))
            .await;
            let h = harness(&server.uri());

            h.transport.execute(users()).await.unwrap_err();

            assert_eq!(
                h.limiter.observed_throttles(),
                vec![Duration::from_secs(expected_secs)]
            );
        }
    }

    mod service_unavailable {
        use super::*;

        #[rstest]
        #[case::ratelimit_reset_only(&[("Ratelimit-Reset", "4102444800")])]
        #[case::retry_after(&[("Retry-After", "7")])]
        #[tokio::test]
        async fn stays_http_error(#[case] headers: &[(&str, &str)]) {
            let server = server_answering(with_headers(
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                headers,
            ))
            .await;
            let h = harness(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(
                matches!(err, TwitchError::Http { status: 503, .. }),
                "{err:?}"
            );
        }

        #[rstest]
        #[case::ratelimit_reset_only(&[("Ratelimit-Reset", "4102444800")], vec![])]
        #[case::retry_after(&[("Retry-After", "7")], vec![Duration::from_secs(7)])]
        #[tokio::test]
        async fn cools_limiter_only_by_retry_after(
            #[case] headers: &[(&str, &str)],
            #[case] expected: Vec<Duration>,
        ) {
            let server = server_answering(with_headers(
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                headers,
            ))
            .await;
            let h = harness(&server.uri());

            h.transport.execute(users()).await.unwrap_err();

            assert_eq!(h.limiter.observed_throttles(), expected);
        }
    }

    mod unauthorized {
        use super::*;

        #[tokio::test]
        async fn maps_to_reauth_without_refresher() {
            let server = server_answering(status(reqwest::StatusCode::UNAUTHORIZED)).await;
            let h = harness(&server.uri());

            let err = h.transport.execute(users()).await.unwrap_err();

            assert!(matches!(err, TwitchError::ReauthRequired), "{err:?}");
        }

        #[tokio::test]
        async fn retries_once_with_fresh_token() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(header(
                    "Authorization",
                    format!("Bearer {SENTINEL}").as_str(),
                ))
                .respond_with(status(reqwest::StatusCode::UNAUTHORIZED))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(header("Authorization", format!("Bearer {FRESH}").as_str()))
                .respond_with(
                    status(reqwest::StatusCode::OK).set_body_json(serde_json::json!({"ok": 1})),
                )
                .mount(&server)
                .await;
            let refresher = Arc::new(CountingRefresher::default());
            let transport = harness(&server.uri())
                .transport
                .with_refresher(Arc::clone(&refresher) as Arc<dyn HelixTokenRefresher>);

            let value = transport.execute(users()).await.unwrap();

            assert_eq!(
                (value["ok"].as_i64(), refresher.calls.load(Ordering::SeqCst)),
                (Some(1), 1)
            );
        }

        #[tokio::test]
        async fn gives_up_with_reauth_when_rejected_after_refresh() {
            let server = server_answering(status(reqwest::StatusCode::UNAUTHORIZED)).await;
            let refresher = Arc::new(CountingRefresher::default());
            let transport = harness(&server.uri())
                .transport
                .with_refresher(Arc::clone(&refresher) as Arc<dyn HelixTokenRefresher>);

            let err = transport.execute(users()).await.unwrap_err();

            assert!(
                matches!(err, TwitchError::ReauthRequired)
                    && refresher.calls.load(Ordering::SeqCst) == 1
                    && server.received_requests().await.unwrap().len() == 2,
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn never_retries_after_failed_refresh() {
            let server = server_answering(status(reqwest::StatusCode::UNAUTHORIZED)).await;
            let transport = harness(&server.uri())
                .transport
                .with_refresher(Arc::new(FailingRefresher));

            transport.dispatch(users()).await.unwrap_err();

            assert_eq!(server.received_requests().await.unwrap().len(), 1);
        }
    }

    mod request_fail {
        use super::*;

        #[tokio::test]
        async fn carries_endpoint_status_with_body_snippet() {
            let server = server_answering(
                status(reqwest::StatusCode::FORBIDDEN).set_body_string(r#"{"error":"Forbidden"}"#),
            )
            .await;
            let h = harness(&server.uri());

            h.transport.execute(users()).await.unwrap_err();

            let event = single_request_fail(&h.bus);
            let keys: BTreeSet<&str> = event
                .payload
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(
                (
                    event.source,
                    keys,
                    &event.payload["endpoint"],
                    &event.payload["status_code"],
                    &event.payload["retry_after_secs"],
                    event.payload["body_snippet"]
                        .as_str()
                        .is_some_and(|snippet| snippet.contains("Forbidden"))
                ),
                (
                    EventSource::Twitch,
                    BTreeSet::from([
                        "body_snippet",
                        "endpoint",
                        "retry_after_secs",
                        "status_code"
                    ]),
                    &serde_json::json!("/helix/users"),
                    &serde_json::json!(403),
                    &serde_json::Value::Null,
                    true
                )
            );
        }

        #[tokio::test]
        async fn cuts_body_snippet_by_chars() {
            let server = server_answering(
                status(reqwest::StatusCode::INTERNAL_SERVER_ERROR).set_body_string("я".repeat(300)),
            )
            .await;
            let h = harness(&server.uri());

            h.transport.execute(users()).await.unwrap_err();

            let event = single_request_fail(&h.bus);
            let snippet = event.payload["body_snippet"].as_str().unwrap();
            assert_eq!(snippet.chars().count(), 200);
        }

        #[rstest]
        #[case::ratelimit_reset_wins(
            with_headers(reqwest::StatusCode::TOO_MANY_REQUESTS, &[("Ratelimit-Reset", "1"), ("Retry-After", "7")]),
            429,
            0
        )]
        #[case::retry_after(
            with_headers(reqwest::StatusCode::TOO_MANY_REQUESTS, &[("Retry-After", "7")]),
            429,
            7
        )]
        #[case::no_hint(status(reqwest::StatusCode::TOO_MANY_REQUESTS), 429, 5)]
        #[case::service_unavailable_retry_after(
            with_headers(reqwest::StatusCode::SERVICE_UNAVAILABLE, &[("Retry-After", "7")]),
            503,
            7
        )]
        #[tokio::test]
        async fn carries_retry_after_of_throttle(
            #[case] response: ResponseTemplate,
            #[case] status_code: u16,
            #[case] retry_after_secs: u64,
        ) {
            let server = server_answering(response).await;
            let h = harness(&server.uri());

            h.transport.execute(users()).await.unwrap_err();

            let event = single_request_fail(&h.bus);
            assert_eq!(
                (
                    &event.payload["status_code"],
                    &event.payload["retry_after_secs"]
                ),
                (
                    &serde_json::json!(status_code),
                    &serde_json::json!(retry_after_secs)
                )
            );
        }

        #[derive(Clone, Copy, Debug)]
        enum Statusless {
            Oversized,
            Refused,
            BudgetExhausted,
        }

        #[rstest]
        #[case::oversized_body(Statusless::Oversized)]
        #[case::connection_refused(Statusless::Refused)]
        #[case::budget_exhausted(Statusless::BudgetExhausted)]
        #[tokio::test]
        async fn is_not_published_without_status(#[case] failure: Statusless) {
            let server = server_answering(oversized()).await;
            let h = match failure {
                Statusless::Oversized => harness(&server.uri()),
                Statusless::Refused => harness("http://127.0.0.1:1"),
                Statusless::BudgetExhausted => exhausted_at(&server.uri()),
            };

            h.transport.execute(users()).await.unwrap_err();

            assert!(request_fails(&h.bus).is_empty());
        }
    }

    mod dispatch {
        use super::*;

        type StageExpectation = fn(&HelixStage) -> bool;

        #[derive(Clone, Copy, Debug)]
        enum Setup {
            NoToken,
            BudgetSpent,
            UnreadableBody,
            ServerError,
            ConnectionRefused,
            RefreshFailed,
            RejectedAfterRefresh,
        }

        async fn failing_transport(setup: Setup) -> (MockServer, HelixHttpTransport) {
            let answer = match setup {
                Setup::UnreadableBody => {
                    status(reqwest::StatusCode::OK).set_body_string("not-json")
                }
                Setup::RefreshFailed | Setup::RejectedAfterRefresh => {
                    status(reqwest::StatusCode::UNAUTHORIZED)
                }
                _ => status(reqwest::StatusCode::SERVICE_UNAVAILABLE),
            };
            let server = server_answering(answer).await;
            let uri = server.uri();
            let transport = match setup {
                Setup::NoToken => {
                    harness_with(
                        &uri,
                        Arc::new(RecordingRateLimiter::granting()),
                        Arc::new(FailingTokenSource),
                    )
                    .transport
                }
                Setup::BudgetSpent => exhausted_at(&uri).transport,
                Setup::ConnectionRefused => harness("http://127.0.0.1:1").transport,
                Setup::RefreshFailed => harness(&uri)
                    .transport
                    .with_refresher(Arc::new(FailingRefresher)),
                Setup::RejectedAfterRefresh => harness(&uri)
                    .transport
                    .with_refresher(Arc::new(CountingRefresher::default())),
                Setup::UnreadableBody | Setup::ServerError => harness(&uri).transport,
            };
            (server, transport)
        }

        #[rstest]
        #[case::no_token(Setup::NoToken, |stage: &HelixStage| matches!(stage, HelixStage::NotSent))]
        #[case::budget_spent(
            Setup::BudgetSpent,
            |stage: &HelixStage| matches!(stage, HelixStage::Dispatched(failure) if matches!(**failure, GatewayFailure::BudgetExhausted { .. }))
        )]
        #[case::unreadable_body(Setup::UnreadableBody, |stage: &HelixStage| matches!(stage, HelixStage::Unreadable))]
        #[case::server_error(
            Setup::ServerError,
            |stage: &HelixStage| matches!(stage, HelixStage::Dispatched(failure) if matches!(**failure, GatewayFailure::ServerError { .. }))
        )]
        #[case::connection_refused(
            Setup::ConnectionRefused,
            |stage: &HelixStage| matches!(stage, HelixStage::Dispatched(failure) if matches!(**failure, GatewayFailure::Transport(_)))
        )]
        #[case::refresh_failed(Setup::RefreshFailed, |stage: &HelixStage| matches!(stage, HelixStage::Refused))]
        #[case::rejected_after_refresh(
            Setup::RejectedAfterRefresh,
            |stage: &HelixStage| matches!(stage, HelixStage::Dispatched(failure) if matches!(**failure, GatewayFailure::Unauthorized { .. }))
        )]
        #[tokio::test]
        async fn stages_failure_by_how_far_request_got(
            #[case] setup: Setup,
            #[case] is_expected: StageExpectation,
        ) {
            let (_server, transport) = failing_transport(setup).await;

            let (stage, _) = transport.dispatch(users()).await.unwrap_err().into_parts();

            assert!(is_expected(&stage), "{stage:?}");
        }
    }
}
