use crate::endpoint_surfaces::KICK_OAUTH;
use std::sync::Arc;
use std::time::Duration;

use forge_net::{
    CallClass, DEFAULT_RETRY_AFTER, FormBody, Gateway, GatewayBuildError, GatewayFailure,
    GatewayProfile, GatewayRequest, GatewayResponse, RateLimiter, ThrottleHintFamily,
};
use forge_platform_core::PkceAuthorization;
use forge_platform_core::{PlatformEndpoints, PlatformError, reauth_required};
use forge_types::{OAuthToken, Secret};
use serde::Deserialize;

use crate::gateway::{gateway_error, malformed};
use forge_net::status::BAD_REQUEST;

const PLATFORM: &str = crate::vocabulary::INTEGRATION_ID;
const AUTHORIZE_PATH: &str = "/authorize";
const TOKEN_PATH: &str = "/token";
const REVOKE_PATH: &str = "/revoke";

const ACCESS_TOKEN_HINT: &str = "access_token";
const REFRESH_TOKEN_HINT: &str = "refresh_token";

const AUTHORIZATION_CODE_GRANT_TYPE: &str = "authorization_code";
const REFRESH_GRANT_TYPE: &str = "refresh_token";

const NO_RETRY_AFTER_WAIT: Duration = DEFAULT_RETRY_AFTER;

pub const KICK_OAUTH_BUDGET_CAPACITY: u32 = 10;
pub const KICK_OAUTH_BUDGET_WINDOW: Duration = Duration::from_secs(60);

pub(crate) const KICK_OAUTH_GATEWAY_PROFILE: GatewayProfile = GatewayProfile::platform_api(
    CallClass::OAuth,
    ThrottleHintFamily::RetryAfter,
    NO_RETRY_AFTER_WAIT,
);

pub fn kick_oauth_gateway(
    endpoints: &PlatformEndpoints,
    limiter: Arc<dyn RateLimiter>,
) -> Result<Gateway, GatewayBuildError> {
    Gateway::new(
        endpoints.base_url(KICK_OAUTH),
        limiter,
        KICK_OAUTH_GATEWAY_PROFILE,
        None,
    )
}

#[derive(Clone)]
pub struct KickOAuthClient {
    gateway: Gateway,
    authorize_endpoint: String,
    client_id: String,
    client_secret: Secret,
}

#[derive(Deserialize)]
pub(crate) struct TokenGrant {
    pub(crate) access_token: OAuthToken,
    pub(crate) refresh_token: Option<OAuthToken>,
    pub(crate) expires_in: Option<u64>,
}

impl KickOAuthClient {
    pub fn new(
        endpoints: &PlatformEndpoints,
        gateway: Gateway,
        client_id: String,
        client_secret: Secret,
    ) -> Self {
        Self {
            gateway,
            authorize_endpoint: format!("{}{AUTHORIZE_PATH}", endpoints.base_url(KICK_OAUTH)),
            client_id,
            client_secret,
        }
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub(crate) fn authorize_endpoint(&self) -> &str {
        &self.authorize_endpoint
    }

    pub(crate) async fn exchange_code(
        &self,
        authorization: &PkceAuthorization,
    ) -> Result<TokenGrant, PlatformError> {
        let form = FormBody::new()
            .field("client_id", self.client_id.as_str())
            .secret_field("code", authorization.code.clone())
            .field("grant_type", AUTHORIZATION_CODE_GRANT_TYPE)
            .field("redirect_uri", authorization.redirect_uri.as_str())
            .secret_field("code_verifier", authorization.code_verifier.clone())
            .secret_field("client_secret", self.client_secret.clone());
        let request = GatewayRequest::post(TOKEN_PATH)
            .label(TOKEN_PATH)
            .body(form);
        let response = self.gateway.send(request).await.map_err(gateway_error)?;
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
            Err(failure) if grant_rejected(&failure) => Err(reauth_required(PLATFORM)),
            Err(failure) => Err(gateway_error(failure)),
        }
    }

    pub(crate) async fn revoke_access_until_dead(&self, token: &str) -> Result<(), PlatformError> {
        self.revoke_until_dead(token, ACCESS_TOKEN_HINT).await
    }

    pub(crate) async fn revoke_refresh_until_dead(&self, token: &str) -> Result<(), PlatformError> {
        self.revoke_until_dead(token, REFRESH_TOKEN_HINT).await
    }

