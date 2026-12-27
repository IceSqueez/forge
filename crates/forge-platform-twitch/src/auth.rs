use std::time::{Duration, SystemTime};

use tokio::time::Instant;

use forge_net::{Gateway, GatewayRequest};
use forge_platform_core::{DeviceAuthEnd, PlatformError, PollCadence, PollCadenceSource};
use forge_types::OAuthToken;
use forge_types::Secret;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, trace};

use crate::helix::CLIENT_ID_HEADER;
use crate::oauth_client::{
    DevicePoll, TokenGrant, TwitchOAuthClient, ValidatedToken, decode, oauth_error,
};

const HELIX_USERS_PATH: &str = "/helix/users";

const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(5);
const MIN_POLL_INTERVAL_SECS: u64 = 1;
const SLOW_DOWN_INCREMENT: Duration = Duration::from_secs(5);

pub const TWITCH_BROADCASTER_SCOPES: &[&str] = &[
    "chat:read",
    "chat:edit",
    "user:read:chat",
    "user:write:chat",
    "user:read:whispers",
    "user:manage:whispers",
    "channel:read:subscriptions",
    "bits:read",
    "channel:read:hype_train",
    "channel:read:charity",
    "channel:read:goals",
    "moderator:read:followers",
    "moderation:read",
    "moderator:read:suspicious_users",
    "moderator:read:automod_settings",
    "channel:moderate",
    "moderator:manage:announcements",
    "moderator:manage:automod",
    "moderator:manage:automod_settings",
    "moderator:manage:banned_users",
    "moderator:manage:blocked_terms",
    "moderator:manage:chat_messages",
    "moderator:manage:chat_settings",
    "moderator:manage:shield_mode",
    "moderator:manage:shoutouts",
    "moderator:manage:unban_requests",
    "moderator:manage:warnings",
    "channel:manage:broadcast",
    "channel:manage:moderators",
    "channel:manage:raids",
    "channel:manage:vips",
    "channel:read:redemptions",
    "channel:manage:redemptions",
    "channel:manage:polls",
    "channel:manage:predictions",
    "channel:read:ads",
    "channel:manage:ads",
    "channel:edit:commercial",
    "channel:manage:guest_star",
];

pub(crate) const TWITCH_BOT_SCOPES: &[&str] = &[
    "user:write:chat",
    "user:manage:whispers",
    "moderator:manage:announcements",
    "moderator:manage:shoutouts",
];

const DEVICE_LIFETIME_OUT_OF_RANGE_REASON: &str = "device code lifetime out of range";

#[derive(Debug, Clone)]
pub struct UserInfo {
    pub id: String,
    pub login: String,
}

#[derive(Debug, Clone)]
pub struct DeviceCodeInfo {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at: SystemTime,
    pub poll_cadence: PollCadence,
}

#[derive(Debug, Clone)]
pub struct TwitchAuthBundle {
    pub access_token: OAuthToken,
    pub refresh_token: Option<OAuthToken>,
    pub user_info: UserInfo,
    pub expires_at: Option<std::time::SystemTime>,
}

#[derive(Deserialize)]
struct HelixUsers {
    data: Vec<HelixUser>,
}

#[derive(Deserialize)]
struct HelixUser {
    id: String,
    login: String,
}

#[derive(Clone)]
pub(crate) struct TwitchSignIn {
    oauth: TwitchOAuthClient,
    helix: Gateway,
}

impl TwitchSignIn {
    pub(crate) fn new(oauth: TwitchOAuthClient, helix: Gateway) -> Self {
        Self { oauth, helix }
    }

