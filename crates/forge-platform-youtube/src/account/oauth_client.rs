use crate::endpoint_surfaces::YOUTUBE_OAUTH;
use std::sync::Arc;
use std::time::Duration;

use forge_net::status::BAD_REQUEST;
use forge_net::{
    CallClass, DEFAULT_RETRY_AFTER, FormBody, Gateway, GatewayBuildError, GatewayFailure,
    GatewayProfile, GatewayRequest, GatewayResponse, RateLimiter, ThrottleHintFamily,
};
use forge_platform_core::PkceAuthorization;
use forge_platform_core::{PlatformEndpoints, PlatformError, reauth_required};
use forge_types::{OAuthToken, Secret};
use serde::Deserialize;

use crate::vocabulary::INTEGRATION_ID as PLATFORM;
const TOKEN_PATH: &str = "/token";
const REVOKE_PATH: &str = "/revoke";

const AUTHORIZATION_CODE_GRANT_TYPE: &str = "authorization_code";
const REFRESH_GRANT_TYPE: &str = "refresh_token";
const INVALID_GRANT: &str = "invalid_grant";

const NO_RETRY_AFTER_WAIT: Duration = DEFAULT_RETRY_AFTER;

pub const GOOGLE_OAUTH_BUDGET_CAPACITY: u32 = 10;
pub const GOOGLE_OAUTH_BUDGET_WINDOW: Duration = Duration::from_secs(60);

pub(crate) const GOOGLE_OAUTH_GATEWAY_PROFILE: GatewayProfile = GatewayProfile::platform_api(
    CallClass::OAuth,
    ThrottleHintFamily::RetryAfter,
    NO_RETRY_AFTER_WAIT,
);

pub fn google_oauth_gateway(
    endpoints: &PlatformEndpoints,
    limiter: Arc<dyn RateLimiter>,
) -> Result<Gateway, GatewayBuildError> {
    Gateway::new(
        endpoints.base_url(YOUTUBE_OAUTH),
        limiter,
        GOOGLE_OAUTH_GATEWAY_PROFILE,
        None,
    )
}

#[derive(Clone)]
pub struct GoogleOAuthClient {
    gateway: Gateway,
    client_id: String,
    client_secret: Secret,
}

