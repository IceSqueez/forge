use crate::endpoint_surfaces::TWITCH_OAUTH;
use std::sync::Arc;
use std::time::Duration;

use forge_net::{
    CallClass, FormBody, Gateway, GatewayBuildError, GatewayFailure, GatewayProfile,
    GatewayRequest, GatewayResponse, RateLimiter, ThrottleHintFamily,
};
use forge_platform_core::{DeviceAuthEnd, PlatformEndpoints, PlatformError, reauth_required};
use forge_types::OAuthToken;
use forge_types::Secret;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;

use crate::vocabulary::PLATFORM_ID;
use forge_net::status::BAD_REQUEST;

const DEVICE_PATH: &str = "/device";
const TOKEN_PATH: &str = "/token";
const VALIDATE_PATH: &str = "/validate";
const REVOKE_PATH: &str = "/revoke";
const VALIDATE_SCHEME: &str = "OAuth";

const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
const REFRESH_GRANT_TYPE: &str = "refresh_token";

const POLL_PENDING: &str = "authorization_pending";
const POLL_SLOW_DOWN: &str = "slow_down";
const POLL_EXPIRED_TOKEN: &str = "expired_token";
const POLL_INVALID_DEVICE_CODE: &str = "invalid device code";
const POLL_ACCESS_DENIED: &str = "access_denied";

const NO_RETRY_AFTER_WAIT: Duration = Duration::from_secs(5);

pub const TWITCH_OAUTH_BUDGET_CAPACITY: u32 = 120;
pub const TWITCH_OAUTH_BUDGET_WINDOW: Duration = Duration::from_secs(60);

pub(crate) const TWITCH_OAUTH_GATEWAY_PROFILE: GatewayProfile = GatewayProfile::platform_api(
    CallClass::OAuth,
    ThrottleHintFamily::RetryAfter,
    NO_RETRY_AFTER_WAIT,
);

pub fn twitch_oauth_gateway(
    endpoints: &PlatformEndpoints,
    limiter: Arc<dyn RateLimiter>,
) -> Result<Gateway, GatewayBuildError> {
    Gateway::new(
        endpoints.base_url(TWITCH_OAUTH),
        limiter,
        TWITCH_OAUTH_GATEWAY_PROFILE,
        None,
    )
}

#[derive(Clone)]
pub struct TwitchOAuthClient {
    gateway: Gateway,
    client_id: String,
}

#[derive(Deserialize)]
pub(crate) struct DeviceAuthorization {
    pub(crate) device_code: Secret,
    pub(crate) user_code: String,
    pub(crate) verification_uri: String,
    pub(crate) expires_in: u64,
    pub(crate) interval: u64,
}

#[derive(Deserialize)]
pub(crate) struct TokenGrant {
    pub(crate) access_token: OAuthToken,
    pub(crate) refresh_token: Option<OAuthToken>,
    pub(crate) expires_in: Option<u64>,
}

pub(crate) enum DevicePoll {
    Pending,
    SlowDown,
    Throttled { wait: Duration },
    Granted(TokenGrant),
}

#[derive(Deserialize)]
pub(crate) struct ValidatedToken {
    pub(crate) client_id: String,
    pub(crate) user_id: String,
    #[serde(default)]
    pub(crate) scopes: Vec<String>,
    #[serde(default)]
    pub(crate) expires_in: u64,
}

#[derive(Deserialize)]
struct OAuthErrorBody {
    message: String,
}

