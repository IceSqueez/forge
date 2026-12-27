pub(crate) mod credentials;
pub(crate) mod credentials_manager;
pub(crate) mod oauth_client;

use async_trait::async_trait;
use forge_platform_core::{LoopbackAttempt, LoopbackSignIn, PkceAuthorizeUrl};
use std::sync::Arc;
use std::time::Duration;

use forge_net::{Gateway, GatewayRequest};
use forge_platform_core::PlatformError;
use forge_platform_core::{PkceAuthorizeConfig, PkceLoopback};
use forge_types::{OAuthToken, Secret};
use serde::Deserialize;
use time::OffsetDateTime;

use crate::auth::credentials_manager::KickCredentialsManager;
use crate::auth::oauth_client::KickOAuthClient;
use crate::gateway::{authorized, gateway_error, malformed};

pub const KICK_AUTHORIZE_ENDPOINT: &str = "https://id.kick.com/oauth/authorize";
const DEFAULT_ACCESS_TOKEN_LIFETIME_SECS: u64 = 3600;
#[cfg(test)]
pub(crate) const KICK_TOKEN_ENDPOINT: &str = "https://id.kick.com/oauth/token";

pub(crate) const KICK_OAUTH_CALLBACK_PORT: u16 = 53127;

const KICK_USERS_PATH: &str = "/users";
const EMPTY_USERS: &str = "users endpoint returned empty data array";
const NO_REFRESH_TOKEN: &str = "Kick token exchange did not return a refresh_token";
const LIFETIME_OUT_OF_RANGE: &str = "token lifetime out of range";

const KICK_SCOPES: &[&str] = &[
    "user:read",
    "channel:read",
    "channel:write",
    "channel:rewards:read",
    "channel:rewards:write",
    "chat:write",
    "moderation:chat_message:manage",
    "moderation:ban",
];

#[derive(Debug, Clone)]
pub struct LoopbackCode {
    pub auth_url: String,
}

#[derive(Debug, Clone)]
pub struct KickAuthBundle {
    pub access_token: OAuthToken,
    pub refresh_token: OAuthToken,
    pub user_id: u64,
    pub username: String,
    pub client_id: String,
    pub expires_at: OffsetDateTime,
}

#[derive(Clone)]
pub struct KickSignIn {
    manager: Arc<KickCredentialsManager>,
}

impl KickSignIn {
    pub fn new(manager: Arc<KickCredentialsManager>) -> Self {
        Self { manager }
    }

    pub fn flow(&self) -> KickAuthFlow {
        KickAuthFlow::new(
            self.manager.oauth_client().clone(),
            self.manager.api().clone(),
        )
    }

    pub async fn save(&self, bundle: KickAuthBundle) -> Result<(), PlatformError> {
        self.manager.save_from_bundle(bundle).await
    }
}

struct KickLoopbackAttempt {
    flow: KickAuthFlow,
    sign_in: KickSignIn,
}

#[async_trait]
impl LoopbackAttempt for KickLoopbackAttempt {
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

impl LoopbackSignIn for KickSignIn {
    fn attempt(&self) -> Box<dyn LoopbackAttempt> {
        Box::new(KickLoopbackAttempt {
            flow: self.flow(),
            sign_in: self.clone(),
        })
    }
}

pub struct KickAuthFlow {
    oauth: KickOAuthClient,
    api: Gateway,
    loopback: PkceLoopback,
}

impl KickAuthFlow {
    pub fn new(oauth: KickOAuthClient, api: Gateway) -> Self {
        Self::with_callback_port(oauth, api, Some(KICK_OAUTH_CALLBACK_PORT))
    }

    fn with_callback_port(
        oauth: KickOAuthClient,
        api: Gateway,
        preferred_port: Option<u16>,
    ) -> Self {
        let loopback = PkceLoopback::new(PkceAuthorizeConfig {
            client_id: oauth.client_id().to_owned(),
            authorize_endpoint: oauth.authorize_endpoint().to_owned(),
            scopes: KICK_SCOPES.iter().map(|s| (*s).to_owned()).collect(),
            authorize_pre_redirect_params: vec![("redirect".to_owned(), "127.0.0.1".to_owned())],
            authorize_trailing_params: Vec::new(),
            preferred_port,
        });
        Self {
            oauth,
            api,
            loopback,
        }
    }

