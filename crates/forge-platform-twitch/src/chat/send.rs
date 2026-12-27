use crate::error::TwitchError;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::undelivered_chat::UndeliveredChat;
use forge_platform_core::SentFlag;
use serde::Deserialize;
use tracing::debug;

const SEND_CHAT_PATH: &str = "/helix/chat/messages";
pub(crate) const MAX_MESSAGE_LEN: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentMessageId(pub String);

const EMPTY_SEND_RESPONSE: &str = "empty send response";
const SENT_FLAG_MISSING: &str = "send response carries no boolean is_sent";
const UNKNOWN_DROP_CODE: &str = "unknown";
const AUTOMOD_HELD_DROP_CODE: &str = "automod_held";

pub(crate) fn chat_failure(error: TwitchError) -> TwitchError {
    match error {
        TwitchError::Http { status, body } if status == forge_net::status::FORBIDDEN => {
            TwitchError::MessageForbidden(refusal_text(&body))
        }
        TwitchError::Http { status, body } if !forge_net::status::is_client_error(status) => {
            TwitchError::SendUnconfirmed(format!("HTTP {status}: {}", refusal_text(&body)))
        }
        TwitchError::Http { status, body } => {
            TwitchError::SendFailed(format!("HTTP {status}: {}", refusal_text(&body)))
        }
        TwitchError::Credentials(_) => TwitchError::NotConnected,
        TwitchError::Transport(msg) | TwitchError::UndecodableResponse(msg) => {
            TwitchError::SendUnconfirmed(msg)
        }
        other => other,
    }
}

#[derive(Deserialize)]
struct HelixErrorBody {
    message: Option<String>,
}

pub(crate) fn refusal_text(body: &str) -> String {
    serde_json::from_str::<HelixErrorBody>(body)
        .ok()
        .and_then(|parsed| parsed.message)
        .filter(|message| !message.is_empty())
        .unwrap_or_else(|| body.trim().to_owned())
}

#[derive(Debug, Deserialize)]
struct SendChatResponse {
    data: Vec<SentData>,
}

#[derive(Debug, Deserialize)]
struct SentData {
    message_id: String,
    is_sent: Option<serde_json::Value>,
    drop_reason: Option<DropReason>,
}

#[derive(Debug, Deserialize)]
struct DropReason {
    code: String,
    message: String,
}

pub async fn send_chat(
    transport: &dyn HelixTransport,
    broadcaster_id: &str,
    sender_id: &str,
    message: &str,
) -> Result<SentMessageId, UndeliveredChat> {
    post_chat_message(transport, broadcaster_id, sender_id, message, None).await
}

pub(crate) async fn send_chat_reply(
    transport: &dyn HelixTransport,
    broadcaster_id: &str,
    sender_id: &str,
    message: &str,
    reply_parent_message_id: &str,
) -> Result<SentMessageId, UndeliveredChat> {
    post_chat_message(
        transport,
        broadcaster_id,
        sender_id,
        message,
        Some(reply_parent_message_id),
    )
    .await
}

async fn post_chat_message(
    transport: &dyn HelixTransport,
    broadcaster_id: &str,
    sender_id: &str,
    message: &str,
    reply_parent_message_id: Option<&str>,
) -> Result<SentMessageId, UndeliveredChat> {
    let chars = message.chars().count();
    if chars > MAX_MESSAGE_LEN {
        return Err(UndeliveredChat::before_hand_off(
            TwitchError::MessageTooLong,
        ));
    }

    debug!(
        broadcaster_id,
        sender_id, chars, "sending chat message to helix"
    );

    let mut body = serde_json::json!({
        "broadcaster_id": broadcaster_id,
        "sender_id": sender_id,
        "message": message
    });
    if let Some(parent) = reply_parent_message_id {
        body["reply_parent_message_id"] = serde_json::json!(parent);
    }

    let response = transport
        .dispatch(HelixRequest::new(HelixMethod::Post, SEND_CHAT_PATH).body(body))
        .await
        .map_err(|failure| UndeliveredChat::helix(failure).relabel(chat_failure))?;

    let parsed: SendChatResponse = serde_json::from_value(response).map_err(|error| {
        UndeliveredChat::unconfirmed(TwitchError::SendUnconfirmed(error.to_string()))
    })?;

    let sent = parsed.data.into_iter().next().ok_or_else(|| {
        UndeliveredChat::unconfirmed(TwitchError::SendUnconfirmed(EMPTY_SEND_RESPONSE.to_owned()))
    })?;

    match SentFlag::read(sent.is_sent.as_ref()) {
        SentFlag::Sent => Ok(SentMessageId(sent.message_id)),
        SentFlag::NotSent => Err(dropped(sent.drop_reason)),
        SentFlag::Unconfirmed => Err(UndeliveredChat::unconfirmed(TwitchError::SendUnconfirmed(
            SENT_FLAG_MISSING.to_owned(),
        ))),
    }
}

