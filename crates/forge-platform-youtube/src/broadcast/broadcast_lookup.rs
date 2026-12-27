use std::fmt;

use forge_net::GatewayRequest;
use forge_platform_core::PlatformError;
use forge_types::Secret;
use tokio_util::sync::CancellationToken;

use crate::api::data_api::{DataApiError, YouTubeDataApi, malformed};
use crate::api::quota_state::BROADCAST_COST;
use crate::broadcast::broadcast_target::fetch_earliest_upcoming_id;
use crate::chat::chat_poller::MISSING_SCOPE;

pub(crate) const BROADCASTS_PATH: &str = "/liveBroadcasts";

use forge_platform_core::TokenSource;

pub(crate) struct ActiveBroadcast {
    pub(crate) live_chat_id: String,
    pub(crate) broadcast_id: String,
    pub(crate) title: String,
}

pub(crate) enum LookupFailure {
    Api(DataApiError),
    Malformed(PlatformError),
}

pub(crate) async fn fetch_active_broadcast(
    api: &YouTubeDataApi,
    token: &str,
    cancel: Option<&CancellationToken>,
) -> Result<Option<ActiveBroadcast>, LookupFailure> {
    let mut request = GatewayRequest::get(BROADCASTS_PATH)
        .label(BROADCASTS_PATH)
        .bearer(Secret::new(token))
        .query("part", "snippet,contentDetails")
        .query("broadcastStatus", "active")
        .query("broadcastType", "all");
    if let Some(cancel) = cancel {
        request = request.cancel_on(cancel.clone());
    }
    let body: serde_json::Value = api
        .send(BROADCAST_COST, request)
        .await
        .map_err(LookupFailure::Api)?
        .json()
        .map_err(|error| LookupFailure::Malformed(malformed(error)))?;
    Ok(active_broadcast_of(&body))
}

fn active_broadcast_of(body: &serde_json::Value) -> Option<ActiveBroadcast> {
    let item = body.get("items")?.as_array()?.first()?;
    let snippet = item.get("snippet")?;
    Some(ActiveBroadcast {
        live_chat_id: snippet.get("liveChatId")?.as_str()?.to_owned(),
        broadcast_id: item.get("id")?.as_str()?.to_owned(),
        title: snippet
            .get("title")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned(),
    })
}

#[derive(Clone)]
pub(crate) struct BroadcastLookup {
    api: YouTubeDataApi,
    access_token_source: TokenSource,
}

impl BroadcastLookup {
    pub(crate) fn new(api: YouTubeDataApi, access_token_source: TokenSource) -> Self {
        Self {
            api,
            access_token_source,
        }
    }

    pub(crate) async fn earliest_upcoming_id(&self) -> Result<Option<String>, PlatformError> {
        let token = (self.access_token_source)().await?;
        fetch_earliest_upcoming_id(&self.api, &token)
            .await
            .map_err(|failure| match failure {
                LookupFailure::Api(error) => error.into_platform_error(MISSING_SCOPE),
                LookupFailure::Malformed(error) => error,
            })
    }

    pub(crate) async fn active(&self) -> Result<Option<ActiveBroadcast>, PlatformError> {
        let token = (self.access_token_source)().await?;
        fetch_active_broadcast(&self.api, &token, None)
            .await
            .map_err(|failure| match failure {
                LookupFailure::Api(error) => error.into_platform_error(MISSING_SCOPE),
                LookupFailure::Malformed(error) => error,
            })
    }
}

impl fmt::Debug for BroadcastLookup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BroadcastLookup")
    }
}

#[cfg(test)]
mod tests {

    use reqwest::StatusCode;
    use serde_json::json;
    use std::sync::Arc;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use rstest::rstest;

    use super::*;
    use crate::api::quota_state::SharedQuota;
    use crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle;
    use crate::broadcast::live_chat_id::LiveChatIdHandle;
    use crate::chat::send_chat::YouTubeSendChat;
    use crate::endpoints_test_support::{data_api_charging, unreachable_data_api, used_today};