    pub async fn start(&mut self) -> Result<LoopbackCode, PlatformError> {
        let url = self.loopback.start(&[]).await?;
        Ok(LoopbackCode {
            auth_url: url.auth_url,
        })
    }

    pub async fn wait_for_authorization(
        &mut self,
        timeout: Duration,
    ) -> Result<KickAuthBundle, PlatformError> {
        let authorization = self.loopback.await_authorization(timeout).await?;
        let grant = self.oauth.exchange_code(&authorization).await?;
        let refresh_token = grant.refresh_token.ok_or_else(|| PlatformError::Auth {
            reason: NO_REFRESH_TOKEN.to_owned(),
        })?;
        let expires_at = expiry_after(grant.expires_in)?;

        let user = fetch_user_info(&self.api, grant.access_token.expose()).await?;

        Ok(KickAuthBundle {
            access_token: grant.access_token,
            refresh_token,
            user_id: user.user_id,
            username: user.name,
            client_id: self.oauth.client_id().to_owned(),
            expires_at,
        })
    }
}

pub(crate) fn expiry_after(expires_in: Option<u64>) -> Result<OffsetDateTime, PlatformError> {
    let lifetime =
        i64::try_from(expires_in.unwrap_or(DEFAULT_ACCESS_TOKEN_LIFETIME_SECS)).unwrap_or(i64::MAX);
    OffsetDateTime::now_utc()
        .checked_add(time::Duration::seconds(lifetime))
        .ok_or_else(|| malformed(LIFETIME_OUT_OF_RANGE))
}

#[derive(Debug, Deserialize)]
struct UserRecord {
    user_id: u64,
    name: String,
}

#[derive(Debug, Deserialize)]
struct UsersResponse {
    data: Vec<UserRecord>,
}

async fn fetch_user_info(api: &Gateway, access_token: &str) -> Result<UserRecord, PlatformError> {
    let request = authorized(
        GatewayRequest::get(KICK_USERS_PATH),
        access_token,
        KICK_USERS_PATH,
    );
    let response = api.send(request).await.map_err(gateway_error)?;
    let parsed: UsersResponse = response.json().map_err(malformed)?;
    parsed
        .data
        .into_iter()
        .next()
        .ok_or_else(|| PlatformError::MalformedResponse {
            reason: EMPTY_USERS.to_owned(),
        })
}

pub const KICK_CLIENT_ID_ENV: &str = "FORGE_KICK_CLIENT_ID";
pub const KICK_CLIENT_SECRET_ENV: &str = "FORGE_KICK_CLIENT_SECRET";

pub fn client_credentials() -> Option<(String, Secret)> {
    let client_id = resolve_credential(
        std::env::var(KICK_CLIENT_ID_ENV).ok().as_deref(),
        option_env!("FORGE_KICK_CLIENT_ID"),
    )?;
    let client_secret = resolve_credential(
        std::env::var(KICK_CLIENT_SECRET_ENV).ok().as_deref(),
        option_env!("FORGE_KICK_CLIENT_SECRET"),
    )?;
    Some((client_id, Secret::new(client_secret)))
}

fn resolve_credential(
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

    use forge_platform_core::PlatformEndpoints;
    use reqwest::StatusCode;
    use rstest::rstest;
    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::test_support::{
        CapturingPublisher, OAUTH_CLIENT_SECRET, api_at, api_limited_by, api_with, endpoints_at,
        exhausted_limiter, granting_limiter, oauth_client_at, oauth_client_over, unreachable_api,
        unreachable_oauth_client,
    };

    const ACCESS_TOKEN: &str = "kick-access-token-secret-5d";
    const REQUEST_FAIL_KIND: &str = "request.fail";

    static CALLBACK_PORT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn query_param(auth_url: &str, key: &str) -> String {
        reqwest::Url::parse(auth_url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == key)
            .unwrap()
            .1
            .into_owned()
    }

    fn deliver_callback(auth_url: &str, code: &str) {
        let url = format!(
            "{}?code={code}&state={}",
            query_param(auth_url, "redirect_uri"),
            query_param(auth_url, "state")
        );
        tokio::spawn(async move { reqwest::Client::new().get(&url).send().await });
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

    async fn mount(server: &MockServer, verb: &str, route: &str, reply: ResponseTemplate) {
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(reply)
            .mount(server)
            .await;
    }

    fn token_grant(body: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(body)
    }

    fn one_user() -> ResponseTemplate {
        ResponseTemplate::new(StatusCode::OK.as_u16())
            .set_body_json(json!({ "data": [{ "user_id": 7, "name": "streamer" }] }))
    }

    async fn sign_in_against(
        oauth: &MockServer,
        api: &MockServer,
    ) -> Result<KickAuthBundle, PlatformError> {
        let endpoints = endpoints_at(&[
            (crate::endpoint_surfaces::KICK_OAUTH, &oauth.uri()),
            (crate::endpoint_surfaces::KICK_PUBLIC_API, &api.uri()),
        ]);
        let mut flow = KickAuthFlow::with_callback_port(
            oauth_client_over(&endpoints, granting_limiter()),
            api_at(&api.uri()),
            None,
        );
        let auth_url = flow.start().await.unwrap().auth_url;
        assert!(
            auth_url.starts_with(&format!("{}/authorize?", oauth.uri())),
            "{auth_url}"
        );
        deliver_callback(&auth_url, "code123");
        flow.wait_for_authorization(Duration::from_secs(30)).await
    }

    mod sign_in {
        use super::*;

        #[tokio::test]
        async fn routes_token_post_to_oauth_host_with_users_lookup_on_api_host() {
            let oauth = MockServer::start().await;
            let api = MockServer::start().await;
            mount(
                &oauth,
                "POST",
                "/token",
                token_grant(
                    json!({ "access_token": "acc", "refresh_token": "ref", "expires_in": 3600 }),
                ),
            )
            .await;
            Mock::given(method("GET"))
                .and(path("/users"))
                .and(header("authorization", "Bearer acc"))
                .respond_with(one_user())
                .mount(&api)
                .await;

            let bundle = sign_in_against(&oauth, &api).await.unwrap();

            assert_eq!(
                (
                    bundle.user_id,
                    bundle.username.as_str(),
                    bundle.refresh_token.expose(),
                    routes_of(&oauth).await,
                    routes_of(&api).await
                ),
                (
                    7,
                    "streamer",
                    "ref",
                    vec![("POST".to_owned(), "/token".to_owned())],
                    vec![("GET".to_owned(), "/users".to_owned())]
                )
            );
        }

        #[tokio::test]
        async fn fails_before_user_lookup_without_refresh_token() {
            let oauth = MockServer::start().await;
            let api = MockServer::start().await;
            mount(
                &oauth,
                "POST",
                "/token",
                token_grant(json!({ "access_token": "acc", "expires_in": 3600 })),
            )
            .await;
            mount(&api, "GET", "/users", one_user()).await;

            let outcome = sign_in_against(&oauth, &api).await;

            assert!(
                matches!(outcome, Err(PlatformError::Auth { .. }))
                    && routes_of(&api).await.is_empty(),
                "{:?}",
                outcome.err()
            );
        }

        #[tokio::test]
        async fn fails_as_malformed_when_grant_lifetime_overflows_calendar() {
            let oauth = MockServer::start().await;
            let api = MockServer::start().await;
            mount(
                &oauth,
                "POST",
                "/token",
                token_grant(
                    json!({ "access_token": "acc", "refresh_token": "ref", "expires_in": u64::MAX }),
                ),
            )
            .await;
            mount(&api, "GET", "/users", one_user()).await;

            let outcome = sign_in_against(&oauth, &api).await;

            assert!(
                matches!(outcome, Err(PlatformError::MalformedResponse { .. })),
                "{:?}",
                outcome.err()
            );
        }

        #[tokio::test]
        async fn fails_as_network_when_oauth_host_is_unreachable() {
            let mut flow = KickAuthFlow::with_callback_port(
                unreachable_oauth_client(),
                unreachable_api(),
                None,
            );
            let auth_url = flow.start().await.unwrap().auth_url;
            deliver_callback(&auth_url, "code123");

            let outcome = flow.wait_for_authorization(Duration::from_secs(30)).await;

            assert!(
                matches!(outcome, Err(PlatformError::Network { .. })),
                "{:?}",
                outcome.err()
            );
        }

        #[tokio::test]
        async fn flow_reuses_manager_oauth_client_with_its_api_gateway() {
            let oauth = MockServer::start().await;
            let api = MockServer::start().await;
            mount(&api, "GET", "/users", one_user()).await;
            let manager = Arc::new(KickCredentialsManager::new(
                Arc::new(forge_storage::credentials::MockCredentialsRepo::new()),
                oauth_client_at(&oauth.uri()),
                api_at(&api.uri()),
            ));
            let flow = KickSignIn::new(manager).flow();

            let user = fetch_user_info(&flow.api, ACCESS_TOKEN).await.unwrap();

            assert_eq!(
                (user.user_id, flow.oauth.authorize_endpoint().to_owned()),
                (7, format!("{}/authorize", oauth.uri()))
            );
        }
    }

    mod start {
        use super::*;

        #[tokio::test]
        async fn builds_authorize_url_with_redirect_quirk() {
            let _port = CALLBACK_PORT_LOCK.lock().await;
            let defaults = PlatformEndpoints::default();
            let mut flow = KickAuthFlow::new(
                oauth_client_over(&defaults, granting_limiter()),
                unreachable_api(),
            );
            let url = flow.start().await.unwrap().auth_url;
            let redirect_pos = url.find("redirect=127.0.0.1").unwrap();
            let redirect_uri_pos = url.find("redirect_uri=").unwrap();
            assert!(
                url.starts_with(KICK_AUTHORIZE_ENDPOINT)
                    && !url.contains(OAUTH_CLIENT_SECRET)
                    && redirect_pos < redirect_uri_pos
                    && reqwest::Url::parse(&query_param(&url, "redirect_uri"))
                        .unwrap()
                        .port()
                        == Some(KICK_OAUTH_CALLBACK_PORT),
                "{url}"
            );
        }
    }

    mod expiry_after {
        use super::*;

        #[test]
        fn uses_default_lifetime_when_missing() {
            let lifetime = time::Duration::seconds(DEFAULT_ACCESS_TOKEN_LIFETIME_SECS as i64);
            let before = OffsetDateTime::now_utc();
            let missing = expiry_after(None).unwrap();
            let after = OffsetDateTime::now_utc();
            assert!(missing >= before + lifetime && missing <= after + lifetime);
        }

        #[test]
        fn adds_given_lifetime() {
            let before = OffsetDateTime::now_utc();
            let in_two_hours = expiry_after(Some(7200)).unwrap();
            let after = OffsetDateTime::now_utc();
            assert!(
                in_two_hours >= before + time::Duration::hours(2)
                    && in_two_hours <= after + time::Duration::hours(2)
            );
        }

        #[rstest]
        #[case::u64_max(u64::MAX)]
        #[case::i64_max(i64::MAX as u64)]
        #[case::past_i64_max(i64::MAX as u64 + 1)]
        fn rejects_overflowing_lifetime_as_malformed(#[case] overflowing: u64) {
            assert!(matches!(
                expiry_after(Some(overflowing)),
                Err(PlatformError::MalformedResponse { .. })
            ));
        }
    }

    mod scopes {
        use super::*;

        #[rstest]
        #[case::chat_write("chat:write")]
        #[case::moderation_ban("moderation:ban")]
        #[case::moderation_chat_message_manage("moderation:chat_message:manage")]
        #[case::channel_write("channel:write")]
        #[case::channel_rewards_read("channel:rewards:read")]
        #[case::channel_rewards_write("channel:rewards:write")]
        fn include_official_api_scope(#[case] required: &str) {
            assert!(KICK_SCOPES.contains(&required));
        }
    }

    mod client_credentials {
        use super::*;

        #[rstest]
        #[case::runtime_over_compile(Some("runtime_id"), Some("compile_id"), Some("runtime_id"))]
        #[case::compile_without_runtime(None, Some("compile_id"), Some("compile_id"))]
        #[case::compile_over_empty_runtime(Some(""), Some("compile_id"), Some("compile_id"))]
        #[case::none_for_empty_compile(None, Some(""), None)]
        #[case::none_for_empty_runtime(Some(""), None, None)]
        #[case::none_without_values(None, None, None)]
        fn prefer_non_empty_runtime_then_non_empty_compile_value(
            #[case] runtime: Option<&str>,
            #[case] compile: Option<&'static str>,
            #[case] expected: Option<&str>,
        ) {
            assert_eq!(resolve_credential(runtime, compile).as_deref(), expected);
        }
    }

    mod fetch_user_info {
        use super::*;

        #[tokio::test]
        async fn resolves_first_user_with_bearer() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/users"))
                .and(header("authorization", format!("Bearer {ACCESS_TOKEN}")))
                .respond_with(
                    ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(json!({
                        "data": [{ "user_id": 99, "name": "kick_streamer" }, { "user_id": 1, "name": "other" }]
                    })),
                )
                .mount(&server)
                .await;

            let user = super::super::fetch_user_info(&api_at(&server.uri()), ACCESS_TOKEN)
                .await
                .unwrap();

            assert_eq!((user.user_id, user.name.as_str()), (99, "kick_streamer"));
        }

        #[tokio::test]
        async fn keeps_unauthorized_as_http_status() {
            let server = MockServer::start().await;
            mount(
                &server,
                "GET",
                "/users",
                ResponseTemplate::new(StatusCode::UNAUTHORIZED.as_u16()),
            )
            .await;

            let error = super::super::fetch_user_info(&api_at(&server.uri()), ACCESS_TOKEN)
                .await
                .unwrap_err();

            assert!(
                matches!(error, PlatformError::Http { status, .. } if status == StatusCode::UNAUTHORIZED.as_u16()),
                "{error:?}"
            );
        }

        #[rstest]
        #[case::empty_data(
            ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(json!({ "data": [] }))
        )]
        #[case::undecodable_body(
            ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_string("<html/>")
        )]
        #[tokio::test]
        async fn reports_unusable_success_as_malformed(#[case] reply: ResponseTemplate) {
            let server = MockServer::start().await;
            mount(&server, "GET", "/users", reply).await;

            let error = super::super::fetch_user_info(&api_at(&server.uri()), ACCESS_TOKEN)
                .await
                .unwrap_err();

            assert!(
                matches!(error, PlatformError::MalformedResponse { .. }),
                "{error:?}"
            );
        }

        #[tokio::test]
        async fn refuses_without_request_when_budget_is_exhausted() {
            let server = MockServer::start().await;
            mount(&server, "GET", "/users", one_user()).await;

            let outcome = super::super::fetch_user_info(
                &api_limited_by(&server.uri(), exhausted_limiter()),
                ACCESS_TOKEN,
            )
            .await;

            assert!(
                matches!(outcome, Err(PlatformError::RateLimitExhausted))
                    && routes_of(&server).await.is_empty(),
                "{:?}",
                outcome.err()
            );
        }

        #[tokio::test]
        async fn publishes_users_request_fail_without_token() {
            let server = MockServer::start().await;
            mount(
                &server,
                "GET",
                "/users",
                ResponseTemplate::new(StatusCode::UNAUTHORIZED.as_u16())
                    .set_body_string(format!("bad token {ACCESS_TOKEN}")),
            )
            .await;
            let bus = Arc::new(CapturingPublisher::default());
            let api = api_with(&server.uri(), granting_limiter(), bus.clone());

            let error = super::super::fetch_user_info(&api, ACCESS_TOKEN)
                .await
                .unwrap_err();

            let failures = bus.of_kind(REQUEST_FAIL_KIND);
            assert_eq!(failures.len(), 1);
            assert_eq!(
                (
                    failures[0].payload["endpoint"].as_str(),
                    failures[0].payload["status_code"].as_u64(),
                    failures[0].payload.to_string().contains(ACCESS_TOKEN),
                    format!("{error} {error:?}").contains(ACCESS_TOKEN)
                ),
                (Some("/users"), Some(401), false, false)
            );
        }
    }

    mod auth_bundle {
        use super::*;

        #[test]
        fn debug_output_omits_tokens() {
            let bundle = KickAuthBundle {
                access_token: OAuthToken::new("bundle-access-sentinel"),
                refresh_token: OAuthToken::new("bundle-refresh-sentinel"),
                user_id: 7,
                username: "streamer".to_owned(),
                client_id: "client".to_owned(),
                expires_at: OffsetDateTime::UNIX_EPOCH,
            };

            let rendered = format!("{bundle:?} {bundle:#?}");

            for secret in ["bundle-access-sentinel", "bundle-refresh-sentinel"] {
                assert!(!rendered.contains(secret), "leaked: {rendered}");
            }
        }
    }
}