fn dropped(drop_reason: Option<DropReason>) -> UndeliveredChat {
    let drop_reason = drop_reason.unwrap_or(DropReason {
        code: UNKNOWN_DROP_CODE.to_owned(),
        message: String::new(),
    });
    let held_for_review = drop_reason.code == AUTOMOD_HELD_DROP_CODE;
    let error = TwitchError::MessageDropped {
        code: drop_reason.code,
        message: drop_reason.message,
    };
    if held_for_review {
        UndeliveredChat::unconfirmed(error)
    } else {
        UndeliveredChat::refused(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{MockTransport, observed_helix_at};
    use forge_events::FailedDelivery;
    use forge_platform_core::PlatformError;
    use reqwest::StatusCode;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn sent_fixture() -> serde_json::Value {
        serde_json::json!({"data": [
            {"message_id": "abc-123", "is_sent": true},
            {"message_id": "later", "is_sent": true}
        ]})
    }

    fn dropped_answer(code: &str) -> ResponseTemplate {
        sent_entry(json!({
            "message_id": "",
            "is_sent": false,
            "drop_reason": { "code": code, "message": "dropped" }
        }))
    }

    fn sent_entry(fields: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(StatusCode::OK).set_body_json(json!({ "data": [fields] }))
    }

    fn refusal(status: StatusCode) -> ResponseTemplate {
        ResponseTemplate::new(status).set_body_json(json!({ "message": "refused" }))
    }

    async fn delivery_of_send_answered_with(
        answer: ResponseTemplate,
    ) -> Result<SentMessageId, FailedDelivery> {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(SEND_CHAT_PATH))
            .respond_with(answer)
            .mount(&server)
            .await;
        let (transport, _bus) = observed_helix_at(&server.uri());
        send_chat(transport.as_ref(), "100", "200", "hello")
            .await
            .map_err(|undelivered| undelivered.into_failure().delivery())
    }

    async fn send_error_for(answer: Result<serde_json::Value, TwitchError>) -> TwitchError {
        let transport = MockTransport::returning(answer);
        send_chat(&transport, "100", "100", "hi")
            .await
            .unwrap_err()
            .error
    }

    mod send_chat {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn returns_first_entry_message_id() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            let id = send_chat(&transport, "100", "100", "hello").await.unwrap();

            assert_eq!(id, SentMessageId("abc-123".to_owned()));
        }

        #[tokio::test]
        async fn posts_to_helix_chat_endpoint() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            send_chat(&transport, "100", "200", "hello").await.unwrap();

            let request = transport.last_request();
            assert_eq!(
                (request.method, request.path),
                (HelixMethod::Post, "/helix/chat/messages")
            );
        }

        #[tokio::test]
        async fn body_carries_ids_with_message() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            send_chat(&transport, "100", "200", "hello").await.unwrap();

            let body = transport.last_request().body.unwrap();
            assert_eq!(
                (
                    &body["broadcaster_id"],
                    &body["sender_id"],
                    &body["message"]
                ),
                (&json!("100"), &json!("200"), &json!("hello"))
            );
        }

        #[tokio::test]
        async fn body_omits_reply_parent_id() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            send_chat(&transport, "100", "200", "hello").await.unwrap();

            let body = transport.last_request().body.unwrap();
            assert!(body.get("reply_parent_message_id").is_none(), "got {body}");
        }

        #[tokio::test]
        async fn reports_drop_reason_verbatim() {
            let err = send_error_for(Ok(json!({"data": [{
                "message_id": "",
                "is_sent": false,
                "drop_reason": {"code": "msg_duplicate", "message": "Your message is identical to the previous one."}
            }]})))
            .await;

            assert!(
                matches!(
                    &err,
                    TwitchError::MessageDropped { code, message }
                        if code == "msg_duplicate"
                            && message == "Your message is identical to the previous one."
                ),
                "got {err:?}"
            );
        }

        #[tokio::test]
        async fn reports_reasonless_drop_under_unknown_code() {
            let err = send_error_for(Ok(json!({"data": [{
                "message_id": "",
                "is_sent": false
            }]})))
            .await;

            assert!(
                matches!(&err, TwitchError::MessageDropped { code, .. } if code == UNKNOWN_DROP_CODE),
                "got {err:?}"
            );
        }

        #[rstest]
        #[case::reauth_required(TwitchError::ReauthRequired, |e: &TwitchError| matches!(e, TwitchError::ReauthRequired))]
        #[case::rate_limited(TwitchError::RateLimited, |e: &TwitchError| matches!(e, TwitchError::RateLimited))]
        #[case::forbidden_json_message(
            TwitchError::Http {
                status: 403,
                body: r#"{"error":"Forbidden","status":403,"message":"The sender is banned."}"#.to_owned(),
            },
            |e: &TwitchError| matches!(e, TwitchError::MessageForbidden(msg) if msg == "The sender is banned.")
        )]
        #[case::forbidden_plain_body_trimmed(
            TwitchError::Http { status: 403, body: " denied \n".to_owned() },
            |e: &TwitchError| matches!(e, TwitchError::MessageForbidden(msg) if msg == "denied")
        )]
        #[case::bad_request(
            TwitchError::Http { status: 400, body: "bad request".to_owned() },
            |e: &TwitchError| matches!(e, TwitchError::SendFailed(msg) if msg.contains("400"))
        )]
        #[case::service_unavailable(
            TwitchError::Http { status: 503, body: "unavailable".to_owned() },
            |e: &TwitchError| matches!(e, TwitchError::SendUnconfirmed(msg) if msg.contains("503"))
        )]
        #[case::transport(
            TwitchError::Transport("connection reset".to_owned()),
            |e: &TwitchError| matches!(e, TwitchError::SendUnconfirmed(msg) if msg == "connection reset")
        )]
        #[case::credentials(
            TwitchError::Credentials("token store offline".to_owned()),
            |e: &TwitchError| matches!(e, TwitchError::NotConnected)
        )]
        #[tokio::test]
        async fn maps_helix_failure_to_send_error(
            #[case] failure: TwitchError,
            #[case] is_expected: impl Fn(&TwitchError) -> bool,
        ) {
            let err = send_error_for(Err(failure)).await;

            assert!(is_expected(&err), "unexpected {err:?}");
        }

        #[rstest]
        #[case::sent(
            sent_entry(json!({ "message_id": "m-1", "is_sent": true })),
            Ok(SentMessageId("m-1".to_owned()))
        )]
        #[case::dropped(dropped_answer("msg_duplicate"), Err(FailedDelivery::NotDelivered))]
        #[case::held_for_review(
            dropped_answer(AUTOMOD_HELD_DROP_CODE),
            Err(FailedDelivery::Unconfirmed)
        )]
        #[case::flag_absent(sent_entry(json!({ "message_id": "m-1" })), Err(FailedDelivery::Unconfirmed))]
        #[case::flag_null(
            sent_entry(json!({ "message_id": "m-1", "is_sent": null })),
            Err(FailedDelivery::Unconfirmed)
        )]
        #[case::flag_not_boolean(
            sent_entry(json!({ "message_id": "m-1", "is_sent": "true" })),
            Err(FailedDelivery::Unconfirmed)
        )]
        #[case::no_entry(
            ResponseTemplate::new(StatusCode::OK).set_body_json(json!({ "data": [] })),
            Err(FailedDelivery::Unconfirmed)
        )]
        #[case::unreadable_body(
            ResponseTemplate::new(StatusCode::OK).set_body_string("not-json"),
            Err(FailedDelivery::Unconfirmed)
        )]
        #[case::empty_body(
            ResponseTemplate::new(StatusCode::OK),
            Err(FailedDelivery::Unconfirmed)
        )]
        #[case::bad_request(refusal(StatusCode::BAD_REQUEST), Err(FailedDelivery::NotDelivered))]
        #[case::forbidden(refusal(StatusCode::FORBIDDEN), Err(FailedDelivery::NotDelivered))]
        #[case::server_error(
            refusal(StatusCode::SERVICE_UNAVAILABLE),
            Err(FailedDelivery::Unconfirmed)
        )]
        #[tokio::test]
        async fn classes_delivery_by_answer_evidence(
            #[case] answer: ResponseTemplate,
            #[case] expected: Result<SentMessageId, FailedDelivery>,
        ) {
            assert_eq!(delivery_of_send_answered_with(answer).await, expected);
        }

        #[tokio::test]
        async fn transport_loss_is_unconfirmed() {
            let (transport, _bus) = observed_helix_at("http://127.0.0.1:1");

            let failure = send_chat(transport.as_ref(), "100", "200", "hello")
                .await
                .unwrap_err()
                .into_failure();

            assert_eq!(failure.delivery(), FailedDelivery::Unconfirmed);
        }

        #[tokio::test]
        async fn transport_loss_is_never_credentials_failure() {
            let (transport, _bus) = observed_helix_at("http://127.0.0.1:1");

            let failure = send_chat(transport.as_ref(), "100", "200", "hello")
                .await
                .unwrap_err()
                .into_failure();

            assert!(
                !matches!(
                    failure.cause(),
                    PlatformError::Auth { .. } | PlatformError::ReauthRequired { .. }
                ),
                "{failure:?}"
            );
        }

        #[tokio::test]
        async fn sends_message_at_character_limit() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            let result = send_chat(&transport, "100", "100", &"я".repeat(MAX_MESSAGE_LEN)).await;

            assert!(result.is_ok());
        }

        #[tokio::test]
        async fn rejects_message_one_character_over_limit() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            let result = send_chat(&transport, "100", "100", &"я".repeat(MAX_MESSAGE_LEN + 1))
                .await
                .map_err(|undelivered| undelivered.error);

            assert!(matches!(result, Err(TwitchError::MessageTooLong)));
        }

        #[tokio::test]
        async fn over_limit_message_never_reaches_transport() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            send_chat(&transport, "100", "100", &"я".repeat(MAX_MESSAGE_LEN + 1))
                .await
                .unwrap_err();

            assert_eq!(transport.call_count(), 0);
        }
    }

    mod send_chat_reply {
        use super::*;

        #[tokio::test]
        async fn body_carries_reply_parent_id() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            send_chat_reply(&transport, "100", "200", "hello", "parent-7")
                .await
                .unwrap();

            let body = transport.last_request().body.unwrap();
            assert_eq!(body["reply_parent_message_id"], "parent-7");
        }

        #[tokio::test]
        async fn body_carries_message() {
            let transport = MockTransport::returning(Ok(sent_fixture()));

            send_chat_reply(&transport, "100", "200", "hello", "parent-7")
                .await
                .unwrap();

            assert_eq!(transport.last_request().body.unwrap()["message"], "hello");
        }
    }

    mod debug_line {
        use super::*;

        fn send_debug_line(message: &str) -> forge_test_support::log_capture::CapturedLine {
            let transport = MockTransport::returning(Ok(sent_fixture()));
            let (result, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::DEBUG, async {
                    send_chat(&transport, "100", "200", message).await
                });
            assert!(result.is_ok(), "fixture send must succeed");
            forge_test_support::log_capture::forge_lines(&lines)
                .into_iter()
                .find(|line| line.message() == "sending chat message to helix")
                .cloned()
                .unwrap_or_else(|| {
                    panic!(
                        "the send path emitted no DEBUG line; the capture saw {} events in total",
                        lines.len()
                    )
                })
        }

        #[test]
        fn omits_message_text() {
            const MESSAGE_SENTINEL: &str = "CHAT_TEXT_SENTINEL_w4q";

            let line = send_debug_line(&format!("!quote {MESSAGE_SENTINEL}"));

            assert!(!line.mentions(MESSAGE_SENTINEL), "got: {:?}", line.fields);
        }

        #[test]
        fn counts_characters_not_bytes() {
            let line = send_debug_line(&"я".repeat(10));

            assert_eq!(line.field("chars"), Some("10"));
        }
    }
}
