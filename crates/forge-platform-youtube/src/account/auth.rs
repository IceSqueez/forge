use async_trait::async_trait;
use forge_platform_core::{LoopbackAttempt, LoopbackSignIn, PkceAuthorizeUrl};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use forge_net::GatewayRequest;
use forge_platform_core::PlatformError;
use forge_platform_core::{PkceAuthorizeConfig, PkceLoopback};
use forge_types::OAuthToken;
use forge_types::Secret;
use serde::Deserialize;

use crate::account::credentials::DEFAULT_ACCESS_TOKEN_LIFETIME_SECS;
use crate::account::credentials_manager::YouTubeCredentialsManager;
use crate::account::oauth_client::GoogleOAuthClient;
use crate::api::data_api::{YouTubeDataApi, malformed};

pub const GOOGLE_AUTHORIZE_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";

const YOUTUBE_CHANNELS_PATH: &str = "/channels";
const OWN_CHANNEL_COST: u32 = 1;
const OWN_CHANNEL_MISSING_SCOPE: &str = "channel identity scope missing";
pub(crate) const NO_CHANNEL_FOUND: &str = "no channel found";

pub(crate) const YOUTUBE_BROADCASTER_SCOPES: &[&str] =
    &["https://www.googleapis.com/auth/youtube.force-ssl"];

#[derive(Debug, Clone)]
pub struct LoopbackCode {
    pub auth_url: String,
}

#[derive(Debug, Clone)]
pub struct YouTubeAuthBundle {
    pub access_token: OAuthToken,
    pub refresh_token: OAuthToken,
    pub channel_id: String,
    pub channel_title: String,
    pub channel_handle: Option<String>,
    pub client_id: String,
    pub expires_at: SystemTime,
}

pub fn client_credentials() -> Option<(String, Secret)> {
    let id = option_env!("FORGE_YOUTUBE_CLIENT_ID")?;
    let secret = option_env!("FORGE_YOUTUBE_CLIENT_SECRET")?;
    if id.is_empty() || secret.is_empty() {
        return None;
    }
    Some((id.to_owned(), Secret::new(secret)))
}

#[derive(Clone)]
pub struct YouTubeSignIn {
    manager: Arc<YouTubeCredentialsManager>,
}

impl YouTubeSignIn {
    pub fn new(manager: Arc<YouTubeCredentialsManager>) -> Self {
        Self { manager }
    }

    pub fn flow(&self) -> GoogleAuthFlow {
        GoogleAuthFlow::new(
            self.manager.oauth_client().clone(),
            self.manager.data_api().clone(),
        )
    }

    pub async fn save(&self, bundle: YouTubeAuthBundle) -> Result<(), PlatformError> {
        self.manager.save_from_bundle(bundle).await
    }
}

struct GoogleLoopbackAttempt {
    flow: GoogleAuthFlow,
    sign_in: YouTubeSignIn,
}

#[async_trait]
impl LoopbackAttempt for GoogleLoopbackAttempt {
    async fn start(&mut self) -> Result<PkceAuthorizeUrl, PlatformError> {
        let code = self.flow.start().await?;
        Ok(PkceAuthorizeUrl {
            auth_url: code.auth_url,
        })
    }

    async fn complete(mut self: Box<Self>, timeout: Duration) -> Result<(), PlatformError> {
        let bundle = self.flow.wait_for_authorization(timeout).await?;
        self.sign_in.save(bundle).await
    }
}

impl LoopbackSignIn for YouTubeSignIn {
    fn attempt(&self) -> Box<dyn LoopbackAttempt> {
        Box::new(GoogleLoopbackAttempt {
            flow: self.flow(),
            sign_in: self.clone(),
        })
    }
}

pub struct GoogleAuthFlow {
    oauth: GoogleOAuthClient,
    api: YouTubeDataApi,
    force_consent: bool,
    loopback: PkceLoopback,
}

