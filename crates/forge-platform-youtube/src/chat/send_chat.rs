use forge_net::{GatewayRequest, GatewayResponse};
use forge_platform_core::TokenSource;
use forge_platform_core::{ChatSendFailure, ChatSendOutcome, PlatformError, SentChat};
use forge_types::Secret;
use serde::Deserialize;

use crate::api::data_api::{DataApiError, YouTubeDataApi, json_body};
use crate::broadcast::live_chat_id::LiveChatIdHandle;

const SEND_COST: u32 = 20;
const DELETE_COST: u32 = 20;
const POLL_COST: u32 = 20;
const MESSAGES_PATH: &str = "/liveChat/messages";
const MISSING_SCOPE: &str = "chat write scope missing";

#[derive(Deserialize)]
struct InsertedMessage {
    id: Option<String>,
}

pub struct YouTubeSendChat {
    api: YouTubeDataApi,
    access_token_source: TokenSource,
    live_chat_id: LiveChatIdHandle,
}

impl YouTubeSendChat {
    pub fn new(
        api: YouTubeDataApi,
        access_token_source: TokenSource,
        live_chat_id: LiveChatIdHandle,
    ) -> Self {
        Self {
            api,
            access_token_source,
            live_chat_id,
        }
    }

    pub async fn delete(&self, message_id: &str) -> Result<(), PlatformError> {
        let token = (self.access_token_source)().await?;
        let request = GatewayRequest::delete(MESSAGES_PATH)
            .label(MESSAGES_PATH)
            .bearer(Secret::new(token))
            .query("id", message_id);
        self.dispatch(DELETE_COST, request).await.map(drop)
    }

    pub async fn send(&self, body: &str) -> ChatSendOutcome {
        let request = self
            .message_insert(body)
            .await
            .map_err(ChatSendFailure::before_hand_off)?;
        self.api
            .send(SEND_COST, request)
            .await
            .map(|inserted| sent_chat(&inserted))
            .map_err(send_failure)
    }

    async fn message_insert(&self, body: &str) -> Result<GatewayRequest, PlatformError> {
        let token = (self.access_token_source)().await?;
        let live_chat_id =
            self.live_chat_id
                .resolve()
                .await?
                .ok_or_else(|| PlatformError::Unsupported {
                    feature: "send chat - no active YouTube broadcast".to_owned(),
                })?;

        let payload = serde_json::json!({
            "snippet": {
                "liveChatId": live_chat_id,
                "type": "textMessageEvent",
                "textMessageDetails": { "messageText": body }
            }
        });
        insert_request(&payload, token)
    }

    pub(crate) async fn create_poll(
        &self,
        question: &str,
        options: &[String],
    ) -> Result<(), PlatformError> {
        let live_chat_id =
            self.live_chat_id
                .resolve()
                .await?
                .ok_or_else(|| PlatformError::Unsupported {
                    feature: "create poll - no active YouTube broadcast".to_owned(),
                })?;

        let option_objects: Vec<serde_json::Value> = options
            .iter()
            .map(|o| serde_json::json!({ "optionText": o }))
            .collect();
        let payload = serde_json::json!({
            "snippet": {
                "liveChatId": live_chat_id,
                "type": "pollEvent",
                "pollDetails": {
                    "metadata": {
                        "questionText": question,
                        "options": option_objects,
                    }
                }
            }
        });
        let token = (self.access_token_source)().await?;
        let request = insert_request(&payload, token)?;
        self.dispatch(POLL_COST, request).await.map(drop)
    }

    async fn dispatch(
        &self,
        cost: u32,
        request: GatewayRequest,
    ) -> Result<GatewayResponse, PlatformError> {
        self.api
            .send(cost, request)
            .await
            .map_err(|e| e.into_platform_error(MISSING_SCOPE))
    }
}

fn insert_request(
    payload: &serde_json::Value,
    token: String,
) -> Result<GatewayRequest, PlatformError> {
    Ok(GatewayRequest::post(MESSAGES_PATH)
        .label(MESSAGES_PATH)
        .bearer(Secret::new(token))
        .query("part", "snippet")
        .body(json_body(payload)?))
}

fn send_failure(error: DataApiError) -> ChatSendFailure {
    match &error {
        DataApiError::QuotaExhausted => {
            ChatSendFailure::before_hand_off(error.into_platform_error(MISSING_SCOPE))
        }
        DataApiError::Gateway(failure) => {
            let failure = failure.clone();
            ChatSendFailure::dispatch_failed(&failure, error.into_platform_error(MISSING_SCOPE))
        }
    }
}

