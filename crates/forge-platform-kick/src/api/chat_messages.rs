use forge_net::{Gateway, GatewayRequest, GatewayResponse};
use forge_platform_core::{ChatSendFailure, ChatSendOutcome, PlatformError, SentChat, SentFlag};
use serde::Deserialize;

use crate::gateway::{RefusalReasons, authorized, json_body, malformed, platform_error};

const CHAT_PATH: &str = "/chat";
const SEND_LABEL: &str = "/chat";
const DELETE_LABEL: &str = "/chat/{message_id}";
const NOT_SENT_REASON: &str = "send-chat answered is_sent false";
const SENT_FLAG_MISSING: &str = "send-chat answer carries no boolean is_sent";

const SEND_REFUSALS: RefusalReasons = RefusalReasons {
    unauthorized: "send-chat token rejected (401)",
    forbidden: None,
};

const DELETE_REFUSALS: RefusalReasons = RefusalReasons {
    unauthorized: "delete-chat-message token rejected (401)",
    forbidden: Some(
        "delete-chat-message forbidden (403); check moderation:chat_message:manage scope",
    ),
};

#[derive(Deserialize)]
struct SendEnvelope {
    data: Option<SentChatData>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct SentChatData {
    is_sent: Option<serde_json::Value>,
    message_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatAuthor {
    Broadcaster { user_id: u64 },
    Bot,
}

pub struct KickSendChat {
    api: Gateway,
}

impl KickSendChat {
    pub fn new(api: Gateway) -> Self {
        Self { api }
    }

    pub async fn send(
        &self,
        content: &str,
        token: &str,
        author: ChatAuthor,
        reply_to_message_id: Option<&str>,
    ) -> ChatSendOutcome {
        let mut body = serde_json::json!({ "content": content });
        match author {
            ChatAuthor::Broadcaster { user_id } => {
                body["type"] = serde_json::json!("user");
                body["broadcaster_user_id"] = serde_json::json!(user_id);
            }
            ChatAuthor::Bot => body["type"] = serde_json::json!("bot"),
        }
        if let Some(parent) = reply_to_message_id {
            body["reply_to_message_id"] = serde_json::json!(parent);
        }

        let request = authorized(GatewayRequest::post(CHAT_PATH), token, SEND_LABEL)
            .body(json_body(&body).map_err(ChatSendFailure::before_hand_off)?);
        match self.api.send(request).await {
            Ok(response) => sent_chat(&response),
            Err(failure) => {
                let cause = platform_error(failure.clone(), SEND_REFUSALS);
                Err(ChatSendFailure::dispatch_failed(&failure, cause))
            }
        }
    }

    pub async fn delete(&self, message_id: &str, token: &str) -> Result<(), PlatformError> {
        let request = authorized(
            GatewayRequest::delete(format!("{CHAT_PATH}/{message_id}")),
            token,
            DELETE_LABEL,
        );
        self.api
            .send(request)
            .await
            .map(drop)
            .map_err(|failure| platform_error(failure, DELETE_REFUSALS))
    }
}

fn sent_chat(response: &GatewayResponse) -> ChatSendOutcome {
    let envelope = response
        .json::<SendEnvelope>()
        .map_err(|error| ChatSendFailure::unconfirmed(malformed(error)))?;
    let data = envelope.data.as_ref();
    match SentFlag::read(data.and_then(|data| data.is_sent.as_ref())) {
        SentFlag::Sent => Ok(SentChat {
            sent_as: None,
            message_id: data.and_then(|data| data.message_id.clone()),
        }),
        SentFlag::NotSent => Err(ChatSendFailure::refused(PlatformError::Refused {
            reason: not_sent_reason(envelope.message.as_deref()),
        })),
        SentFlag::Unconfirmed => Err(ChatSendFailure::unconfirmed(malformed(SENT_FLAG_MISSING))),
    }
}

fn not_sent_reason(detail: Option<&str>) -> String {
    match detail.map(str::trim).filter(|detail| !detail.is_empty()) {
        Some(detail) => format!("{NOT_SENT_REASON}: {detail}"),
        None => NOT_SENT_REASON.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::FailedDelivery;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const BROADCASTER: ChatAuthor = ChatAuthor::Broadcaster { user_id: 42 };

    fn sender_on(server: &MockServer) -> KickSendChat {
        KickSendChat::new(crate::test_support::api_at(&server.uri()))
    }

    mod send {
        use rstest::rstest;

        use super::*;

        async fn chat_server() -> MockServer {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/chat"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(serde_json::json!({ "data": { "is_sent": true } })),
                )
                .mount(&server)
                .await;
            server
        }

        async fn sent_body(author: ChatAuthor, reply_to: Option<&str>) -> serde_json::Value {
            let server = chat_server().await;

            sender_on(&server)
                .send("reply", "tok", author, reply_to)
                .await
                .unwrap();

            let requests = server.received_requests().await.unwrap();
            serde_json::from_slice(&requests[0].body).unwrap()
        }

        #[rstest]
        #[case::broadcaster(BROADCASTER, "user", true)]
        #[case::bot(ChatAuthor::Bot, "bot", false)]
        #[tokio::test]
        async fn body_type_follows_author(
            #[case] author: ChatAuthor,
            #[case] expected_type: &str,
            #[case] carries_broadcaster_id: bool,
        ) {
            let body = sent_body(author, None).await;

            assert_eq!(
                (
                    body["type"].as_str(),
                    body.get("broadcaster_user_id").is_some()
                ),
                (Some(expected_type), carries_broadcaster_id)
            );
        }

        #[tokio::test]
        async fn omits_reply_parent_on_plain_line() {
            let body = sent_body(BROADCASTER, None).await;

            assert!(body.get("reply_to_message_id").is_none(), "{body}");
        }

        #[tokio::test]
        async fn sets_reply_parent_on_reply() {
            let body = sent_body(BROADCASTER, Some("parent-7")).await;

            assert_eq!(
                (
                    &body["reply_to_message_id"],
                    &body["content"],
                    &body["broadcaster_user_id"]
                ),
                (
                    &serde_json::json!("parent-7"),
                    &serde_json::json!("reply"),
                    &serde_json::json!(42)
                )
            );
        }

        #[tokio::test]
        async fn sends_token_as_bearer_credential() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/chat"))
                .and(header("authorization", "Bearer tok-123"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(serde_json::json!({ "data": { "is_sent": true } })),
                )
                .expect(1)
                .mount(&server)
                .await;

            let result = sender_on(&server)
                .send("hi", "tok-123", BROADCASTER, None)
                .await;

            assert!(result.is_ok(), "{result:?}");
        }
    }

    mod outcome {
        use rstest::rstest;

        use super::*;

        async fn send_answered_with(answer: ResponseTemplate) -> ChatSendOutcome {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/chat"))
                .respond_with(answer)
                .mount(&server)
                .await;
            sender_on(&server)
                .send("hi", "tok", BROADCASTER, None)
                .await
        }

        fn delivery(outcome: &ChatSendOutcome) -> Option<FailedDelivery> {
            outcome.as_ref().err().map(ChatSendFailure::delivery)
        }

        fn ok() -> ResponseTemplate {
            ResponseTemplate::new(reqwest::StatusCode::OK)
        }

        #[tokio::test]
        async fn sent_flag_delivers_with_answered_message_id() {
            let outcome = send_answered_with(ok().set_body_json(
                serde_json::json!({ "data": { "is_sent": true, "message_id": "k-1" } }),
            ))
            .await;

            assert_eq!(
                outcome.ok().map(|sent| sent.message_id),
                Some(Some("k-1".to_owned()))
            );
        }

        #[rstest]
        #[case::with_message(
            serde_json::json!("Slow mode is on"),
            "send-chat answered is_sent false: Slow mode is on"
        )]
        #[case::blank_message(serde_json::json!("   "), "send-chat answered is_sent false")]
        #[case::null_message(serde_json::Value::Null, "send-chat answered is_sent false")]
        #[tokio::test]
        async fn false_sent_flag_is_not_delivered_with_fixed_reason(
            #[case] message: serde_json::Value,
            #[case] expected_reason: &str,
        ) {
            let outcome = send_answered_with(ok().set_body_json(serde_json::json!({
                "data": { "is_sent": false, "message_id": "k-2" },
                "message": message,
            })))
            .await;

            let failure = outcome.expect_err("an is_sent false answer must not deliver");
            assert!(
                failure.delivery() == FailedDelivery::NotDelivered
                    && matches!(failure.cause(), PlatformError::Refused { reason } if reason == expected_reason),
                "{failure:?}"
            );
        }

        #[rstest]
        #[case::no_data(ok().set_body_json(serde_json::json!({})))]
        #[case::no_flag(ok().set_body_json(serde_json::json!({ "data": { "message_id": "k-3" } })))]
        #[case::null_flag(ok().set_body_json(serde_json::json!({ "data": { "is_sent": null } })))]
        #[case::string_flag(ok().set_body_json(serde_json::json!({ "data": { "is_sent": "true" } })))]
        #[case::numeric_flag(ok().set_body_json(serde_json::json!({ "data": { "is_sent": 1 } })))]
        #[case::unreadable_body(ok().set_body_string("<html>ok</html>"))]
        #[case::no_content(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))]
        #[tokio::test]
        async fn is_unconfirmed_without_boolean_sent_flag(#[case] answer: ResponseTemplate) {
            let outcome = send_answered_with(answer).await;

            assert_eq!(
                delivery(&outcome),
                Some(FailedDelivery::Unconfirmed),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::forbidden_not_delivered(
            reqwest::StatusCode::FORBIDDEN,
            FailedDelivery::NotDelivered
        )]
        #[case::server_error_unconfirmed(
            reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            FailedDelivery::Unconfirmed
        )]
        #[tokio::test]
        async fn failure_status_sets_delivery(
            #[case] status: reqwest::StatusCode,
            #[case] expected: FailedDelivery,
        ) {
            let outcome = send_answered_with(
                ResponseTemplate::new(status)
                    .set_body_json(serde_json::json!({ "data": { "is_sent": true } })),
            )
            .await;

            assert_eq!(delivery(&outcome), Some(expected));
        }

        #[tokio::test]
        async fn transport_failure_after_hand_off_is_unconfirmed() {
            let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", closed.local_addr().unwrap());
            drop(closed);

            let outcome = KickSendChat::new(crate::test_support::api_at(&base))
                .send("hi", "tok", BROADCASTER, None)
                .await;

            assert_eq!(
                delivery(&outcome),
                Some(FailedDelivery::Unconfirmed),
                "{outcome:?}"
            );
        }
    }

    mod delete {
        use super::*;

        #[tokio::test]
        async fn targets_message_id_path() {
            let server = MockServer::start().await;
            Mock::given(method("DELETE"))
                .and(path("/chat/msg-77"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;

            let result = sender_on(&server).delete("msg-77", "tok").await;

            assert!(result.is_ok(), "{result:?}");
        }
    }
}