impl GoogleAuthFlow {
    pub fn new(oauth: GoogleOAuthClient, api: YouTubeDataApi) -> Self {
        let loopback = PkceLoopback::new(PkceAuthorizeConfig {
            client_id: oauth.client_id().to_owned(),
            authorize_endpoint: GOOGLE_AUTHORIZE_ENDPOINT.to_owned(),
            scopes: YOUTUBE_BROADCASTER_SCOPES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            authorize_pre_redirect_params: Vec::new(),
            authorize_trailing_params: vec![("access_type".to_owned(), "offline".to_owned())],
            preferred_port: None,
        });
        Self {
            oauth,
            api,
            force_consent: false,
            loopback,
        }
    }

    pub fn set_force_consent(&mut self, force: bool) {
        self.force_consent = force;
    }

    pub async fn start(&mut self) -> Result<LoopbackCode, PlatformError> {
        let extra: &[(&str, &str)] = if self.force_consent {
            &[("prompt", "consent")]
        } else {
            &[]
        };
        let url = self.loopback.start(extra).await?;
        Ok(LoopbackCode {
            auth_url: url.auth_url,
        })
    }

    pub async fn wait_for_authorization(
        &mut self,
        timeout: Duration,
    ) -> Result<YouTubeAuthBundle, PlatformError> {
        let authorization = self.loopback.await_authorization(timeout).await?;
        let grant = self.oauth.exchange_code(&authorization).await?;
        let refresh_token = grant.refresh_token.ok_or_else(|| PlatformError::Auth {
            reason: "Google did not return a refresh_token; retry with consent prompt".into(),
        })?;
        let expires_at = SystemTime::now()
            .checked_add(Duration::from_secs(
                grant
                    .expires_in
                    .unwrap_or(DEFAULT_ACCESS_TOKEN_LIFETIME_SECS),
            ))
            .ok_or_else(|| malformed("token lifetime out of range"))?;

        let (channel_id, channel_title, channel_handle) =
            match fetch_own_channel(&self.api, grant.access_token.expose()).await {
                Ok(Some(channel)) => (
                    channel.id,
                    channel.snippet.title,
                    channel.snippet.custom_url,
                ),
                Ok(None) => {
                    return Err(PlatformError::Refused {
                        reason: NO_CHANNEL_FOUND.to_owned(),
                    });
                }
                Err(PlatformError::QuotaExhausted) => (String::new(), String::new(), None),
                Err(other) => return Err(other),
            };

        Ok(YouTubeAuthBundle {
            access_token: grant.access_token,
            refresh_token,
            channel_id,
            channel_title,
            channel_handle,
            client_id: self.oauth.client_id().to_owned(),
            expires_at,
        })
    }
}

pub(crate) async fn fetch_own_channel(
    api: &YouTubeDataApi,
    access_token: &str,
) -> Result<Option<ChannelItem>, PlatformError> {
    let request = GatewayRequest::get(YOUTUBE_CHANNELS_PATH)
        .label(YOUTUBE_CHANNELS_PATH)
        .bearer(Secret::new(access_token))
        .query("part", "snippet")
        .query("mine", "true");
    let channels: ChannelsListResponse = api
        .send(OWN_CHANNEL_COST, request)
        .await
        .map_err(|e| e.into_platform_error(OWN_CHANNEL_MISSING_SCOPE))?
        .json()
        .map_err(malformed)?;
    Ok(channels.items.into_iter().next())
}

#[derive(Deserialize)]
pub(crate) struct ChannelsListResponse {
    #[serde(default)]
    pub(crate) items: Vec<ChannelItem>,
}

#[derive(Deserialize)]
pub(crate) struct ChannelItem {
    pub(crate) id: String,
    pub(crate) snippet: ChannelSnippet,
}

#[derive(Deserialize)]
pub(crate) struct ChannelSnippet {
    pub(crate) title: String,
    #[serde(default, rename = "customUrl")]
    pub(crate) custom_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;