fn sent_chat(inserted: &GatewayResponse) -> SentChat {
    SentChat {
        sent_as: None,
        message_id: inserted
            .json::<InsertedMessage>()
            .ok()
            .and_then(|message| message.id),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::api::quota_state::SharedQuota;
    use crate::endpoints_test_support::{data_api_charging, unreachable_data_api, used_today};
    use forge_events::FailedDelivery;
    use forge_platform_core::PlatformError;
    use futures::future::BoxFuture;
    use reqwest::StatusCode;
    use serde_json::json;
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn token_source()
    -> Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync> {
        Arc::new(|| Box::pin(async { Ok("test-token".to_owned()) }))
    }

    fn live_chat(id: Option<&str>) -> LiveChatIdHandle {
        let handle = LiveChatIdHandle::new();
        handle.set(id.map(ToOwned::to_owned));
        handle
    }

    fn sender_on(server: &MockServer, quota: &SharedQuota) -> YouTubeSendChat {
        YouTubeSendChat::new(
            data_api_charging(&server.uri(), quota.clone()),
            token_source(),
            live_chat(Some("lc-test")),
        )
    }

    fn google_refusal(reason: &str) -> ResponseTemplate {
        let forbidden = StatusCode::FORBIDDEN.as_u16();
        ResponseTemplate::new(forbidden).set_body_json(json!({
            "error": { "code": forbidden, "errors": [{ "reason": reason }] }
        }))
    }

    #[tokio::test]
    async fn send_and_create_poll_are_unsupported_without_a_live_chat() {
        let sender = YouTubeSendChat::new(unreachable_data_api(), token_source(), live_chat(None));

        let send = sender.send("hello").await.unwrap_err();
        let poll = sender
            .create_poll("Q?", &["A".to_owned(), "B".to_owned()])
            .await
            .unwrap_err();

        assert!(
            matches!(
                (send.cause(), &poll),
                (
                    PlatformError::Unsupported { .. },
                    PlatformError::Unsupported { .. }
                )
            ),
            "{send} / {poll}"
        );
    }

    fn failing_token(error: fn() -> PlatformError) -> TokenSource {
        Arc::new(move || Box::pin(async move { Err(error()) }))
    }

    async fn inserts_seen(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| {
                request.method.as_str() == "POST" && request.url.path() == MESSAGES_PATH
            })
            .count()
    }

    fn live_chat_looked_up_on(server: &MockServer) -> LiveChatIdHandle {
        let handle = LiveChatIdHandle::new();
        handle.fall_back_to(crate::broadcast::broadcast_lookup::BroadcastLookup::new(
            data_api_charging(&server.uri(), SharedQuota::default()),
            token_source(),
        ));
        handle
    }

    #[tokio::test]
    async fn a_send_stopped_before_the_insert_is_not_delivered_and_posts_nothing() {
        for label in [
            "no live chat",
            "no access token",
            "broadcast lookup failed",
            "local quota spent",
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path(crate::broadcast::broadcast_lookup::BROADCASTS_PATH))
                .respond_with(ResponseTemplate::new(
                    StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                ))
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path(MESSAGES_PATH))
                .respond_with(ResponseTemplate::new(StatusCode::OK.as_u16()))
                .mount(&server)
                .await;
            let quota = SharedQuota::default();
            let api = data_api_charging(&server.uri(), quota.clone());
            let sender = match label {
                "no live chat" => YouTubeSendChat::new(api, token_source(), live_chat(None)),
                "no access token" => YouTubeSendChat::new(
                    api,
                    failing_token(|| PlatformError::Network {
                        reason: "token refresh failed".to_owned(),
                    }),
                    live_chat(Some("lc-test")),
                ),
                "broadcast lookup failed" => {
                    YouTubeSendChat::new(api, token_source(), live_chat_looked_up_on(&server))
                }
                _ => {
                    quota.exhaustion().latch(time::OffsetDateTime::now_utc());
                    YouTubeSendChat::new(api, token_source(), live_chat(Some("lc-test")))
                }
            };

            let delivery = sender.send("hello").await.unwrap_err().delivery();

            assert_eq!(
                (delivery, inserts_seen(&server).await),
                (FailedDelivery::NotDelivered, 0),
                "{label}"
            );
        }
    }

    #[tokio::test]
    async fn a_signed_out_send_requires_reauth_without_looking_up_the_broadcast() {
        let server = MockServer::start().await;
        let sender = YouTubeSendChat::new(
            data_api_charging(&server.uri(), SharedQuota::default()),
            failing_token(|| PlatformError::ReauthRequired {
                platform: "youtube".to_owned(),
            }),
            live_chat_looked_up_on(&server),
        );

        let failure = sender.send("hello").await.unwrap_err();
        let cause = failure.cause();

        assert!(
            matches!(cause, PlatformError::ReauthRequired { .. }),
            "{cause:?}"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_send_that_could_not_reach_the_api_is_unconfirmed() {
        let sender = YouTubeSendChat::new(
            unreachable_data_api(),
            token_source(),
            live_chat(Some("lc-test")),
        );

        let delivery = sender.send("hello").await.unwrap_err().delivery();

        assert_eq!(delivery, FailedDelivery::Unconfirmed);
    }

    #[tokio::test]
    async fn a_send_the_api_answered_takes_the_delivery_class_of_its_failure() {
        for (response, delivery) in [
            (
                ResponseTemplate::new(StatusCode::INTERNAL_SERVER_ERROR.as_u16()),
                FailedDelivery::Unconfirmed,
            ),
            (
                google_refusal("quotaExceeded"),
                FailedDelivery::NotDelivered,
            ),
            (
                ResponseTemplate::new(StatusCode::UNAUTHORIZED.as_u16()),
                FailedDelivery::NotDelivered,
            ),
            (
                ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16())
                    .insert_header(reqwest::header::RETRY_AFTER.as_str(), "30"),
                FailedDelivery::Unconfirmed,
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/liveChat/messages"))
                .respond_with(response)
                .mount(&server)
                .await;

            let error = sender_on(&server, &SharedQuota::default())
                .send("hi")
                .await
                .unwrap_err();

            assert_eq!(error.delivery(), delivery, "{error}");
        }
    }

    #[tokio::test]
    async fn send_posts_a_text_message_to_the_live_chat_and_charges_the_insert_cost() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/liveChat/messages"))
            .and(query_param("part", "snippet"))
            .and(body_json(json!({
                "snippet": {
                    "liveChatId": "lc-test",
                    "type": "textMessageEvent",
                    "textMessageDetails": { "messageText": "hello chat" }
                }
            })))
            .respond_with(
                ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(json!({"kind": "x"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let quota = SharedQuota::default();

        sender_on(&server, &quota).send("hello chat").await.unwrap();

        assert_eq!(used_today(&quota).await, SEND_COST);
    }

    #[tokio::test]
    async fn a_success_status_is_delivered_carrying_the_message_id_only_when_the_reply_names_one() {
        for (label, response, message_id) in [
            (
                "200 with an id",
                ResponseTemplate::new(StatusCode::OK.as_u16())
                    .set_body_json(json!({ "id": "m-1" })),
                Some("m-1"),
            ),
            (
                "201 with an id",
                ResponseTemplate::new(StatusCode::CREATED.as_u16())
                    .set_body_json(json!({ "id": "m-2" })),
                Some("m-2"),
            ),
            (
                "200 without an id",
                ResponseTemplate::new(StatusCode::OK.as_u16())
                    .set_body_json(json!({ "kind": "x" })),
                None,
            ),
            (
                "200 with an unreadable body",
                ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_string("not json"),
                None,
            ),
            (
                "204",
                ResponseTemplate::new(StatusCode::NO_CONTENT.as_u16()),
                None,
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(MESSAGES_PATH))
                .respond_with(response)
                .mount(&server)
                .await;

            let sent = sender_on(&server, &SharedQuota::default()).send("hi").await;

            assert_eq!(
                sent.map(|sent| sent.message_id).ok(),
                Some(message_id.map(ToOwned::to_owned)),
                "{label}"
            );
        }
    }

    #[tokio::test]
    async fn send_maps_a_google_quota_refusal_to_quota_exhausted() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/liveChat/messages"))
            .respond_with(google_refusal("quotaExceeded"))
            .mount(&server)
            .await;

        let err = sender_on(&server, &SharedQuota::default())
            .send("hi")
            .await
            .unwrap_err();

        assert!(
            matches!(err.cause(), PlatformError::QuotaExhausted),
            "{err}"
        );
    }

    #[tokio::test]
    async fn send_maps_a_missing_permission_refusal_to_auth_naming_the_chat_write_scope() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/liveChat/messages"))
            .respond_with(google_refusal("insufficientPermissions"))
            .mount(&server)
            .await;

        let err = sender_on(&server, &SharedQuota::default())
            .send("hi")
            .await
            .unwrap_err();

        assert!(
            matches!(err.cause(), PlatformError::Auth { reason } if reason == MISSING_SCOPE),
            "{err}"
        );
    }

    #[tokio::test]
    async fn delete_issues_delete_with_id_query_and_charges_delete_cost() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/liveChat/messages"))
            .and(query_param("id", "msg-xyz"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
            .expect(1)
            .mount(&server)
            .await;
        let quota = SharedQuota::default();

        sender_on(&server, &quota).delete("msg-xyz").await.unwrap();

        assert_eq!(used_today(&quota).await, DELETE_COST);
    }

    #[tokio::test]
    async fn create_poll_posts_poll_event_body_and_charges_quota() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/liveChat/messages"))
            .and(body_json(json!({
                "snippet": {
                    "liveChatId": "lc-test",
                    "type": "pollEvent",
                    "pollDetails": {
                        "metadata": {
                            "questionText": "Best pick?",
                            "options": [
                                { "optionText": "Red" },
                                { "optionText": "Blue" }
                            ]
                        }
                    }
                }
            })))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({"kind": "x"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let quota = SharedQuota::default();

        sender_on(&server, &quota)
            .create_poll("Best pick?", &["Red".to_owned(), "Blue".to_owned()])
            .await
            .unwrap();

        assert_eq!(used_today(&quota).await, POLL_COST);
    }
}