    async fn revoke_until_dead(
        &self,
        token: &str,
        token_hint_type: &'static str,
    ) -> Result<(), PlatformError> {
        let request = GatewayRequest::post(REVOKE_PATH)
            .label(REVOKE_PATH)
            .secret_query("token", Secret::new(token))
            .query("token_hint_type", token_hint_type);
        match self.gateway.send(request).await {
            Ok(_) => Ok(()),
            Err(GatewayFailure::ClientRejected {
                status: BAD_REQUEST,
                ..
            }) => Ok(()),
            Err(failure) => Err(gateway_error(failure)),
        }
    }
}

fn grant_rejected(failure: &GatewayFailure) -> bool {
    matches!(
        failure,
        GatewayFailure::Unauthorized { .. }
            | GatewayFailure::ClientRejected {
                status: BAD_REQUEST,
                ..
            }
    )
}

fn decode(response: &GatewayResponse) -> Result<TokenGrant, PlatformError> {
    response.json().map_err(malformed)
}

#[cfg(test)]
mod tests {
    use forge_types::Secret;
    use std::collections::BTreeMap;

    use forge_platform_core::PkceAuthorization;
    use forge_platform_core::{PlatformEndpoints, PlatformError};
    use reqwest::StatusCode;
    use rstest::rstest;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{KickOAuthClient, TOKEN_PATH, TokenGrant};
    use crate::auth::{KICK_AUTHORIZE_ENDPOINT, KICK_TOKEN_ENDPOINT};
    use crate::test_support::{
        OAUTH_CLIENT_ID, OAUTH_CLIENT_SECRET, endpoints_at, exhausted_limiter, granting_limiter,
        oauth_client_at, oauth_client_limited_by, oauth_client_over,
    };

    const REFRESH_TOKEN: &str = "kick-refresh-token-secret-41";
    const CODE: &str = "kick-auth-code-secret-77";
    const CODE_VERIFIER: &str = "kick-code-verifier-secret-0123456789";
    const REDIRECT_URI: &str = "http://127.0.0.1:53127/callback";
    const NO_HINT_RETRY_AFTER_SECS: u32 = 30;

    enum Mapped {
        Reauth,
        Http(StatusCode),
        RateLimited(u32),
        Malformed,
    }