    use forge_net::TokenBucketRateLimiter;
    use forge_platform_core::{EndpointSurface, PlatformEndpoints};
    use reqwest::StatusCode;
    use rstest::rstest;
    use serde_json::json;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::account::oauth_client::{
        GOOGLE_OAUTH_BUDGET_CAPACITY, GOOGLE_OAUTH_BUDGET_WINDOW, google_oauth_gateway,
    };
    use crate::api::quota_state::SharedQuota;
    use crate::endpoints_test_support::{
        CapturingPublisher, OAUTH_CLIENT_ID, OAUTH_CLIENT_SECRET, StubReply, StubServer,
        data_api_at, data_api_charging, data_api_with, oauth_client_at, unreachable_data_api,
        unreachable_oauth_client, used_today,
    };

    const CALLBACK_DEADLINE: Duration = Duration::from_secs(30);
    const ACCESS_TOKEN: &str = "ya29.test_access";
    const REQUEST_FAIL_KIND: &str = "request.fail";

    fn overrides(pairs: &[(EndpointSurface, String)]) -> PlatformEndpoints {
        PlatformEndpoints::resolve(crate::endpoint_surfaces::ENDPOINT_SURFACES, |variable| {
            pairs
                .iter()
                .find(|(surface, _)| surface.env_var() == variable)
                .map(|(_, base)| OsString::from(base))
        })
        .unwrap()
    }

    async fn routes_of(server: &MockServer) -> Vec<(String, String)> {
        server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .map(|r| (r.method.to_string(), r.url.path().to_owned()))
            .collect()
    }

    fn token_success_body() -> serde_json::Value {
        json!({
            "access_token": ACCESS_TOKEN,
            "refresh_token": "1//test_refresh",
            "expires_in": 3599,
            "token_type": "Bearer",
            "scope": "https://www.googleapis.com/auth/youtube.force-ssl"
        })
    }

    fn channel_body() -> serde_json::Value {
        json!({
            "items": [
                {
                    "id": "UCtest123",
                    "snippet": { "title": "Test Channel" }
                }
            ]
        })
    }

