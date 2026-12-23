use forge_events::FailedDelivery;
use forge_net::{GatewayRequest, GatewayResponse};
use forge_platform_core::PlatformError;
use forge_platform_core::TokenSource;
use forge_types::Secret;
use serde::Deserialize;

use crate::api::data_api::{YouTubeDataApi, json_body};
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

#[derive(Debug)]
pub struct ChatSendError {
    cause: PlatformError,
    delivery: FailedDelivery,
}

impl ChatSendError {
    fn before_request(cause: PlatformError) -> Self {
        Self {
            cause,
            delivery: FailedDelivery::NotDelivered,
        }
    }

    fn during_request(cause: PlatformError) -> Self {
        let delivery = cause.failed_delivery();
        Self { cause, delivery }
    }

    pub fn cause(&self) -> &PlatformError {
        &self.cause
    }

    pub fn delivery(&self) -> FailedDelivery {
        self.delivery
    }

    pub fn into_cause(self) -> PlatformError {
        self.cause
    }
}

impl std::fmt::Display for ChatSendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.cause.fmt(f)
    }
}

impl std::error::Error for ChatSendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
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

    pub async fn send(&self, body: &str) -> Result<Option<String>, ChatSendError> {
        let request = self
            .message_insert(body)
            .await
            .map_err(ChatSendError::before_request)?;
        let inserted = self
            .dispatch(SEND_COST, request)
            .await
            .map_err(ChatSendError::during_request)?;
        Ok(inserted
            .json::<InsertedMessage>()
            .ok()
            .and_then(|message| message.id))
    }

    async fn message_insert(&self, body: &str) -> Result<GatewayRequest, PlatformError> {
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
        self.insert_request(&payload).await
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
        self.insert(POLL_COST, &payload).await.map(drop)
    }

    async fn insert(
        &self,
        cost: u32,
        payload: &serde_json::Value,
    ) -> Result<GatewayResponse, PlatformError> {
        let request = self.insert_request(payload).await?;
        self.dispatch(cost, request).await
    }

    async fn insert_request(
        &self,
        payload: &serde_json::Value,
    ) -> Result<GatewayRequest, PlatformError> {
        let body = json_body(payload)?;
        let token = (self.access_token_source)().await?;
        Ok(GatewayRequest::post(MESSAGES_PATH)
            .label(MESSAGES_PATH)
            .bearer(Secret::new(token))
            .query("part", "snippet")
            .body(body))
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::api::quota_state::SharedQuota;
    use crate::endpoints_test_support::{data_api_charging, unreachable_data_api, used_today};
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

        let send = sender.send("hello").await.unwrap_err().into_cause();
        let poll = sender
            .create_poll("Q?", &["A".to_owned(), "B".to_owned()])
            .await
            .unwrap_err();

        assert!(
            matches!(
                (&send, &poll),
                (
                    PlatformError::Unsupported { .. },
                    PlatformError::Unsupported { .. }
                )
            ),
            "{send} / {poll}"
        );
    }

    #[tokio::test]
    async fn a_send_that_never_left_forge_is_not_delivered() {
        let failing_token: TokenSource = Arc::new(|| {
            Box::pin(async {
                Err(PlatformError::Network {
                    reason: "token refresh failed".to_owned(),
                })
            })
        });
        for (label, sender) in [
            (
                "no live chat",
                YouTubeSendChat::new(unreachable_data_api(), token_source(), live_chat(None)),
            ),
            (
                "no access token",
                YouTubeSendChat::new(
                    unreachable_data_api(),
                    failing_token,
                    live_chat(Some("lc-test")),
                ),
            ),
        ] {
            let error = sender.send("hello").await.unwrap_err();

            assert_eq!(error.delivery(), FailedDelivery::NotDelivered, "{label}");
        }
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
    async fn send_accepts_any_success_status() {
        for status in [StatusCode::OK, StatusCode::CREATED, StatusCode::NO_CONTENT] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/liveChat/messages"))
                .respond_with(ResponseTemplate::new(status.as_u16()))
                .mount(&server)
                .await;

            let result = sender_on(&server, &SharedQuota::default()).send("hi").await;

            assert!(result.is_ok(), "{status}: {result:?}");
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
            .unwrap_err()
            .into_cause();

        assert!(matches!(err, PlatformError::QuotaExhausted), "{err}");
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
            .unwrap_err()
            .into_cause();

        assert!(
            matches!(&err, PlatformError::Auth { reason } if reason == MISSING_SCOPE),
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