    pub(crate) fn broadcaster_flow(&self) -> TwitchAuthFlow {
        TwitchAuthFlow::new(
            self.oauth.clone(),
            self.helix.clone(),
            TwitchAuthFlowConfig::default(),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DeviceTiming {
    pub poll_interval: Option<Duration>,
    pub lifetime: Option<Duration>,
    pub slow_down_increment: Duration,
}

impl Default for DeviceTiming {
    fn default() -> Self {
        Self {
            poll_interval: None,
            lifetime: None,
            slow_down_increment: SLOW_DOWN_INCREMENT,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TwitchAccountRole {
    #[default]
    Broadcaster,
    Bot,
}

impl TwitchAccountRole {
    fn scopes(self) -> &'static [&'static str] {
        match self {
            Self::Broadcaster => TWITCH_BROADCASTER_SCOPES,
            Self::Bot => TWITCH_BOT_SCOPES,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TwitchAuthFlowConfig {
    pub role: TwitchAccountRole,
    pub timing: DeviceTiming,
}

pub struct TwitchAuthFlow {
    oauth: TwitchOAuthClient,
    helix: Gateway,
    scopes: &'static [&'static str],
    pending: Option<PendingDevice>,
    poll_interval: PollCadenceSource,
    timing: DeviceTiming,
}

#[derive(Clone)]
struct PendingDevice {
    code: Secret,
    deadline: Instant,
}

impl TwitchAuthFlow {
    pub fn new(oauth: TwitchOAuthClient, helix: Gateway, config: TwitchAuthFlowConfig) -> Self {
        Self {
            oauth,
            helix,
            scopes: config.role.scopes(),
            pending: None,
            poll_interval: PollCadenceSource::new(DEFAULT_POLL_INTERVAL),
            timing: config.timing,
        }
    }

    pub(crate) fn client_id(&self) -> &str {
        self.oauth.client_id()
    }

    pub async fn start(&mut self) -> Result<DeviceCodeInfo, PlatformError> {
        let authorization = self.oauth.request_device_code(self.scopes).await?;
        let lifetime = self
            .timing
            .lifetime
            .unwrap_or_else(|| Duration::from_secs(authorization.expires_in));
        let deadline = Instant::now()
            .checked_add(lifetime)
            .ok_or_else(lifetime_out_of_range)?;
        let expires_at = SystemTime::now()
            .checked_add(lifetime)
            .ok_or_else(lifetime_out_of_range)?;
        self.pending = Some(PendingDevice {
            code: authorization.device_code,
            deadline,
        });
        let poll_interval = self.timing.poll_interval.unwrap_or_else(|| {
            Duration::from_secs(authorization.interval.max(MIN_POLL_INTERVAL_SECS))
        });
        self.poll_interval.set(poll_interval);
        info!(
            scopes = self.scopes.len(),
            expires_in_secs = authorization.expires_in,
            poll_interval_secs = poll_interval.as_secs(),
            "twitch device authorization started"
        );
        Ok(DeviceCodeInfo {
            user_code: authorization.user_code,
            verification_uri: authorization.verification_uri,
            expires_at,
            poll_cadence: self.poll_interval.follow(),
        })
    }

    pub async fn wait_for_authorization(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<TwitchAuthBundle, PlatformError> {
        let PendingDevice {
            code: device_code,
            deadline,
        } = self.pending.clone().ok_or_else(|| PlatformError::Auth {
            reason: "wait_for_authorization called before start".into(),
        })?;

        let mut next_wait = self.poll_interval.current();
        let grant = loop {
            let remaining = time_left(deadline)?;
            tokio::select! {
                biased;
                () = cancel.cancelled() => {
                    return Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled));
                }
                () = tokio::time::sleep(next_wait.min(remaining)) => {}
            }
            next_wait = self.poll_interval.current();
            match self.oauth.poll_device_token(&device_code, &cancel).await? {
                DevicePoll::Pending => {
                    trace!("twitch device authorization still pending");
                }
                DevicePoll::SlowDown => {
                    next_wait += self.timing.slow_down_increment;
                    self.poll_interval.set(next_wait);
                    debug!(
                        poll_interval_secs = next_wait.as_secs(),
                        "twitch asked us to slow the device-code polling"
                    );
                }
                DevicePoll::Throttled { wait } => {
                    next_wait = wait.max(next_wait);
                    debug!(
                        wait_secs = next_wait.as_secs(),
                        "twitch device-code polling throttled; waiting before the next poll"
                    );
                }
                DevicePoll::Granted(grant) => break grant,
            }
        };

        info!("twitch device authorization granted; validating token");
        self.finish(grant, &cancel).await
    }

    async fn finish(
        &self,
        grant: TokenGrant,
        cancel: &CancellationToken,
    ) -> Result<TwitchAuthBundle, PlatformError> {
        let access_token = grant.access_token;
        let validated = self
            .oauth
            .validate(&access_token, cancel)
            .await
            .map_err(|e| step_failed("token validate", e))?;
        if validated.client_id != self.oauth.client_id() {
            return Err(PlatformError::Auth {
                reason: "token client_id does not match configured client_id".into(),
            });
        }

        let user_info = self
            .fetch_user_info(&access_token, &validated, cancel)
            .await?;
        let expires_at = grant
            .expires_in
            .filter(|secs| *secs > 0)
            .or(Some(validated.expires_in).filter(|secs| *secs > 0))
            .and_then(|secs| SystemTime::now().checked_add(Duration::from_secs(secs)));

        Ok(TwitchAuthBundle {
            access_token,
            refresh_token: grant.refresh_token,
            user_info,
            expires_at,
        })
    }

    async fn fetch_user_info(
        &self,
        access_token: &OAuthToken,
        validated: &ValidatedToken,
        cancel: &CancellationToken,
    ) -> Result<UserInfo, PlatformError> {
        let request = GatewayRequest::get(HELIX_USERS_PATH)
            .label(HELIX_USERS_PATH)
            .header(CLIENT_ID_HEADER, self.oauth.client_id())
            .bearer(Secret::new(access_token.expose()))
            .query("id", validated.user_id.as_str())
            .cancel_on(cancel.clone());
        let response = self
            .helix
            .send(request)
            .await
            .map_err(|failure| step_failed("helix get_user", oauth_error(failure)))?;
        let users: HelixUsers = decode(&response).map_err(|e| step_failed("helix get_user", e))?;
        let user = users
            .data
            .into_iter()
            .next()
            .ok_or_else(|| PlatformError::Auth {
                reason: "helix returned empty user list".into(),
            })?;
        Ok(UserInfo {
            id: user.id,
            login: user.login,
        })
    }
}

fn time_left(deadline: Instant) -> Result<Duration, PlatformError> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
        .ok_or(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Expired))
}

fn lifetime_out_of_range() -> PlatformError {
    PlatformError::MalformedResponse {
        reason: DEVICE_LIFETIME_OUT_OF_RANGE_REASON.into(),
    }
}

fn step_failed(step: &str, error: PlatformError) -> PlatformError {
    match error {
        PlatformError::Auth { .. } | PlatformError::DeviceAuthEnded(_) => error,
        other => PlatformError::Auth {
            reason: format!("{step} failed: {other}"),
        },
    }
}

pub const TWITCH_CLIENT_ID_ENV: &str = "FORGE_TWITCH_CLIENT_ID";

pub fn client_id() -> Option<String> {
    let runtime = std::env::var(TWITCH_CLIENT_ID_ENV).ok();
    resolve_client_id(runtime.as_deref(), option_env!("FORGE_TWITCH_CLIENT_ID"))
}

fn resolve_client_id(
    runtime_env: Option<&str>,
    compile_env: Option<&'static str>,
) -> Option<String> {
    runtime_env
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| compile_env.filter(|s| !s.is_empty()).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_events::EventPublisher;
    use tokio::sync::Notify;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::test_support::bot_account::RecordingBus;
    use crate::test_support::{endpoints_with, helix_gateway_at, oauth_client_at};

    const CLIENT: &str = "test_client";
    const ACCESS: &str = "ACCESS_SENTINEL_r7";
    const USER_ID: &str = "4242";
    const HOLD: Duration = Duration::from_secs(60);
    const QUICK_POLL: Duration = Duration::from_millis(5);

    fn flow_at(server: &MockServer) -> TwitchAuthFlow {
        TwitchAuthFlow::new(
            oauth_client_at(&server.uri(), CLIENT),
            helix_gateway_at(&server.uri()),
            TwitchAuthFlowConfig::default(),
        )
    }

    fn armed(mut flow: TwitchAuthFlow) -> TwitchAuthFlow {
        flow.pending = Some(PendingDevice {
            code: Secret::new("DEV123"),
            deadline: tokio::time::Instant::now() + Duration::from_secs(3600),
        });
        flow.poll_interval.set(QUICK_POLL);
        flow
    }

    fn grant(expires_in: Option<u64>) -> TokenGrant {
        TokenGrant {
            access_token: OAuthToken::new(ACCESS),
            refresh_token: Some(OAuthToken::new("REFRESH")),
            expires_in,
        }
    }

    fn validate_body(client_id: &str, expires_in: Option<u64>) -> serde_json::Value {
        let mut body = serde_json::json!({
            "client_id": client_id,
            "login": "streamer",
            "user_id": USER_ID,
            "scopes": [],
        });
        if let Some(secs) = expires_in {
            body["expires_in"] = secs.into();
        }
        body
    }

    fn users_body() -> serde_json::Value {
        serde_json::json!({ "data": [{
            "id": USER_ID,
            "login": "streamer",
            "display_name": "Streamer",
            "broadcaster_type": "partner",
        }]})
    }

    async fn mount(server: &MockServer, route: &str, response: impl Respond + 'static) {
        Mock::given(path(route))
            .respond_with(response)
            .mount(server)
            .await;
    }

    async fn mount_device(server: &MockServer, expires_in: u64, interval: u64) {
        mount(
            server,
            "/device",
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                "device_code": "DEV123",
                "user_code": "WXYZ-1234",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": expires_in,
                "interval": interval,
            })),
        )
        .await;
    }

    async fn sign_in_server(validate: ResponseTemplate, users: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        mount(&server, "/validate", validate).await;
        mount(&server, HELIX_USERS_PATH, users).await;
        server
    }

    async fn finish_against(
        server: &MockServer,
        grant: TokenGrant,
    ) -> Result<TwitchAuthBundle, PlatformError> {
        flow_at(server)
            .finish(grant, &CancellationToken::new())
            .await
    }

    async fn first_body(server: &MockServer) -> String {
        let reqs = server.received_requests().await.unwrap();
        String::from_utf8_lossy(&reqs[0].body).into_owned()
    }

    struct HeldAnswer(Arc<Notify>);

    impl Respond for HeldAnswer {
        fn respond(&self, _: &Request) -> ResponseTemplate {
            self.0.notify_one();
            ResponseTemplate::new(reqwest::StatusCode::OK).set_delay(HOLD)
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum InFlight {
        TokenPoll,
        Validate,
        HelixUsers,
    }

    const POLL_INTERVAL: Duration = Duration::from_millis(150);
    const FAST_POLL_INTERVAL: Duration = Duration::from_millis(20);
    const LIFETIME: Duration = Duration::from_secs(3600);
    const HANG_GUARD: Duration = Duration::from_secs(20);
    const NEVER_WITHIN: Duration = Duration::from_millis(400);
    const UNREACHABLE_INCREMENT: Duration = Duration::from_secs(600);
    const ADVERTISED_LIFETIME_SECS: u64 = 3600;
    const ADVERTISED_INTERVAL_SECS: u64 = 5;

    struct AnsweredPolls(Arc<Notify>);

    impl forge_net::FailureObserver for AnsweredPolls {
        fn on_failure(&self, _: &forge_net::GatewayFailure, _: forge_net::FailureContext) {
            self.0.notify_one();
        }
    }

    struct RecordedPolls {
        queued: std::sync::Mutex<std::collections::VecDeque<ResponseTemplate>>,
        then: ResponseTemplate,
        arrivals: tokio::sync::mpsc::UnboundedSender<std::time::Instant>,
    }

    impl Respond for RecordedPolls {
        fn respond(&self, _: &Request) -> ResponseTemplate {
            self.arrivals.send(std::time::Instant::now()).ok();
            self.queued
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| self.then.clone())
        }
    }

    fn poll_answer(message: &str) -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST)
            .set_body_json(serde_json::json!({ "message": message }))
    }