    async fn mount_token(server: &MockServer, status: StatusCode, body: serde_json::Value) {
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(status.as_u16()).set_body_json(body))
            .mount(server)
            .await;
    }

    async fn mount_channels(server: &MockServer, body: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path("/channels"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body))
            .mount(server)
            .await;
    }

    async fn sign_in(mut flow: GoogleAuthFlow) -> Result<YouTubeAuthBundle, PlatformError> {
        let auth_url = flow.start().await.unwrap().auth_url;
        trigger_callback(&auth_url, "auth_code_abc");
        flow.wait_for_authorization(CALLBACK_DEADLINE).await
    }

    fn query_of(url: &str) -> HashMap<String, String> {
        reqwest::Url::parse(url)
            .unwrap()
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    fn trigger_callback(auth_url: &str, code: &str) {
        let query = query_of(auth_url);
        let url = format!(
            "{}?code={code}&state={}",
            query["redirect_uri"], query["state"]
        );
        tokio::spawn(async move { reqwest::Client::new().get(&url).send().await.ok() });
    }

    async fn mount_channels_refusal(server: &MockServer, reason: &str) {
        let status = StatusCode::FORBIDDEN.as_u16();
        Mock::given(method("GET"))
            .and(path("/channels"))
            .respond_with(ResponseTemplate::new(status).set_body_json(
                json!({ "error": { "code": status, "errors": [{ "reason": reason }] } }),
            ))
            .mount(server)
            .await;
    }

    fn channels_refusal(status: StatusCode, reason: &str) -> StubReply {
        StubReply::json(
            status.as_u16(),
            &json!({ "error": { "code": status.as_u16(), "errors": [{ "reason": reason }] } }),
        )
    }

    mod endpoint_overrides {
        use super::*;

        #[tokio::test]
        async fn route_each_call_to_own_host() {
            let oauth = MockServer::start().await;
            let api = MockServer::start().await;
            mount_token(&oauth, StatusCode::OK, token_success_body()).await;
            mount_channels(&api, channel_body()).await;
            let endpoints = overrides(&[
                (crate::endpoint_surfaces::YOUTUBE_OAUTH, oauth.uri()),
                (crate::endpoint_surfaces::YOUTUBE_DATA_API, api.uri()),
            ]);
            let gateway = google_oauth_gateway(
                &endpoints,
                Arc::new(TokenBucketRateLimiter::new(
                    GOOGLE_OAUTH_BUDGET_CAPACITY,
                    GOOGLE_OAUTH_BUDGET_WINDOW,
                )),
            )
            .unwrap();
            let flow = GoogleAuthFlow::new(
                GoogleOAuthClient::new(gateway, "cid".to_owned(), forge_types::Secret::new("csec")),
                YouTubeDataApi::new(
                    &endpoints,
                    SharedQuota::default(),
                    Arc::new(CapturingPublisher::default()),
                )
                .unwrap(),
            );

            sign_in(flow).await.unwrap();

            assert_eq!(
                (routes_of(&oauth).await, routes_of(&api).await),
                (
                    vec![("POST".to_owned(), "/token".to_owned())],
                    vec![("GET".to_owned(), "/channels".to_owned())]
                )
            );
        }
    }

    mod start {
        use super::*;

        #[tokio::test]
        async fn builds_google_authorize_url_for_offline_pkce() {
            let mut flow = GoogleAuthFlow::new(unreachable_oauth_client(), unreachable_data_api());

            let url = flow.start().await.unwrap().auth_url;

            let query = query_of(&url);
            assert_eq!(
                (
                    url.starts_with(GOOGLE_AUTHORIZE_ENDPOINT),
                    query.get("client_id").map(String::as_str),
                    query.get("scope").map(String::as_str),
                    query.get("access_type").map(String::as_str),
                    query.get("code_challenge_method").map(String::as_str),
                    query.contains_key("code_challenge"),
                    query
                        .get("redirect_uri")
                        .map(|uri| uri.starts_with("http://127.0.0.1:")),
                    query.contains_key("prompt"),
                ),
                (
                    true,
                    Some(OAUTH_CLIENT_ID),
                    Some(YOUTUBE_BROADCASTER_SCOPES.join(" ").as_str()),
                    Some("offline"),
                    Some("S256"),
                    true,
                    Some(true),
                    false,
                )
            );
        }

        #[tokio::test]
        async fn appends_consent_prompt_when_force_consent_is_enabled() {
            let mut flow = GoogleAuthFlow::new(unreachable_oauth_client(), unreachable_data_api());
            flow.set_force_consent(true);

            let url = flow.start().await.unwrap().auth_url;

            assert_eq!(
                query_of(&url).get("prompt").map(String::as_str),
                Some("consent")
            );
        }
    }

    mod sign_in {
        use super::*;

        #[tokio::test]
        async fn resolves_channel_from_exchanged_code() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/token"))
                .and(body_string_contains("grant_type=authorization_code"))
                .and(body_string_contains("code=auth_code_abc"))
                .and(body_string_contains("code_verifier="))
                .and(body_string_contains(format!(
                    "client_secret={OAUTH_CLIENT_SECRET}"
                )))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(token_success_body()),
                )
                .mount(&server)
                .await;
            mount_channels(&server, channel_body()).await;
            let flow =
                GoogleAuthFlow::new(oauth_client_at(&server.uri()), data_api_at(&server.uri()));

            let bundle = sign_in(flow).await.unwrap();

            assert_eq!(
                (
                    bundle.access_token.expose(),
                    bundle.channel_id.as_str(),
                    bundle.channel_title.as_str(),
                    bundle.client_id.as_str()
                ),
                (ACCESS_TOKEN, "UCtest123", "Test Channel", OAUTH_CLIENT_ID)
            );
        }

        #[tokio::test]
        async fn charges_channel_lookup_cost_to_quota() {
            let server = MockServer::start().await;
            mount_token(&server, StatusCode::OK, token_success_body()).await;
            mount_channels(&server, channel_body()).await;
            let quota = SharedQuota::default();
            let flow = GoogleAuthFlow::new(
                oauth_client_at(&server.uri()),
                data_api_charging(&server.uri(), quota.clone()),
            );

            sign_in(flow).await.unwrap();

            assert_eq!(used_today(&quota).await, OWN_CHANNEL_COST);
        }

        #[tokio::test]
        async fn skips_channel_lookup_when_code_exchange_is_refused() {
            let server = MockServer::start().await;
            mount_token(
                &server,
                StatusCode::BAD_REQUEST,
                json!({ "error": "invalid_grant" }),
            )
            .await;
            mount_channels(&server, channel_body()).await;
            let quota = SharedQuota::default();
            let flow = GoogleAuthFlow::new(
                oauth_client_at(&server.uri()),
                data_api_charging(&server.uri(), quota.clone()),
            );

            let outcome = sign_in(flow).await;

            assert_eq!(
                (
                    outcome.is_err(),
                    routes_of(&server).await,
                    used_today(&quota).await
                ),
                (true, vec![("POST".to_owned(), "/token".to_owned())], 0)
            );
        }

        #[tokio::test]
        async fn returns_auth_error_when_token_response_lacks_refresh_token() {
            let server = MockServer::start().await;
            mount_token(
                &server,
                StatusCode::OK,
                json!({
                    "access_token": "ya29.access_only",
                    "expires_in": 3599,
                    "token_type": "Bearer",
                }),
            )
            .await;
            mount_channels(&server, channel_body()).await;
            let flow =
                GoogleAuthFlow::new(oauth_client_at(&server.uri()), data_api_at(&server.uri()));

            let err = sign_in(flow).await.unwrap_err();

            assert!(
                matches!(err, PlatformError::Auth { ref reason } if reason.contains("refresh_token")),
                "expected Auth error mentioning refresh_token, got: {err:?}"
            );
        }

        #[tokio::test]
        async fn assumes_default_lifetime_when_expires_in_is_missing() {
            let server = MockServer::start().await;
            mount_token(
                &server,
                StatusCode::OK,
                json!({
                    "access_token": ACCESS_TOKEN,
                    "refresh_token": "1//test_refresh",
                    "token_type": "Bearer",
                }),
            )
            .await;
            mount_channels(&server, channel_body()).await;
            let flow =
                GoogleAuthFlow::new(oauth_client_at(&server.uri()), data_api_at(&server.uri()));
            let lifetime = Duration::from_secs(DEFAULT_ACCESS_TOKEN_LIFETIME_SECS);

            let before = SystemTime::now();
            let bundle = sign_in(flow).await.unwrap();
            let after = SystemTime::now();

            assert!(
                bundle.expires_at >= before + lifetime && bundle.expires_at <= after + lifetime,
                "expiry must be sign-in time plus the default lifetime"
            );
        }

        #[rstest]
        #[case::empty_items(json!({ "items": [] }))]
        #[case::no_items_key(json!({ "kind": "youtube#channelListResponse" }))]
        #[tokio::test]
        async fn reports_no_channel_found_when_account_has_no_channel(
            #[case] body: serde_json::Value,
        ) {
            let server = MockServer::start().await;
            mount_token(&server, StatusCode::OK, token_success_body()).await;
            mount_channels(&server, body).await;
            let flow =
                GoogleAuthFlow::new(oauth_client_at(&server.uri()), data_api_at(&server.uri()));

            let err = sign_in(flow).await.unwrap_err();

            assert!(
                matches!(&err, PlatformError::Refused { reason } if reason == NO_CHANNEL_FOUND),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn keeps_tokens_with_pending_identity_when_channel_lookup_hits_quota() {
            let server = MockServer::start().await;
            mount_token(&server, StatusCode::OK, token_success_body()).await;
            mount_channels_refusal(&server, "quotaExceeded").await;
            let flow =
                GoogleAuthFlow::new(oauth_client_at(&server.uri()), data_api_at(&server.uri()));

            let bundle = sign_in(flow).await.unwrap();

            assert_eq!(
                (
                    bundle.access_token.expose(),
                    bundle.refresh_token.expose(),
                    bundle.channel_id.as_str(),
                    bundle.channel_title.as_str(),
                    bundle.channel_handle
                ),
                (ACCESS_TOKEN, "1//test_refresh", "", "", None)
            );
        }

        #[tokio::test]
        async fn fails_when_token_lacks_channel_scope() {
            let server = MockServer::start().await;
            mount_token(&server, StatusCode::OK, token_success_body()).await;
            mount_channels_refusal(&server, "insufficientPermissions").await;
            let flow =
                GoogleAuthFlow::new(oauth_client_at(&server.uri()), data_api_at(&server.uri()));

            let err = sign_in(flow).await.unwrap_err();

            assert!(
                matches!(&err, PlatformError::Auth { reason } if reason == OWN_CHANNEL_MISSING_SCOPE),
                "got {err:?}"
            );
        }
    }

    mod own_channel_lookup {
        use super::*;

        #[rstest]
        #[case::quota_exceeded(channels_refusal(StatusCode::FORBIDDEN, "quotaExceeded"), "quota")]
        #[case::insufficient_permissions(
            channels_refusal(StatusCode::FORBIDDEN, "insufficientPermissions"),
            "scope"
        )]
        #[case::undecodable_body(StubReply::text(StatusCode::OK.as_u16(), "<html>"), "malformed")]
        #[tokio::test]
        async fn maps_refusal_to_platform_error(#[case] reply: StubReply, #[case] expected: &str) {
            let server = StubServer::start().await;
            server.reply_always(YOUTUBE_CHANNELS_PATH, reply);

            let outcome = fetch_own_channel(&data_api_at(&server.uri()), ACCESS_TOKEN).await;

            let mapped = match &outcome {
                Err(PlatformError::QuotaExhausted) => "quota",
                Err(PlatformError::Auth { reason }) if reason == OWN_CHANNEL_MISSING_SCOPE => {
                    "scope"
                }
                Err(PlatformError::MalformedResponse { .. }) => "malformed",
                _ => "other",
            };
            assert_eq!(mapped, expected, "{:?}", outcome.err());
        }

        #[rstest]
        #[case::quota_exceeded(channels_refusal(StatusCode::FORBIDDEN, "quotaExceeded"))]
        #[case::insufficient_permissions(channels_refusal(
            StatusCode::FORBIDDEN,
            "insufficientPermissions"
        ))]
        #[case::server_error(StubReply::status(StatusCode::INTERNAL_SERVER_ERROR.as_u16()))]
        #[tokio::test]
        async fn stays_charged_with_request_fail_when_refused(#[case] reply: StubReply) {
            let server = StubServer::start().await;
            server.reply_always(YOUTUBE_CHANNELS_PATH, reply);
            let bus = Arc::new(CapturingPublisher::default());
            let quota = SharedQuota::default();
            let api = data_api_with(&server.uri(), quota.clone(), bus.clone());

            fetch_own_channel(&api, ACCESS_TOKEN).await.err().unwrap();

            let events = bus.of_kind(REQUEST_FAIL_KIND);
            assert_eq!(
                (
                    events
                        .iter()
                        .map(|event| event.payload["endpoint"].clone())
                        .collect::<Vec<_>>(),
                    used_today(&quota).await
                ),
                (vec![json!(YOUTUBE_CHANNELS_PATH)], OWN_CHANNEL_COST)
            );
        }
    }

    mod debug {
        use super::*;

        #[test]
        fn omits_tokens() {
            let bundle = YouTubeAuthBundle {
                access_token: OAuthToken::new("bundle-access-sentinel"),
                refresh_token: OAuthToken::new("bundle-refresh-sentinel"),
                channel_id: "UC123".to_owned(),
                channel_title: "Channel".to_owned(),
                channel_handle: None,
                client_id: "client".to_owned(),
                expires_at: SystemTime::UNIX_EPOCH,
            };

            let rendered = format!("{bundle:?} {bundle:#?}");

            for secret in ["bundle-access-sentinel", "bundle-refresh-sentinel"] {
                assert!(!rendered.contains(secret), "leaked: {rendered}");
            }
        }
    }
}