#[derive(Deserialize)]
pub(crate) struct TokenGrant {
    pub(crate) access_token: OAuthToken,
    pub(crate) refresh_token: Option<OAuthToken>,
    pub(crate) expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct OAuthErrorBody {
    error: String,
}

impl GoogleOAuthClient {
    pub fn new(gateway: Gateway, client_id: String, client_secret: Secret) -> Self {
        Self {
            gateway,
            client_id,
            client_secret,
        }
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub(crate) async fn exchange_code(
        &self,
        authorization: &PkceAuthorization,
    ) -> Result<TokenGrant, PlatformError> {
        let form = FormBody::new()
            .field("client_id", self.client_id.as_str())
            .secret_field("client_secret", self.client_secret.clone())
            .secret_field("code", authorization.code.clone())
            .field("grant_type", AUTHORIZATION_CODE_GRANT_TYPE)
            .field("redirect_uri", authorization.redirect_uri.as_str())
            .secret_field("code_verifier", authorization.code_verifier.clone());
        let request = GatewayRequest::post(TOKEN_PATH)
            .label(TOKEN_PATH)
            .body(form);
        let response = self.gateway.send(request).await.map_err(oauth_error)?;
        decode(&response)
    }

    pub(crate) async fn refresh(&self, refresh_token: &str) -> Result<TokenGrant, PlatformError> {
        let form = FormBody::new()
            .field("grant_type", REFRESH_GRANT_TYPE)
            .secret_field("refresh_token", Secret::new(refresh_token))
            .field("client_id", self.client_id.as_str())
            .secret_field("client_secret", self.client_secret.clone());
        let request = GatewayRequest::post(TOKEN_PATH)
            .label(TOKEN_PATH)
            .body(form);
        match self.gateway.send(request).await {
            Ok(response) => decode(&response),
            Err(failure) if is_invalid_grant(&failure) => Err(reauth_required(PLATFORM)),
            Err(failure) => Err(oauth_error(failure)),
        }
    }
}

impl GoogleOAuthClient {
    pub(crate) async fn revoke_until_dead(&self, token: &str) -> Result<(), PlatformError> {
        let form = FormBody::new().secret_field("token", Secret::new(token));
        let request = GatewayRequest::post(REVOKE_PATH)
            .label(REVOKE_PATH)
            .body(form);
        match self.gateway.send(request).await {
            Ok(_) => Ok(()),
            Err(failure) if is_invalid_token(&failure) => Ok(()),
            Err(failure) => Err(oauth_error(failure)),
        }
    }
}

fn is_invalid_token(failure: &GatewayFailure) -> bool {
    matches!(failure, GatewayFailure::ClientRejected { status, .. } if *status == BAD_REQUEST)
}

fn is_invalid_grant(failure: &GatewayFailure) -> bool {
    let excerpt = match failure {
        GatewayFailure::Unauthorized { excerpt } => excerpt,
        GatewayFailure::ClientRejected { status, excerpt } if *status == BAD_REQUEST => excerpt,
        _ => return false,
    };
    serde_json::from_str::<OAuthErrorBody>(excerpt.as_str())
        .is_ok_and(|body| body.error == INVALID_GRANT)
}

fn oauth_error(failure: GatewayFailure) -> PlatformError {
    match failure {
        GatewayFailure::BudgetExhausted { .. } => PlatformError::RateLimitExhausted,
        GatewayFailure::RateLimited { retry_after, .. } => {
            PlatformError::RateLimited { retry_after }
        }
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

fn decode(response: &GatewayResponse) -> Result<TokenGrant, PlatformError> {
    response
        .json()
        .map_err(|error| PlatformError::MalformedResponse {
            reason: error.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use forge_types::Secret;
    use std::sync::Arc;

    use async_trait::async_trait;
    use forge_net::{RateLimitError, RateLimitOutcome, RateLimiter};
    use forge_platform_core::PkceAuthorization;
    use forge_platform_core::PlatformError;
    use reqwest::StatusCode;
    use rstest::rstest;
    use serde_json::json;

    use super::TOKEN_PATH;
    use crate::endpoints_test_support::{
        OAUTH_CLIENT_ID, OAUTH_CLIENT_SECRET, StubReply, StubServer, oauth_client_at,
        oauth_client_limited_by,
    };

    const REFRESH_TOKEN: &str = "1//refresh-token-secret";
    const CODE: &str = "4/auth-code-secret";
    const CODE_VERIFIER: &str = "code-verifier-secret-0123456789";
    const NO_HINT_RETRY_AFTER_SECS: u32 = 30;

    enum Mapped {
        Reauth,
        Http(StatusCode),
        RateLimited(u32),
        Malformed,
    }

    fn maps_to(error: &PlatformError, expected: &Mapped) -> bool {
        match (error, expected) {
            (PlatformError::ReauthRequired { platform }, Mapped::Reauth) => platform == "youtube",
            (PlatformError::Http { status, .. }, Mapped::Http(expected)) => {
                *status == expected.as_u16()
            }
            (PlatformError::RateLimited { retry_after }, Mapped::RateLimited(secs)) => {
                retry_after.as_secs() == u64::from(*secs)
            }
            (PlatformError::MalformedResponse { .. }, Mapped::Malformed) => true,
            _ => false,
        }
    }

    fn oauth_error(status: StatusCode, error: &str) -> StubReply {
        StubReply::json(status.as_u16(), &json!({ "error": error }))
    }

    fn authorization() -> PkceAuthorization {
        PkceAuthorization {
            code: Secret::new(CODE),
            redirect_uri: "http://127.0.0.1:1/callback".to_owned(),
            code_verifier: Secret::new(CODE_VERIFIER),
        }
    }

    async fn refresh_error_for(reply: StubReply) -> PlatformError {
        let server = StubServer::start().await;
        server.reply_always(TOKEN_PATH, reply);
        match oauth_client_at(&server.uri()).refresh(REFRESH_TOKEN).await {
            Ok(_) => panic!("the refresh must fail"),
            Err(error) => error,
        }
    }

    struct SpentBudget;

    #[async_trait]
    impl RateLimiter for SpentBudget {
        async fn acquire(&self, _weight: u32) -> Result<RateLimitOutcome, RateLimitError> {
            Ok(RateLimitOutcome::Exhausted)
        }

        async fn observe_remote_throttle(&self, _retry_after: std::time::Duration) {}
    }

    async fn error_echoing(
        status: StatusCode,
        sent: &[&str],
        call: impl AsyncFnOnce(&super::GoogleOAuthClient) -> Result<super::TokenGrant, PlatformError>,
    ) -> PlatformError {
        let server = StubServer::start().await;
        server.reply_always(
            TOKEN_PATH,
            StubReply::json(
                status.as_u16(),
                &json!({ "error": "x", "echo": sent.join(" ") }),
            ),
        );
        match call(&oauth_client_at(&server.uri())).await {
            Ok(_) => panic!("the grant must fail"),
            Err(error) => error,
        }
    }

    fn assert_hides(error: &PlatformError, secrets: &[&str]) {
        for surface in [error.to_string(), format!("{error:?}")] {
            for secret in secrets {
                assert!(!surface.contains(secret), "{surface}");
            }
        }
    }

    mod refresh {
        use super::*;

        #[tokio::test]
        async fn posts_refresh_grant_form() {
            let server = wiremock::MockServer::start().await;
            wiremock::Mock::given(wiremock::matchers::method("POST"))
                .and(wiremock::matchers::path(TOKEN_PATH))
                .respond_with(
                    wiremock::ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(
                        json!({ "access_token": "ya29.new-access", "expires_in": 3599 }),
                    ),
                )
                .mount(&server)
                .await;

            oauth_client_at(&server.uri())
                .refresh(REFRESH_TOKEN)
                .await
                .unwrap();

            let requests = server.received_requests().await.unwrap();
            let body = std::str::from_utf8(&requests[0].body).unwrap();
            let sent: std::collections::BTreeMap<String, String> =
                reqwest::Url::parse(&format!("http://form.invalid/?{body}"))
                    .unwrap()
                    .query_pairs()
                    .map(|(key, value)| (key.into_owned(), value.into_owned()))
                    .collect();
            let expected: std::collections::BTreeMap<String, String> = [
                ("client_id", OAUTH_CLIENT_ID),
                ("client_secret", OAUTH_CLIENT_SECRET),
                ("grant_type", "refresh_token"),
                ("refresh_token", REFRESH_TOKEN),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
            assert_eq!((requests.len(), sent), (1, expected));
        }

        #[rstest]
        #[case::invalid_grant_400(
            oauth_error(StatusCode::BAD_REQUEST, "invalid_grant"),
            Mapped::Reauth
        )]
        #[case::invalid_grant_401(
            oauth_error(StatusCode::UNAUTHORIZED, "invalid_grant"),
            Mapped::Reauth
        )]
        #[case::invalid_client_401(
            oauth_error(StatusCode::UNAUTHORIZED, "invalid_client"),
            Mapped::Http(StatusCode::UNAUTHORIZED)
        )]
        #[case::invalid_request_400(
            oauth_error(StatusCode::BAD_REQUEST, "invalid_request"),
            Mapped::Http(StatusCode::BAD_REQUEST)
        )]
        #[case::invalid_grant_403(
            oauth_error(StatusCode::FORBIDDEN, "invalid_grant"),
            Mapped::Http(StatusCode::FORBIDDEN)
        )]
        #[case::plain_text_invalid_grant_400(
            StubReply::text(StatusCode::BAD_REQUEST.as_u16(), "invalid_grant"),
            Mapped::Http(StatusCode::BAD_REQUEST)
        )]
        #[case::rate_limited_without_hint(
            StubReply::status(StatusCode::TOO_MANY_REQUESTS.as_u16()),
            Mapped::RateLimited(NO_HINT_RETRY_AFTER_SECS)
        )]
        #[case::rate_limited_with_retry_after(
            StubReply::status(StatusCode::TOO_MANY_REQUESTS.as_u16()).header("retry-after", "12"),
            Mapped::RateLimited(12)
        )]
        #[case::server_error(
            StubReply::status(StatusCode::INTERNAL_SERVER_ERROR.as_u16()),
            Mapped::Http(StatusCode::INTERNAL_SERVER_ERROR)
        )]
        #[case::undecodable_body(
            StubReply::text(StatusCode::OK.as_u16(), "<html>not a token</html>"),
            Mapped::Malformed
        )]
        #[tokio::test]
        async fn maps_token_endpoint_answer_to_platform_error(
            #[case] reply: StubReply,
            #[case] expected: Mapped,
        ) {
            let error = refresh_error_for(reply).await;

            assert!(maps_to(&error, &expected), "{error:?}");
        }

        #[tokio::test]
        async fn maps_unreachable_endpoint_to_network_error_without_url() {
            let host = "127.0.0.1:1";

            let error = oauth_client_at(&format!("http://{host}"))
                .refresh(REFRESH_TOKEN)
                .await
                .err();

            let Some(PlatformError::Network { reason }) = &error else {
                panic!("expected Network, got {error:?}");
            };
            assert!(
                !reason.contains(host) && !reason.contains(REFRESH_TOKEN),
                "{reason}"
            );
        }
    }

    mod exchange_code {
        use super::*;

        #[tokio::test]
        async fn returns_http_error_not_reauth_when_grant_is_invalid() {
            let server = StubServer::start().await;
            server.reply_always(
                TOKEN_PATH,
                oauth_error(StatusCode::BAD_REQUEST, "invalid_grant"),
            );

            let outcome = oauth_client_at(&server.uri())
                .exchange_code(&authorization())
                .await;

            assert!(
                matches!(outcome, Err(PlatformError::Http { status, .. }) if status == StatusCode::BAD_REQUEST.as_u16()),
                "{:?}",
                outcome.err()
            );
        }
    }

    mod rate_budget {
        use super::*;

        #[tokio::test]
        async fn refuses_refresh_when_exhausted() {
            let server = StubServer::start().await;
            let client = oauth_client_limited_by(&server.uri(), Arc::new(SpentBudget));

            let refresh = client.refresh(REFRESH_TOKEN).await.err();

            assert!(
                matches!(refresh, Some(PlatformError::RateLimitExhausted)),
                "{refresh:?}"
            );
        }

        #[tokio::test]
        async fn refuses_code_exchange_when_exhausted() {
            let server = StubServer::start().await;
            let client = oauth_client_limited_by(&server.uri(), Arc::new(SpentBudget));

            let exchange = client.exchange_code(&authorization()).await.err();

            assert!(
                matches!(exchange, Some(PlatformError::RateLimitExhausted)),
                "{exchange:?}"
            );
        }
    }

    mod error_text {
        use super::*;

        #[rstest]
        #[case::bad_request(StatusCode::BAD_REQUEST)]
        #[case::unauthorized(StatusCode::UNAUTHORIZED)]
        #[case::server_error(StatusCode::INTERNAL_SERVER_ERROR)]
        #[tokio::test]
        async fn omits_secrets_sent_with_refresh(#[case] status: StatusCode) {
            let secrets = [OAUTH_CLIENT_SECRET, REFRESH_TOKEN];

            let error = error_echoing(status, &secrets, async |client| {
                client.refresh(REFRESH_TOKEN).await
            })
            .await;

            assert_hides(&error, &secrets);
        }

        #[rstest]
        #[case::bad_request(StatusCode::BAD_REQUEST)]
        #[case::unauthorized(StatusCode::UNAUTHORIZED)]
        #[case::server_error(StatusCode::INTERNAL_SERVER_ERROR)]
        #[tokio::test]
        async fn omits_secrets_sent_with_code_exchange(#[case] status: StatusCode) {
            let secrets = [OAUTH_CLIENT_SECRET, CODE, CODE_VERIFIER];

            let error = error_echoing(status, &secrets, async |client| {
                client.exchange_code(&authorization()).await
            })
            .await;

            assert_hides(&error, &secrets);
        }
    }
}