    fn throttled(retry_after_secs: u64) -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
            .insert_header("Retry-After", retry_after_secs.to_string())
    }

    fn timing(poll_interval: Duration, lifetime: Duration) -> DeviceTiming {
        DeviceTiming {
            poll_interval: Some(poll_interval),
            lifetime: Some(lifetime),
            ..DeviceTiming::default()
        }
    }

    struct PollRig {
        _server: MockServer,
        limiter: Arc<forge_net::test_support::RecordingRateLimiter>,
        answered: Arc<Notify>,
        arrivals: tokio::sync::mpsc::UnboundedReceiver<std::time::Instant>,
        started: std::time::Instant,
        cancel: CancellationToken,
        cadence: PollCadence,
        waiting: tokio::task::JoinHandle<Result<TwitchAuthBundle, PlatformError>>,
    }

    impl PollRig {
        async fn start(
            answers: Vec<ResponseTemplate>,
            then: ResponseTemplate,
            limiter: forge_net::test_support::RecordingRateLimiter,
            timing: DeviceTiming,
        ) -> Self {
            let server = MockServer::start().await;
            mount_device(&server, ADVERTISED_LIFETIME_SECS, ADVERTISED_INTERVAL_SECS).await;
            let (arrivals_tx, arrivals) = tokio::sync::mpsc::unbounded_channel();
            mount(
                &server,
                "/token",
                RecordedPolls {
                    queued: std::sync::Mutex::new(answers.into()),
                    then,
                    arrivals: arrivals_tx,
                },
            )
            .await;
            let limiter = Arc::new(limiter);
            let answered = Arc::new(Notify::new());
            let gateway = Gateway::new(
                &server.uri(),
                Arc::clone(&limiter) as Arc<dyn forge_net::RateLimiter>,
                crate::oauth_client::TWITCH_OAUTH_GATEWAY_PROFILE,
                Some(Arc::new(AnsweredPolls(Arc::clone(&answered)))),
            )
            .unwrap();
            let mut flow = TwitchAuthFlow::new(
                TwitchOAuthClient::new(gateway, CLIENT.to_owned()),
                crate::test_support::unreachable_helix_gateway(),
                TwitchAuthFlowConfig {
                    timing,
                    ..TwitchAuthFlowConfig::default()
                },
            );
            let started = std::time::Instant::now();
            let cadence = flow.start().await.unwrap().poll_cadence;
            let cancel = CancellationToken::new();
            let waiting = tokio::spawn({
                let cancel = cancel.clone();
                async move { flow.wait_for_authorization(cancel).await }
            });
            Self {
                _server: server,
                limiter,
                answered,
                arrivals,
                started,
                cancel,
                cadence,
                waiting,
            }
        }

        async fn next_poll(&mut self) -> std::time::Instant {
            tokio::time::timeout(HANG_GUARD, self.arrivals.recv())
                .await
                .expect("the next poll never reached the token endpoint")
                .expect("the token endpoint must stay up")
        }

        async fn no_poll_arrives_for(&mut self, window: Duration) -> bool {
            tokio::time::timeout(window, self.arrivals.recv())
                .await
                .is_err()
        }

        async fn ended(&mut self) -> DeviceAuthEnd {
            let ended = tokio::time::timeout(HANG_GUARD, &mut self.waiting)
                .await
                .expect("the wait must end on its own")
                .unwrap();
            let Err(PlatformError::DeviceAuthEnded(end)) = ended else {
                panic!("the wait must end as a device auth end");
            };
            end
        }

        async fn cancelled(self) -> DeviceAuthEnd {
            self.cancel.cancel();
            let ended = tokio::time::timeout(HANG_GUARD, self.waiting)
                .await
                .expect("a cancelled wait must end promptly")
                .unwrap();
            let Err(PlatformError::DeviceAuthEnded(end)) = ended else {
                panic!("a cancelled wait must end as a device auth end");
            };
            end
        }
    }

    mod device_start {
        use super::*;

        #[tokio::test]
        async fn parses_device_code_response() {
            let server = MockServer::start().await;
            mount_device(&server, 1800, 5).await;

            let info = flow_at(&server).start().await.unwrap();

            let remaining = info.expires_at.duration_since(SystemTime::now()).unwrap();
            assert_eq!(
                (
                    info.user_code.as_str(),
                    info.verification_uri.as_str(),
                    remaining > Duration::from_secs(1700) && remaining <= Duration::from_secs(1800),
                ),
                ("WXYZ-1234", "https://www.twitch.tv/activate", true)
            );
        }

        #[rstest::rstest]
        #[case::client_id("client_id=test_client")]
        #[case::scopes("scopes=")]
        #[tokio::test]
        async fn posts_form_field(#[case] field: &str) {
            let server = MockServer::start().await;
            mount_device(&server, 1800, 5).await;

            flow_at(&server).start().await.unwrap();

            let body = first_body(&server).await;
            assert!(body.contains(field), "{body}");
        }

        #[rstest::rstest]
        #[case::advertised(7, Duration::from_secs(7))]
        #[case::zero_clamped_to_minimum(0, Duration::from_secs(MIN_POLL_INTERVAL_SECS))]
        #[tokio::test]
        async fn paces_polls_at_advertised_interval(
            #[case] advertised_secs: u64,
            #[case] expected: Duration,
        ) {
            let server = MockServer::start().await;
            mount_device(&server, 1800, advertised_secs).await;

            let info = flow_at(&server).start().await.unwrap();

            assert_eq!(info.poll_cadence.current(), expected);
        }

        #[tokio::test]
        async fn returns_http_error_when_device_endpoint_rejects() {
            let server = MockServer::start().await;
            mount(
                &server,
                "/device",
                ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST)
                    .set_body_string("bad client"),
            )
            .await;

            let err = flow_at(&server).start().await.unwrap_err();

            assert!(matches!(err, PlatformError::Http { status: 400, .. }));
        }

        #[tokio::test]
        async fn rejects_lifetime_past_clock_range() {
            let server = MockServer::start().await;
            mount_device(&server, u64::MAX, 5).await;
            let mut flow = flow_at(&server);

            let Err(PlatformError::MalformedResponse { reason }) = flow.start().await else {
                panic!("an out-of-range device lifetime must be a malformed response");
            };

            assert_eq!(reason, DEVICE_LIFETIME_OUT_OF_RANGE_REASON);
            assert!(flow.pending.is_none());
        }
    }

    mod wait {
        use super::*;

        #[tokio::test]
        async fn reports_auth_error_before_start() {
            let mut flow = TwitchAuthFlow::new(
                crate::test_support::unreachable_oauth_client(CLIENT),
                crate::test_support::unreachable_helix_gateway(),
                TwitchAuthFlowConfig::default(),
            );

            let err = flow
                .wait_for_authorization(CancellationToken::new())
                .await
                .unwrap_err();

            assert!(matches!(err, PlatformError::Auth { .. }));
        }

        #[tokio::test]
        async fn ends_cancelled_without_polling_when_cancelled_before_first_poll() {
            let server = MockServer::start().await;
            mount_device(&server, 3600, 5).await;
            mount(
                &server,
                "/token",
                ResponseTemplate::new(reqwest::StatusCode::OK),
            )
            .await;
            let mut flow = flow_at(&server);
            flow.start().await.unwrap();

            let cancel = CancellationToken::new();
            cancel.cancel();
            let err = flow.wait_for_authorization(cancel).await.unwrap_err();

            assert!(
                matches!(
                    err,
                    PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled)
                ),
                "{err:?}"
            );
            let polled = server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .any(|request| request.url.path() == "/token");
            assert!(!polled, "cancellation must abort before any token poll");
        }

        #[tokio::test]
        async fn polls_again_after_authorization_pending() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST)
                        .set_body_json(serde_json::json!({ "message": "authorization_pending" })),
                )
                .up_to_n_times(1)
                .mount(&server)
                .await;
            mount(
                &server,
                "/token",
                ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST)
                    .set_body_json(serde_json::json!({ "message": "access_denied" })),
            )
            .await;
            let mut flow = armed(flow_at(&server));

            let err = flow
                .wait_for_authorization(CancellationToken::new())
                .await
                .unwrap_err();

            assert!(
                matches!(err, PlatformError::DeviceAuthEnded(DeviceAuthEnd::Denied)),
                "{err:?}"
            );
            assert_eq!(
                server.received_requests().await.unwrap().len(),
                2,
                "loop must poll again after authorization_pending",
            );
        }

        #[tokio::test]
        async fn ends_expired_without_polling_when_code_already_expired() {
            let server = MockServer::start().await;
            mount(&server, "/token", poll_answer("authorization_pending")).await;
            let mut flow = armed(flow_at(&server));
            flow.pending.as_mut().unwrap().deadline = tokio::time::Instant::now();

            let outcome = flow.wait_for_authorization(CancellationToken::new()).await;

            assert!(
                matches!(
                    outcome,
                    Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Expired))
                ),
                "{:?}",
                outcome.as_ref().err()
            );
            assert!(server.received_requests().await.unwrap().is_empty());
        }
    }

    mod finish {
        use super::*;

        fn ok_validate() -> ResponseTemplate {
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(validate_body(CLIENT, None))
        }

        fn ok_users() -> ResponseTemplate {
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(users_body())
        }

        async fn failure_reason(validate: ResponseTemplate, users: ResponseTemplate) -> String {
            let server = sign_in_server(validate, users).await;
            let Err(PlatformError::Auth { reason }) = finish_against(&server, grant(None)).await
            else {
                panic!("finishing must fail with an Auth error");
            };
            reason
        }

        #[rstest::rstest]
        #[case::validate_unauthorized(
    ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED).set_body_string("invalid access token"),
    ok_users(),
    "token validate failed: HTTP 401"
)]
        #[case::validate_malformed(
    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("not json"),
    ok_users(),
    "token validate failed: malformed response"
)]
        #[case::client_id_mismatch(
    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(validate_body("other_client", None)),
    ok_users(),
    "token client_id does not match configured client_id"
)]
        #[case::users_server_error(
            ok_validate(),
            ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR),
            "helix get_user failed: HTTP 500"
        )]
        #[case::users_malformed(
    ok_validate(),
    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("not json"),
    "helix get_user failed: malformed response"
)]
        #[case::users_empty(
    ok_validate(),
    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({ "data": [] })),
    "helix returned empty user list"
)]
        #[tokio::test]
        async fn failure_reason_names_failed_step(
            #[case] validate: ResponseTemplate,
            #[case] users: ResponseTemplate,
            #[case] expected: &str,
        ) {
            let reason = failure_reason(validate, users).await;

            assert!(reason.starts_with(expected), "got {reason}");
        }

        #[rstest::rstest]
        #[case::validate_echo(
    ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED).set_body_string(format!("OAuth {ACCESS} invalid")),
    ok_users()
)]
        #[case::users_echo(
    ok_validate(),
    ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR).set_body_string(format!("Bearer {ACCESS} rejected"))
)]
        #[tokio::test]
        async fn failure_reason_omits_access_token(
            #[case] validate: ResponseTemplate,
            #[case] users: ResponseTemplate,
        ) {
            let reason = failure_reason(validate, users).await;

            assert!(!reason.contains(ACCESS), "token leaked into {reason}");
        }

        const GRANT_SECS: u64 = 3600;
        const VALIDATE_SECS: u64 = 7200;

        #[rstest::rstest]
        #[case::grant_lifetime_wins(Some(GRANT_SECS), Some(VALIDATE_SECS), Some(GRANT_SECS))]
        #[case::zero_grant_uses_validated(Some(0), Some(VALIDATE_SECS), Some(VALIDATE_SECS))]
        #[case::missing_grant_uses_validated(None, Some(VALIDATE_SECS), Some(VALIDATE_SECS))]
        #[case::both_zero_unknown(Some(0), Some(0), None)]
        #[case::both_missing_unknown(None, None, None)]
        #[tokio::test]
        async fn expiry_prefers_grant_lifetime_over_validated_one(
            #[case] granted: Option<u64>,
            #[case] validated: Option<u64>,
            #[case] expected: Option<u64>,
        ) {
            let server = sign_in_server(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(validate_body(CLIENT, validated)),
                ok_users(),
            )
            .await;
            let before = SystemTime::now();

            let bundle = finish_against(&server, grant(granted)).await.unwrap();

            let lifetime = bundle
                .expires_at
                .map(|at| at.duration_since(before).unwrap().as_secs());
            assert!(
                match (lifetime, expected) {
                    (Some(got), Some(want)) => got == want || got == want + 1,
                    (None, None) => true,
                    _ => false,
                },
                "lifetime {lifetime:?}, want {expected:?}"
            );
        }

        #[tokio::test]
        async fn identifies_validated_user_through_helix_users() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/validate"))
                .and(header("Authorization", format!("OAuth {ACCESS}")))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(validate_body(CLIENT, None)),
                )
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path(HELIX_USERS_PATH))
                .and(query_param("id", USER_ID))
                .and(header("Client-Id", CLIENT))
                .and(header("Authorization", format!("Bearer {ACCESS}")))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(users_body()),
                )
                .mount(&server)
                .await;

            let bundle = finish_against(&server, grant(None)).await.unwrap();

            assert_eq!(
                (
                    bundle.user_info.id.as_str(),
                    bundle.user_info.login.as_str(),
                ),
                (USER_ID, "streamer")
            );
        }
    }

    mod cancel {
        use super::*;

        #[rstest::rstest]
        #[case::token_poll(InFlight::TokenPoll)]
        #[case::validate(InFlight::Validate)]
        #[case::helix_users(InFlight::HelixUsers)]
        #[tokio::test]
        async fn aborts_in_flight_call_without_publishing_failure(#[case] stage: InFlight) {
            let server = MockServer::start().await;
            let reached = Arc::new(Notify::new());
            let held = || HeldAnswer(Arc::clone(&reached));
            let token =
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                    "access_token": ACCESS,
                    "expires_in": 3600,
                }));
            let validate = ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(validate_body(CLIENT, None));
            match stage {
                InFlight::TokenPoll => mount(&server, "/token", held()).await,
                InFlight::Validate => {
                    mount(&server, "/token", token).await;
                    mount(&server, "/validate", held()).await;
                }
                InFlight::HelixUsers => {
                    mount(&server, "/token", token).await;
                    mount(&server, "/validate", validate).await;
                    mount(&server, HELIX_USERS_PATH, held()).await;
                }
            }
            let bus = Arc::new(RecordingBus::default());
            let helix = crate::helix_gateway::helix_gateway(
                &endpoints_with(&[(crate::endpoint_surfaces::TWITCH_API, server.uri().as_str())]),
                Arc::new(forge_net::TokenBucketRateLimiter::new(
                    crate::config::HELIX_BUDGET_CAPACITY,
                    crate::config::HELIX_BUDGET_WINDOW,
                )),
                Arc::clone(&bus) as Arc<dyn EventPublisher>,
            )
            .unwrap();
            let mut flow = armed(TwitchAuthFlow::new(
                oauth_client_at(&server.uri(), CLIENT),
                helix,
                TwitchAuthFlowConfig::default(),
            ));
            let cancel = CancellationToken::new();

            let (outcome, ()) = tokio::join!(flow.wait_for_authorization(cancel.clone()), async {
                reached.notified().await;
                cancel.cancel();
            });

            assert_eq!(
                (
                    matches!(
                        outcome,
                        Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled))
                    ),
                    bus.of_kind("request.fail").len(),
                ),
                (true, 0),
                "{:?}",
                outcome.as_ref().err()
            );
        }

        #[tokio::test]
        async fn ends_wait_without_poll_during_throttle_pause() {
            let mut rig = PollRig::start(
                Vec::new(),
                throttled(LIFETIME.as_secs()),
                forge_net::test_support::RecordingRateLimiter::granting(),
                timing(FAST_POLL_INTERVAL, LIFETIME),
            )
            .await;
            rig.next_poll().await;
            rig.answered.notified().await;
            let limiter = Arc::clone(&rig.limiter);

            let end = rig.cancelled().await;

            assert_eq!(end, DeviceAuthEnd::Cancelled);
            assert_eq!(
                limiter.acquire_count(),
                2,
                "the device request and one poll"
            );
        }
    }

    mod poll_cadence {
        use super::*;

        #[tokio::test]
        async fn throttled_poll_waits_longer_of_retry_hint_and_interval() {
            const HINT: Duration = Duration::from_secs(1);
            let mut rig = PollRig::start(
                vec![throttled(HINT.as_secs()), throttled(0)],
                poll_answer("authorization_pending"),
                forge_net::test_support::RecordingRateLimiter::granting(),
                timing(POLL_INTERVAL, LIFETIME),
            )
            .await;

            let first = rig.next_poll().await;
            let after_longer_hint = rig.next_poll().await;
            let after_shorter_hint = rig.next_poll().await;

            assert_eq!(
                (
                    first.duration_since(rig.started) >= POLL_INTERVAL,
                    after_longer_hint.duration_since(first) >= HINT,
                    after_shorter_hint.duration_since(after_longer_hint) >= POLL_INTERVAL,
                ),
                (true, true, true)
            );
            assert_eq!(rig.cancelled().await, DeviceAuthEnd::Cancelled);
        }

        #[tokio::test]
        async fn only_slow_down_raises_interval() {
            let mut rig = PollRig::start(
                vec![throttled(0), poll_answer("authorization_pending")],
                poll_answer("slow_down"),
                forge_net::test_support::RecordingRateLimiter::granting(),
                DeviceTiming {
                    slow_down_increment: UNREACHABLE_INCREMENT,
                    ..timing(FAST_POLL_INTERVAL, LIFETIME)
                },
            )
            .await;

            for _ in 0..3 {
                rig.next_poll().await;
            }

            assert!(
                rig.no_poll_arrives_for(NEVER_WITHIN).await,
                "a slow_down answer must lengthen the pause before the next poll"
            );
            assert_eq!(
                rig.cadence.current(),
                FAST_POLL_INTERVAL + UNREACHABLE_INCREMENT,
                "the sign-in card reads the interval slow_down raised"
            );
            assert_eq!(rig.cancelled().await, DeviceAuthEnd::Cancelled);
        }

        #[tokio::test]
        async fn exhausted_local_budget_delays_poll_by_one_interval() {
            use forge_net::RateLimitOutcome::{Exhausted, Granted};
            let mut rig = PollRig::start(
                Vec::new(),
                poll_answer("authorization_pending"),
                forge_net::test_support::RecordingRateLimiter::granting().with_script([
                    Ok(Granted),
                    Ok(Exhausted),
                    Ok(Exhausted),
                ]),
                timing(POLL_INTERVAL, LIFETIME),
            )
            .await;

            let reached_twitch = rig.next_poll().await;

            assert!(
                reached_twitch.duration_since(rig.started) >= POLL_INTERVAL * 3,
                "a poll without budget left must not reach Twitch"
            );
            assert_eq!(rig.cancelled().await, DeviceAuthEnd::Cancelled);
        }

        #[tokio::test]
        async fn throttle_past_expiry_polls_once_at_deadline_then_expires() {
            const SHORT_LIFETIME: Duration = Duration::from_secs(6);
            let mut rig = PollRig::start(
                Vec::new(),
                throttled(2 * LIFETIME.as_secs()),
                forge_net::test_support::RecordingRateLimiter::granting(),
                timing(FAST_POLL_INTERVAL, SHORT_LIFETIME),
            )
            .await;
            rig.next_poll().await;

            let at_deadline = rig.next_poll().await;
            let started = rig.started;
            let limiter = Arc::clone(&rig.limiter);

            assert!(
                at_deadline.duration_since(started) >= SHORT_LIFETIME,
                "the pause must be cut at the code's expiry"
            );
            assert_eq!(rig.ended().await, DeviceAuthEnd::Expired);
            assert_eq!(
                limiter.acquire_count(),
                3,
                "one device request, the first poll and the poll at the deadline; none after it"
            );
        }

        #[tokio::test]
        async fn device_code_expires_after_final_poll_at_lifetime() {
            const SHORT_LIFETIME: Duration = Duration::from_secs(3);
            let mut rig = PollRig::start(
                Vec::new(),
                poll_answer("authorization_pending"),
                forge_net::test_support::RecordingRateLimiter::granting(),
                timing(POLL_INTERVAL, SHORT_LIFETIME),
            )
            .await;
            let started = rig.started;

            let end = rig.ended().await;

            let mut last = None;
            while let Ok(arrival) = rig.arrivals.try_recv() {
                last = Some(arrival);
            }
            assert!(
                last.is_some_and(|at| at.duration_since(started) >= SHORT_LIFETIME),
                "the last poll must land at the lifetime, not before it"
            );
            assert_eq!(end, DeviceAuthEnd::Expired);
        }
    }

    mod auth_bundle {
        use super::*;

        #[test]
        fn debug_omits_tokens() {
            let bundle = TwitchAuthBundle {
                access_token: OAuthToken::new("bundle-access-sentinel"),
                refresh_token: Some(OAuthToken::new("bundle-refresh-sentinel")),
                user_info: UserInfo {
                    id: USER_ID.to_owned(),
                    login: "streamer".to_owned(),
                },
                expires_at: None,
            };

            let rendered = format!("{bundle:?} {bundle:#?}");

            for secret in ["bundle-access-sentinel", "bundle-refresh-sentinel"] {
                assert!(!rendered.contains(secret), "leaked: {rendered}");
            }
        }
    }

    mod resolve_client_id {
        use super::*;

        #[rstest::rstest]
        #[case::runtime_wins(Some("runtime_id"), Some("compile_id"), Some("runtime_id"))]
        #[case::compile_only(None, Some("compile_id"), Some("compile_id"))]
        #[case::empty_runtime_uses_compile(Some(""), Some("compile_id"), Some("compile_id"))]
        #[case::empty_compile_is_none(None, Some(""), None)]
        #[case::neither_is_none(None, None, None)]
        fn prefers_runtime_over_compiled_ignoring_empties(
            #[case] runtime: Option<&str>,
            #[case] compile: Option<&'static str>,
            #[case] expected: Option<&str>,
        ) {
            assert_eq!(
                resolve_client_id(runtime, compile),
                expected.map(str::to_owned)
            );
        }
    }
}