    fn maps_to(error: &PlatformError, expected: &Mapped) -> bool {
        match (error, expected) {
            (PlatformError::ReauthRequired { platform }, Mapped::Reauth) => platform == "kick",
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

    fn authorization() -> PkceAuthorization {
        PkceAuthorization {
            code: Secret::new(CODE),
            redirect_uri: REDIRECT_URI.to_owned(),
            code_verifier: Secret::new(CODE_VERIFIER),
        }
    }

    fn status(code: StatusCode) -> ResponseTemplate {
        ResponseTemplate::new(code.as_u16())
    }

    fn grant() -> ResponseTemplate {
        status(StatusCode::OK).set_body_json(json!({
            "access_token": "kick-new-access",
            "refresh_token": "kick-new-refresh",
            "expires_in": 7200,
            "token_type": "Bearer"
        }))
    }

    async fn token_endpoint_answering(reply: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(reply)
            .mount(&server)
            .await;
        server
    }

    async fn grant_error(
        reply: ResponseTemplate,
        call: impl AsyncFnOnce(&KickOAuthClient) -> Result<TokenGrant, PlatformError>,
    ) -> PlatformError {
        let server = token_endpoint_answering(reply).await;
        match call(&oauth_client_at(&server.uri())).await {
            Ok(_) => panic!("the grant must fail"),
            Err(error) => error,
        }
    }

    async fn sent_form(server: &MockServer) -> BTreeMap<String, String> {
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        let body = std::str::from_utf8(&requests[0].body).unwrap();
        reqwest::Url::parse(&format!("http://form.invalid/?{body}"))
            .unwrap()
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect()
    }

    fn form(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[derive(Clone, Copy)]
    enum Grant {
        Refresh,
        Exchange,
    }

    impl Grant {
        async fn request(self, client: &KickOAuthClient) -> Result<TokenGrant, PlatformError> {
            match self {
                Grant::Refresh => client.refresh(REFRESH_TOKEN).await,
                Grant::Exchange => client.exchange_code(&authorization()).await,
            }
        }

        fn secrets(self) -> &'static [&'static str] {
            match self {
                Grant::Refresh => &[OAUTH_CLIENT_SECRET, REFRESH_TOKEN],
                Grant::Exchange => &[OAUTH_CLIENT_SECRET, CODE, CODE_VERIFIER],
            }
        }
    }

    mod endpoints {
        use super::*;

        #[test]
        fn default_to_advertised_urls() {
            let defaults = PlatformEndpoints::default();
            let client = KickOAuthClient::new(
                &defaults,
                super::super::kick_oauth_gateway(&defaults, granting_limiter()).unwrap(),
                OAUTH_CLIENT_ID.to_owned(),
                forge_types::Secret::new(OAUTH_CLIENT_SECRET),
            );
            assert_eq!(
                (
                    client.authorize_endpoint().to_owned(),
                    format!(
                        "{}{TOKEN_PATH}",
                        defaults.base_url(crate::endpoint_surfaces::KICK_OAUTH)
                    )
                ),
                (
                    KICK_AUTHORIZE_ENDPOINT.to_owned(),
                    KICK_TOKEN_ENDPOINT.to_owned()
                )
            );
        }

        #[tokio::test]
        async fn send_grants_to_oauth_override_never_api_host() {
            let oauth = token_endpoint_answering(grant()).await;
            let api = token_endpoint_answering(grant()).await;
            let endpoints = endpoints_at(&[
                (crate::endpoint_surfaces::KICK_OAUTH, &oauth.uri()),
                (crate::endpoint_surfaces::KICK_PUBLIC_API, &api.uri()),
            ]);
            let client = oauth_client_over(&endpoints, granting_limiter());

            client.refresh(REFRESH_TOKEN).await.unwrap();
            client.exchange_code(&authorization()).await.unwrap();

            assert_eq!(
                (
                    oauth.received_requests().await.unwrap().len(),
                    api.received_requests().await.unwrap().len()
                ),
                (2, 0)
            );
        }
    }

    mod exchange_code {
        use super::*;

        #[tokio::test]
        async fn posts_pkce_form_then_decodes_grant() {
            let server = token_endpoint_answering(grant()).await;

            let grant = oauth_client_at(&server.uri())
                .exchange_code(&authorization())
                .await
                .unwrap();

            assert_eq!(
                (
                    sent_form(&server).await,
                    grant.access_token.expose(),
                    grant
                        .refresh_token
                        .as_ref()
                        .map(forge_types::OAuthToken::expose),
                    grant.expires_in
                ),
                (
                    form(&[
                        ("client_id", OAUTH_CLIENT_ID),
                        ("client_secret", OAUTH_CLIENT_SECRET),
                        ("code", CODE),
                        ("code_verifier", CODE_VERIFIER),
                        ("grant_type", "authorization_code"),
                        ("redirect_uri", REDIRECT_URI),
                    ]),
                    "kick-new-access",
                    Some("kick-new-refresh"),
                    Some(7200)
                )
            );
        }

        #[rstest]
        #[case::bad_request_is_refused_code_not_reauth(
            status(StatusCode::BAD_REQUEST).set_body_json(json!({"error": "Invalid request"})),
            Mapped::Http(StatusCode::BAD_REQUEST)
        )]
        #[case::unauthorized(
            status(StatusCode::UNAUTHORIZED),
            Mapped::Http(StatusCode::UNAUTHORIZED)
        )]
        #[case::throttled_without_hint(
            status(StatusCode::TOO_MANY_REQUESTS),
            Mapped::RateLimited(NO_HINT_RETRY_AFTER_SECS)
        )]
        #[case::undecodable_success(
            status(StatusCode::OK).set_body_string("<html>not a token</html>"),
            Mapped::Malformed
        )]
        #[tokio::test]
        async fn maps_answer_to_platform_error(
            #[case] reply: ResponseTemplate,
            #[case] expected: Mapped,
        ) {
            let error = grant_error(reply, async |client| {
                client.exchange_code(&authorization()).await
            })
            .await;
            assert!(maps_to(&error, &expected), "{error:?}");
        }
    }

    mod refresh {
        use super::*;

        #[tokio::test]
        async fn posts_refresh_grant_form() {
            let server = token_endpoint_answering(grant()).await;

            oauth_client_at(&server.uri())
                .refresh(REFRESH_TOKEN)
                .await
                .unwrap();

            assert_eq!(
                sent_form(&server).await,
                form(&[
                    ("client_id", OAUTH_CLIENT_ID),
                    ("client_secret", OAUTH_CLIENT_SECRET),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", REFRESH_TOKEN),
                ])
            );
        }

        #[rstest]
        #[case::documented_invalid_request(
            status(StatusCode::BAD_REQUEST).set_body_json(json!({"error": "Invalid request"})),
            Mapped::Reauth
        )]
        #[case::invalid_grant(
            status(StatusCode::BAD_REQUEST).set_body_json(json!({"error": "invalid_grant"})),
            Mapped::Reauth
        )]
        #[case::plain_text_bad_request(
            status(StatusCode::BAD_REQUEST).set_body_string("nope"),
            Mapped::Reauth
        )]
        #[case::unauthorized(
            status(StatusCode::UNAUTHORIZED).set_body_string("unauthorized"),
            Mapped::Reauth
        )]
        #[case::forbidden(status(StatusCode::FORBIDDEN), Mapped::Http(StatusCode::FORBIDDEN))]
        #[case::throttled_without_hint(
            status(StatusCode::TOO_MANY_REQUESTS),
            Mapped::RateLimited(NO_HINT_RETRY_AFTER_SECS)
        )]
        #[case::throttled_with_retry_after(
            status(StatusCode::TOO_MANY_REQUESTS).insert_header("retry-after", "12"),
            Mapped::RateLimited(12)
        )]
        #[case::server_error(
            status(StatusCode::INTERNAL_SERVER_ERROR),
            Mapped::Http(StatusCode::INTERNAL_SERVER_ERROR)
        )]
        #[case::undecodable_success(
            status(StatusCode::OK).set_body_string("<html>not a token</html>"),
            Mapped::Malformed
        )]
        #[case::success_without_access_token(
            status(StatusCode::OK).set_body_json(json!({"expires_in": 3600})),
            Mapped::Malformed
        )]
        #[tokio::test]
        async fn maps_answer_to_platform_error(
            #[case] reply: ResponseTemplate,
            #[case] expected: Mapped,
        ) {
            let error =
                grant_error(reply, async |client| client.refresh(REFRESH_TOKEN).await).await;
            assert!(maps_to(&error, &expected), "{error:?}");
        }

        #[tokio::test]
        async fn maps_unreachable_endpoint_to_network_without_url_or_token() {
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

    mod grants {
        use super::*;

        #[rstest]
        #[case::refresh(Grant::Refresh)]
        #[case::exchange(Grant::Exchange)]
        #[tokio::test]
        async fn refuse_without_request_when_budget_is_exhausted(#[case] grant_kind: Grant) {
            let server = token_endpoint_answering(grant()).await;
            let client = oauth_client_limited_by(&server.uri(), exhausted_limiter());

            let outcome = grant_kind.request(&client).await.err();

            assert!(
                matches!(outcome, Some(PlatformError::RateLimitExhausted))
                    && server.received_requests().await.unwrap().is_empty(),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::refresh_bad_request(Grant::Refresh, StatusCode::BAD_REQUEST)]
        #[case::refresh_unauthorized(Grant::Refresh, StatusCode::UNAUTHORIZED)]
        #[case::refresh_forbidden(Grant::Refresh, StatusCode::FORBIDDEN)]
        #[case::refresh_server_error(Grant::Refresh, StatusCode::INTERNAL_SERVER_ERROR)]
        #[case::exchange_bad_request(Grant::Exchange, StatusCode::BAD_REQUEST)]
        #[case::exchange_unauthorized(Grant::Exchange, StatusCode::UNAUTHORIZED)]
        #[case::exchange_forbidden(Grant::Exchange, StatusCode::FORBIDDEN)]
        #[case::exchange_server_error(Grant::Exchange, StatusCode::INTERNAL_SERVER_ERROR)]
        #[tokio::test]
        async fn keep_echoed_secrets_out_of_error(
            #[case] grant_kind: Grant,
            #[case] code: StatusCode,
        ) {
            let secrets = grant_kind.secrets();
            let echo =
                status(code).set_body_json(json!({ "error": "x", "echo": secrets.join(" ") }));

            let error = grant_error(echo, async |client| grant_kind.request(client).await).await;

            for surface in [error.to_string(), format!("{error:?}")] {
                for secret in secrets {
                    assert!(!surface.contains(secret), "{surface}");
                }
            }
        }
    }
}