impl TwitchOAuthClient {
    pub fn new(gateway: Gateway, client_id: String) -> Self {
        Self { gateway, client_id }
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub(crate) async fn request_device_code(
        &self,
        scopes: &[&str],
    ) -> Result<DeviceAuthorization, PlatformError> {
        let form = FormBody::new()
            .field("client_id", self.client_id.as_str())
            .field("scopes", scopes.join(" "));
        let request = GatewayRequest::post(DEVICE_PATH)
            .label(DEVICE_PATH)
            .body(form);
        let response = self.gateway.send(request).await.map_err(oauth_error)?;
        decode(&response)
    }

    pub(crate) async fn poll_device_token(
        &self,
        device_code: &Secret,
        cancel: &CancellationToken,
    ) -> Result<DevicePoll, PlatformError> {
        let form = FormBody::new()
            .field("client_id", self.client_id.as_str())
            .secret_field("device_code", device_code.clone())
            .field("grant_type", DEVICE_GRANT_TYPE);
        let request = GatewayRequest::post(TOKEN_PATH)
            .label(TOKEN_PATH)
            .body(form)
            .cancel_on(cancel.clone());
        let failure = match self.gateway.send(request).await {
            Ok(response) => return decode(&response).map(DevicePoll::Granted),
            Err(GatewayFailure::RateLimited { retry_after, .. }) => {
                return Ok(DevicePoll::Throttled { wait: retry_after });
            }
            Err(GatewayFailure::BudgetExhausted { .. }) => {
                return Ok(DevicePoll::Throttled {
                    wait: Duration::ZERO,
                });
            }
            Err(failure) => failure,
        };
        match error_message(&failure).as_deref() {
            Some(POLL_PENDING) => Ok(DevicePoll::Pending),
            Some(POLL_SLOW_DOWN) => Ok(DevicePoll::SlowDown),
            Some(POLL_EXPIRED_TOKEN | POLL_INVALID_DEVICE_CODE) => {
                Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Expired))
            }
            Some(POLL_ACCESS_DENIED) => Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Denied)),
            _ => Err(oauth_error(failure)),
        }
    }

    pub(crate) async fn refresh(
        &self,
        refresh_token: &OAuthToken,
    ) -> Result<TokenGrant, PlatformError> {
        let form = FormBody::new()
            .field("grant_type", REFRESH_GRANT_TYPE)
            .secret_field("refresh_token", Secret::new(refresh_token.expose()))
            .field("client_id", self.client_id.as_str());
        let request = GatewayRequest::post(TOKEN_PATH)
            .label(TOKEN_PATH)
            .body(form);
        match self.gateway.send(request).await {
            Ok(response) => decode(&response),
            Err(GatewayFailure::Unauthorized { .. }) => Err(reauth_required(PLATFORM_ID)),
            Err(GatewayFailure::ClientRejected { status, .. }) if status == BAD_REQUEST => {
                Err(reauth_required(PLATFORM_ID))
            }
            Err(failure) => Err(oauth_error(failure)),
        }
    }

    pub(crate) async fn validate(
        &self,
        access_token: &OAuthToken,
        cancel: &CancellationToken,
    ) -> Result<ValidatedToken, PlatformError> {
        let request = GatewayRequest::get(VALIDATE_PATH)
            .label(VALIDATE_PATH)
            .authorization(VALIDATE_SCHEME, Secret::new(access_token.expose()))
            .cancel_on(cancel.clone());
        let response = self.gateway.send(request).await.map_err(oauth_error)?;
        decode(&response)
    }

    pub(crate) async fn revoke(&self, token: &OAuthToken) -> Result<(), PlatformError> {
        let form = FormBody::new()
            .field("client_id", self.client_id.as_str())
            .secret_field("token", Secret::new(token.expose()));
        let request = GatewayRequest::post(REVOKE_PATH)
            .label(REVOKE_PATH)
            .body(form);
        self.gateway
            .send(request)
            .await
            .map(drop)
            .map_err(oauth_error)
    }
}

impl TwitchOAuthClient {
    pub(crate) async fn revoke_until_dead(&self, token: &OAuthToken) -> Result<(), PlatformError> {
        match self.revoke(token).await {
            Err(PlatformError::Http { status, .. }) if status == BAD_REQUEST => Ok(()),
            outcome => outcome,
        }
    }
}

pub(crate) fn oauth_error(failure: GatewayFailure) -> PlatformError {
    match failure {
        GatewayFailure::Cancelled => PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled),
        GatewayFailure::BudgetExhausted { .. } => PlatformError::RateLimitExhausted,
        GatewayFailure::RateLimited { retry_after, .. } => {
            PlatformError::RateLimited { retry_after }
        }
        other => match other.status() {
            Some(status) => PlatformError::Http {
                status,
                body: other
                    .excerpt()
                    .map(|excerpt| excerpt.as_str().to_owned())
                    .unwrap_or_default(),
            },
            None => PlatformError::Network {
                reason: other.to_string(),
            },
        },
    }
}

pub(crate) fn decode<T: DeserializeOwned>(response: &GatewayResponse) -> Result<T, PlatformError> {
    response
        .json()
        .map_err(|error| PlatformError::MalformedResponse {
            reason: error.to_string(),
        })
}