    fn token_source() -> TokenSource {
        Arc::new(|| Box::pin(async { Ok("test-token".to_owned()) }))
    }

    fn live_broadcast() -> serde_json::Value {
        json!({
            "items": [{
                "id": "broadcast-1",
                "snippet": { "liveChatId": "chat-1", "title": "Live" }
            }]
        })
    }

    async fn answering(reply: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(BROADCASTS_PATH))
            .and(query_param("broadcastStatus", "active"))
            .and(header("authorization", "Bearer test-token"))
            .respond_with(reply)
            .mount(&server)
            .await;
        server
    }

    fn lookup_on(server: &MockServer, quota: &SharedQuota) -> BroadcastLookup {
        BroadcastLookup::new(
            data_api_charging(&server.uri(), quota.clone()),
            token_source(),
        )
    }

    fn chat_handle(lookup: BroadcastLookup) -> LiveChatIdHandle {
        let handle = LiveChatIdHandle::new();
        handle.fall_back_to(lookup);
        handle
    }

    const INTERNAL: u16 = StatusCode::INTERNAL_SERVER_ERROR.as_u16();

    #[derive(Clone, Copy)]
    enum Handle {
        Chat,
        Broadcast,
    }

    impl Handle {
        async fn resolve_through(
            self,
            lookup: Option<BroadcastLookup>,
        ) -> Result<Option<String>, PlatformError> {
            match (self, lookup) {
                (Self::Chat, Some(lookup)) => chat_handle(lookup).resolve().await,
                (Self::Chat, None) => LiveChatIdHandle::new().resolve().await,
                (Self::Broadcast, Some(lookup)) => broadcast_handle(lookup).resolve().await,
                (Self::Broadcast, None) => ActiveBroadcastIdHandle::new().resolve().await,
            }
        }
    }

    fn item(value: serde_json::Value) -> serde_json::Value {
        json!({ "items": [value] })
    }

    fn broadcast_handle(lookup: BroadcastLookup) -> ActiveBroadcastIdHandle {
        let handle = ActiveBroadcastIdHandle::new();
        handle.fall_back_to(lookup);
        handle
    }

    mod resolve {
        use super::*;

        #[rstest]
        #[case::chat_handle(Handle::Chat, "chat-1")]
        #[case::broadcast_handle(Handle::Broadcast, "broadcast-1")]
        #[tokio::test]
        async fn looks_up_and_charges_when_cell_is_empty(
            #[case] kind: Handle,
            #[case] expected: &str,
        ) {
            let server = answering(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(live_broadcast()),
            )
            .await;
            let quota = SharedQuota::default();

            let resolved = kind.resolve_through(Some(lookup_on(&server, &quota))).await;

            assert_eq!(
                (resolved.unwrap().as_deref(), used_today(&quota).await),
                (Some(expected), BROADCAST_COST)
            );
        }

        #[tokio::test]
        async fn answers_from_cell_without_request_when_filled() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .expect(0)
                .mount(&server)
                .await;
            let quota = SharedQuota::default();
            let chat = chat_handle(lookup_on(&server, &quota));
            let broadcast = broadcast_handle(lookup_on(&server, &quota));
            chat.set(Some("cached-chat".to_owned()));
            broadcast.set(Some("cached-broadcast".to_owned()));

            let resolved = (
                chat.resolve().await.unwrap(),
                broadcast.resolve().await.unwrap(),
            );

            assert_eq!(
                resolved,
                (
                    Some("cached-chat".to_owned()),
                    Some("cached-broadcast".to_owned())
                )
            );
            assert_eq!(used_today(&quota).await, 0);
        }
        #[rstest]
        #[case::chat_handle(Handle::Chat)]
        #[case::broadcast_handle(Handle::Broadcast)]
        #[tokio::test]
        async fn is_none_when_cell_is_empty_without_lookup(#[case] kind: Handle) {
            assert_eq!(kind.resolve_through(None).await.unwrap(), None);
        }

        #[tokio::test]
        async fn is_none_and_charged_when_no_broadcast_is_active() {
            let server = answering(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(json!({ "items": [] })),
            )
            .await;
            let quota = SharedQuota::default();

            let resolved = chat_handle(lookup_on(&server, &quota)).resolve().await;

            assert_eq!(resolved.unwrap(), None);
            assert_eq!(used_today(&quota).await, BROADCAST_COST);
        }
        #[rstest]
        #[case::server_error(
            ResponseTemplate::new(INTERNAL),
            |e: &PlatformError| matches!(e, PlatformError::Http { status: INTERNAL, .. })
        )]
        #[case::unreadable_body(
            ResponseTemplate::new(StatusCode::OK).set_body_string("not json"),
            |e: &PlatformError| matches!(e, PlatformError::MalformedResponse { .. })
        )]
        #[tokio::test]
        async fn surfaces_lookup_error(
            #[case] reply: ResponseTemplate,
            #[case] expected: fn(&PlatformError) -> bool,
        ) {
            let server = answering(reply).await;
            let quota = SharedQuota::default();

            let error = chat_handle(lookup_on(&server, &quota))
                .resolve()
                .await
                .unwrap_err();

            assert!(expected(&error), "{error:?}");
        }

        #[tokio::test]
        async fn stops_before_charge_when_token_fails() {
            let quota = SharedQuota::default();
            let failing: TokenSource = Arc::new(|| {
                Box::pin(async {
                    Err(PlatformError::Auth {
                        reason: "signed out".to_owned(),
                    })
                })
            });
            let lookup = BroadcastLookup::new(
                data_api_charging("http://127.0.0.1:0", quota.clone()),
                failing,
            );

            let error = chat_handle(lookup).resolve().await.unwrap_err();

            assert!(matches!(error, PlatformError::Auth { .. }), "{error:?}");
            assert_eq!(used_today(&quota).await, 0);
        }
    }

    mod active_broadcast_of {
        use super::*;

        #[rstest]
        #[case::no_items_key(json!({}), false)]
        #[case::empty_items(json!({ "items": [] }), false)]
        #[case::no_snippet(item(json!({ "id": "b" })), false)]
        #[case::no_live_chat(item(json!({ "id": "b", "snippet": { "title": "t" } })), false)]
        #[case::no_id(item(json!({ "snippet": { "liveChatId": "c" } })), false)]
        #[case::no_title(item(json!({ "id": "b", "snippet": { "liveChatId": "c" } })), true)]
        fn requires_id_and_live_chat_id(#[case] body: serde_json::Value, #[case] found: bool) {
            assert_eq!(active_broadcast_of(&body).is_some(), found);
        }
    }

    mod send {
        use super::*;

        #[tokio::test]
        async fn posts_to_looked_up_live_chat_when_cell_is_empty() {
            let server = answering(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(live_broadcast()),
            )
            .await;
            Mock::given(method("POST"))
                .and(path("/liveChat/messages"))
                .and(wiremock::matchers::body_partial_json(
                    json!({ "snippet": { "liveChatId": "chat-1" } }),
                ))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({})),
                )
                .expect(1)
                .mount(&server)
                .await;
            let quota = SharedQuota::default();
            let sender = YouTubeSendChat::new(
                data_api_charging(&server.uri(), quota.clone()),
                token_source(),
                chat_handle(lookup_on(&server, &quota)),
            );

            sender.send("hello").await.unwrap();

            server.verify().await;
        }

        #[tokio::test]
        async fn is_unsupported_when_no_broadcast_is_active() {
            let server = answering(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(json!({ "items": [] })),
            )
            .await;
            let quota = SharedQuota::default();
            let sender = YouTubeSendChat::new(
                unreachable_data_api(),
                token_source(),
                chat_handle(lookup_on(&server, &quota)),
            );

            let error = sender.send("hello").await.unwrap_err();

            assert!(
                matches!(error.cause(), PlatformError::Unsupported { .. }),
                "{error:?}"
            );
        }
    }
}