fn error_message(failure: &GatewayFailure) -> Option<String> {
    let excerpt = failure.excerpt()?;
    serde_json::from_str::<OAuthErrorBody>(excerpt.as_str())
        .ok()
        .map(|body| body.message)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use forge_net::test_support::RecordingRateLimiter;
    use forge_platform_core::PlatformError;
    use forge_types::OAuthToken;
    use forge_types::Secret;
    use tokio_util::sync::CancellationToken;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{DevicePoll, TwitchOAuthClient};
    use crate::TwitchError;
    use crate::test_support::{oauth_client_at, oauth_client_limited_by};

    const CLIENT: &str = "test_client";
    const DEVICE_CODE: &str = "DEVICE_CODE_SENTINEL_x9";
    const REFRESH_TOKEN: &str = "REFRESH_TOKEN_SENTINEL_k4";
    const ACCESS_TOKEN: &str = "ACCESS_TOKEN_SENTINEL_m2";

    async fn answering(route: &str, response: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(path(route))
            .respond_with(response)
            .mount(&server)
            .await;
        server
    }

    fn client_for(server: &MockServer) -> TwitchOAuthClient {
        oauth_client_at(&server.uri(), CLIENT)
    }

    async fn poll(server: &MockServer) -> Result<DevicePoll, PlatformError> {
        client_for(server)
            .poll_device_token(&Secret::new(DEVICE_CODE), &CancellationToken::new())
            .await
    }

    async fn refresh(client: &TwitchOAuthClient) -> Result<super::TokenGrant, PlatformError> {
        client.refresh(&OAuthToken::new(REFRESH_TOKEN)).await
    }

    fn message(status: u16, message: &str) -> ResponseTemplate {
        ResponseTemplate::new(status).set_body_json(serde_json::json!({ "message": message }))
    }

    async fn only_body(server: &MockServer) -> String {
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        String::from_utf8_lossy(&requests[0].body).into_owned()
    }

    #[derive(Clone, Copy)]
    enum Call {
        Poll,
        Refresh,
        Revoke,
        Validate,
    }

    async fn call(server: &MockServer, call: Call) -> Result<(), PlatformError> {
        let client = client_for(server);
        match call {
            Call::Poll => poll(server).await.map(drop),
            Call::Refresh => refresh(&client).await.map(drop),
            Call::Revoke => client.revoke(&OAuthToken::new(ACCESS_TOKEN)).await,
            Call::Validate => client
                .validate(&OAuthToken::new(ACCESS_TOKEN), &CancellationToken::new())
                .await
                .map(drop),
        }
    }

    mod poll_device_token {
        use rstest::rstest;

        use super::*;

        async fn granting_server() -> MockServer {
            answering(
                "/token",
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                    "access_token": "ACCESS_XYZ",
                    "refresh_token": "REFRESH_XYZ",
                    "expires_in": 3600,
                })),
            )
            .await
        }

        #[tokio::test]
        async fn parses_granted_tokens() {
            let server = granting_server().await;

            let Ok(DevicePoll::Granted(grant)) = poll(&server).await else {
                panic!("a 200 token answer must be a grant");
            };

            assert_eq!(
                (
                    grant.access_token.expose(),
                    grant.refresh_token.as_ref().map(OAuthToken::expose)
                ),
                ("ACCESS_XYZ", Some("REFRESH_XYZ"))
            );
        }

        #[tokio::test]
        async fn posts_form_fields() {
            let server = granting_server().await;

            poll(&server).await.unwrap();

            let body = only_body(&server).await;
            let missing: Vec<String> = [
                format!("device_code={DEVICE_CODE}"),
                "client_id=test_client".to_owned(),
                "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code".to_owned(),
            ]
            .into_iter()
            .filter(|field| !body.contains(field.as_str()))
            .collect();
            assert_eq!(missing, Vec::<String>::new(), "{body}");
        }

        #[tokio::test]
        async fn posts_no_scopes() {
            let server = granting_server().await;

            poll(&server).await.unwrap();

            let body = only_body(&server).await;
            assert!(!body.contains("scopes"), "{body}");
        }

        #[rstest]
        #[case::authorization_pending("authorization_pending", |p: &DevicePoll| matches!(p, DevicePoll::Pending))]
        #[case::slow_down("slow_down", |p: &DevicePoll| matches!(p, DevicePoll::SlowDown))]
        #[tokio::test]
        async fn keeps_polling_on_retry_answer(
            #[case] answer: &str,
            #[case] expected: fn(&DevicePoll) -> bool,
        ) {
            let server = answering("/token", message(400, answer)).await;

            let outcome = poll(&server).await.unwrap();

            assert!(expected(&outcome), "{answer} must map to its retry outcome");
        }

        #[rstest]
        #[case::access_denied("access_denied", |e: &TwitchError| matches!(e, TwitchError::BotLoginDenied))]
        #[case::expired_token("expired_token", |e: &TwitchError| matches!(e, TwitchError::BotLoginExpired))]
        #[case::invalid_device_code("invalid device code", |e: &TwitchError| matches!(e, TwitchError::BotLoginExpired))]
        #[tokio::test]
        async fn maps_terminal_answer_to_bot_login_error(
            #[case] answer: &str,
            #[case] expected: fn(&TwitchError) -> bool,
        ) {
            let server = answering("/token", message(400, answer)).await;

            let Err(error) = poll(&server).await else {
                panic!("{answer} must end the poll");
            };
            let mapped = TwitchError::from(error);

            assert!(expected(&mapped), "{answer} mapped to {mapped:?}");
        }

        #[rstest]
        #[case::bad_request(400, "{\"message\":\"unrecognised\"}")]
        #[case::teapot(418, "teapot")]
        #[tokio::test]
        async fn reports_unknown_answer_as_http_status(#[case] status: u16, #[case] body: &str) {
            let server = answering(
                "/token",
                ResponseTemplate::new(status).set_body_string(body),
            )
            .await;

            let outcome = poll(&server).await.err();

            assert!(
                matches!(outcome, Some(PlatformError::Http { status: got, .. }) if got == status),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::remote_retry_after(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS).insert_header("Retry-After", "7"),
            RecordingRateLimiter::granting(),
            Duration::from_secs(7)
        )]
        #[case::local_budget_exhausted(
            ResponseTemplate::new(reqwest::StatusCode::OK),
            RecordingRateLimiter::exhausted(),
            Duration::ZERO
        )]
        #[tokio::test]
        async fn reports_throttle_as_wait(
            #[case] response: ResponseTemplate,
            #[case] limiter: RecordingRateLimiter,
            #[case] expected_wait: Duration,
        ) {
            let server = answering("/token", response).await;
            let client = oauth_client_limited_by(&server.uri(), CLIENT, Arc::new(limiter));

            let outcome = client
                .poll_device_token(&Secret::new(DEVICE_CODE), &CancellationToken::new())
                .await;

            let Ok(DevicePoll::Throttled { wait }) = outcome else {
                panic!("expected a throttled poll for {expected_wait:?}");
            };
            assert_eq!(wait, expected_wait);
        }
    }

    mod refresh {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn posts_form_fields() {
            let server = answering(
                "/token",
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(serde_json::json!({ "access_token": "a" })),
            )
            .await;

            refresh(&client_for(&server)).await.unwrap();

            let body = only_body(&server).await;
            let missing: Vec<String> = [
                "grant_type=refresh_token".to_owned(),
                "client_id=test_client".to_owned(),
                format!("refresh_token={REFRESH_TOKEN}"),
            ]
            .into_iter()
            .filter(|field| !body.contains(field.as_str()))
            .collect();
            assert_eq!(missing, Vec::<String>::new(), "{body}");
        }

        #[tokio::test]
        async fn posts_no_client_secret() {
            let server = answering(
                "/token",
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(serde_json::json!({ "access_token": "a" })),
            )
            .await;

            refresh(&client_for(&server)).await.unwrap();

            let body = only_body(&server).await;
            assert!(!body.contains("client_secret"), "{body}");
        }

        #[rstest]
        #[case::bad_request(
            ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST),
            |e: &PlatformError| matches!(e, PlatformError::ReauthRequired { .. })
        )]
        #[case::unauthorized(
            ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
            |e: &PlatformError| matches!(e, PlatformError::ReauthRequired { .. })
        )]
        #[case::forbidden(
            ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN),
            |e: &PlatformError| matches!(e, PlatformError::Http { status: 403, .. })
        )]
        #[case::unavailable(
            ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE),
            |e: &PlatformError| matches!(e, PlatformError::Http { status: 503, .. })
        )]
        #[case::throttled(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS).insert_header("Retry-After", "7"),
            |e: &PlatformError| matches!(e, PlatformError::RateLimited { retry_after } if *retry_after == Duration::from_secs(7))
        )]
        #[case::malformed_body(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("not json"),
            |e: &PlatformError| matches!(e, PlatformError::MalformedResponse { .. })
        )]
        #[tokio::test]
        async fn maps_failure_to_platform_error(
            #[case] response: ResponseTemplate,
            #[case] expected: fn(&PlatformError) -> bool,
        ) {
            let server = answering("/token", response).await;

            let error = refresh(&client_for(&server)).await.err().unwrap();

            assert!(expected(&error), "unexpected mapping: {error:?}");
        }

        #[tokio::test]
        async fn maps_exhausted_budget_to_rate_limit_exhausted() {
            let server = answering("/token", ResponseTemplate::new(reqwest::StatusCode::OK)).await;
            let client = oauth_client_limited_by(
                &server.uri(),
                CLIENT,
                Arc::new(RecordingRateLimiter::exhausted()),
            );

            let error = refresh(&client).await.err().unwrap();

            assert!(
                matches!(error, PlatformError::RateLimitExhausted),
                "{error:?}"
            );
        }

        #[tokio::test]
        async fn maps_unreachable_host_to_network_error() {
            let client = oauth_client_at("http://127.0.0.1:0", CLIENT);

            let outcome = refresh(&client).await.err();

            assert!(
                matches!(outcome, Some(PlatformError::Network { .. })),
                "{outcome:?}"
            );
        }
    }

    mod validate {
        use super::*;

        #[tokio::test]
        async fn presents_token_under_oauth_scheme() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/validate"))
                .and(header("Authorization", format!("OAuth {ACCESS_TOKEN}")))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(
                        serde_json::json!({
                            "client_id": CLIENT,
                            "user_id": "42",
                        }),
                    ),
                )
                .mount(&server)
                .await;

            let validated = client_for(&server)
                .validate(&OAuthToken::new(ACCESS_TOKEN), &CancellationToken::new())
                .await
                .unwrap();

            assert_eq!(
                (validated.user_id.as_str(), validated.expires_in),
                ("42", 0)
            );
        }
    }

    mod revoke {

        use super::*;

        #[tokio::test]
        async fn posts_form_fields() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/revoke"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;

            call(&server, Call::Revoke).await.unwrap();

            let body = only_body(&server).await;
            let missing: Vec<String> = [
                format!("token={ACCESS_TOKEN}"),
                "client_id=test_client".to_owned(),
            ]
            .into_iter()
            .filter(|field| !body.contains(field.as_str()))
            .collect();
            assert_eq!(missing, Vec::<String>::new(), "{body}");
        }

        #[tokio::test]
        async fn reports_rejection_as_http_status() {
            let server = answering(
                "/revoke",
                ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST),
            )
            .await;

            let outcome = call(&server, Call::Revoke).await;

            assert!(
                matches!(outcome, Err(PlatformError::Http { status: 400, .. })),
                "{outcome:?}"
            );
        }
    }

    mod error_excerpt {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::poll_bad_request(Call::Poll, "/token", 400, "unrecognised ", DEVICE_CODE)]
        #[case::refresh_unavailable(
            Call::Refresh,
            "/token",
            503,
            "upstream echoed ",
            REFRESH_TOKEN
        )]
        #[case::revoke_bad_request(Call::Revoke, "/revoke", 400, "invalid token ", ACCESS_TOKEN)]
        #[case::validate_unavailable(
            Call::Validate,
            "/validate",
            503,
            "upstream saw ",
            ACCESS_TOKEN
        )]
        #[case::validate_forbidden(Call::Validate, "/validate", 403, "forbidden ", ACCESS_TOKEN)]
        #[case::validate_forbidden_oauth_prefix(
            Call::Validate,
            "/validate",
            403,
            "forbidden OAuth ",
            ACCESS_TOKEN
        )]
        #[tokio::test]
        async fn omits_request_secret(
            #[case] call_kind: Call,
            #[case] route: &str,
            #[case] status: u16,
            #[case] prefix: &str,
            #[case] secret: &str,
        ) {
            let server = answering(
                route,
                ResponseTemplate::new(status).set_body_string(format!("{prefix}{secret}")),
            )
            .await;

            let Err(PlatformError::Http { body, .. }) = call(&server, call_kind).await else {
                panic!("HTTP {status} must be an Http error");
            };

            assert!(!body.contains(secret), "{body}");
        }
    }
}
