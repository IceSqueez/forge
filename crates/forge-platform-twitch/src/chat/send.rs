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

    #[tokio::test]
    async fn send_chat_extracts_message_id_from_first_data_entry() {
        let transport = MockTransport::returning(Ok(sent_fixture()));

        let id = send_chat(&transport, "100", "100", "hello").await.unwrap();

        assert_eq!(id, SentMessageId("abc-123".to_owned()));
    }

    #[tokio::test]
    async fn send_chat_posts_ids_and_message_to_helix_chat_endpoint() {
        let transport = MockTransport::returning(Ok(sent_fixture()));

        send_chat(&transport, "100", "200", "hello").await.unwrap();

        let request = transport.last_request();
        assert_eq!(request.method, HelixMethod::Post);
        assert_eq!(request.path, "/helix/chat/messages");
        let body = request.body.unwrap();
        assert_eq!(body["broadcaster_id"], "100");
        assert_eq!(body["sender_id"], "200");
        assert_eq!(body["message"], "hello");
    }

    #[tokio::test]
    async fn reply_parent_message_id_is_sent_only_on_replies() {
        let plain = MockTransport::returning(Ok(sent_fixture()));
        send_chat(&plain, "100", "200", "hello").await.unwrap();
        let reply = MockTransport::returning(Ok(sent_fixture()));
        send_chat_reply(&reply, "100", "200", "hello", "parent-7")
            .await
            .unwrap();

        let plain_body = plain.last_request().body.unwrap();
        let reply_body = reply.last_request().body.unwrap();
        assert!(
            plain_body.get("reply_parent_message_id").is_none(),
            "got {plain_body}"
        );
        assert_eq!(reply_body["reply_parent_message_id"], "parent-7");
        assert_eq!(reply_body["message"], "hello");
    }

    #[tokio::test]
    async fn send_chat_reports_a_twitch_drop_with_its_code_and_message() {
        let transport = MockTransport::returning(Ok(serde_json::json!({"data": [{
            "message_id": "",
            "is_sent": false,
            "drop_reason": {"code": "msg_duplicate", "message": "Your message is identical to the previous one."}
        }]})));

        let err = send_chat(&transport, "100", "100", "hi")
            .await
            .unwrap_err()
            .error;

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
    async fn send_chat_reports_a_drop_without_reason_under_the_unknown_code() {
        let transport = MockTransport::returning(Ok(serde_json::json!({"data": [{
            "message_id": "",
            "is_sent": false
        }]})));

        let err = send_chat(&transport, "100", "100", "hi")
            .await
            .unwrap_err()
            .error;

        assert!(
            matches!(&err, TwitchError::MessageDropped { code, .. } if code == "unknown"),
            "got {err:?}"
        );
    }

    type ErrorExpectation = fn(&TwitchError) -> bool;

    #[tokio::test]
    async fn helix_failures_map_to_matching_chat_send_errors() {
        let cases: Vec<(TwitchError, ErrorExpectation)> = vec![
            (TwitchError::ReauthRequired, |e| {
                matches!(e, TwitchError::ReauthRequired)
            }),
            (TwitchError::RateLimited, |e| {
                matches!(e, TwitchError::RateLimited)
            }),
            (
                TwitchError::Http {
                    status: 403,
                    body: r#"{"error":"Forbidden","status":403,"message":"The sender is banned."}"#
                        .to_owned(),
                },
                |e| matches!(e, TwitchError::MessageForbidden(msg) if msg == "The sender is banned."),
            ),
            (
                TwitchError::Http {
                    status: 403,
                    body: " denied \n".to_owned(),
                },
                |e| matches!(e, TwitchError::MessageForbidden(msg) if msg == "denied"),
            ),
            (
                TwitchError::Http {
                    status: 400,
                    body: "bad request".to_owned(),
                },
                |e| matches!(e, TwitchError::SendFailed(msg) if msg.contains("400")),
            ),
            (
                TwitchError::Http {
                    status: 503,
                    body: "unavailable".to_owned(),
                },
                |e| matches!(e, TwitchError::SendUnconfirmed(msg) if msg.contains("503")),
            ),
            (
                TwitchError::Transport("connection reset".to_owned()),
                |e| matches!(e, TwitchError::SendUnconfirmed(msg) if msg == "connection reset"),
            ),
            (
                TwitchError::Credentials("token store offline".to_owned()),
                |e| matches!(e, TwitchError::NotConnected),
            ),
        ];

        for (input, is_expected) in cases {
            let label = format!("{input:?}");
            let transport = MockTransport::returning(Err(input));
            let err = send_chat(&transport, "100", "100", "hi")
                .await
                .unwrap_err()
                .error;
            assert!(is_expected(&err), "{label} mapped to unexpected {err:?}");
        }
    }

    async fn delivery_of_a_send_answered_with(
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

    #[tokio::test]
    async fn each_send_answer_is_classed_by_the_evidence_it_carries() {
        let entry = |fields: serde_json::Value| {
            ResponseTemplate::new(StatusCode::OK).set_body_json(json!({ "data": [fields] }))
        };
        let dropped = |code: &str| {
            entry(json!({
                "message_id": "",
                "is_sent": false,
                "drop_reason": { "code": code, "message": "dropped" }
            }))
        };
        let refusal = |status: StatusCode| {
            ResponseTemplate::new(status).set_body_json(json!({ "message": "refused" }))
        };
        let cases = [
            (
                "sent",
                entry(json!({ "message_id": "m-1", "is_sent": true })),
                Ok(SentMessageId("m-1".to_owned())),
            ),
            (
                "dropped",
                dropped("msg_duplicate"),
                Err(FailedDelivery::NotDelivered),
            ),
            (
                "held for review",
                dropped(AUTOMOD_HELD_DROP_CODE),
                Err(FailedDelivery::Unconfirmed),
            ),
            (
                "flag absent",
                entry(json!({ "message_id": "m-1" })),
                Err(FailedDelivery::Unconfirmed),
            ),
            (
                "flag null",
                entry(json!({ "message_id": "m-1", "is_sent": null })),
                Err(FailedDelivery::Unconfirmed),
            ),
            (
                "flag not a boolean",
                entry(json!({ "message_id": "m-1", "is_sent": "true" })),
                Err(FailedDelivery::Unconfirmed),
            ),
            (
                "no entry",
                ResponseTemplate::new(StatusCode::OK).set_body_json(json!({ "data": [] })),
                Err(FailedDelivery::Unconfirmed),
            ),
            (
                "unreadable body",
                ResponseTemplate::new(StatusCode::OK).set_body_string("not-json"),
                Err(FailedDelivery::Unconfirmed),
            ),
            (
                "empty body",
                ResponseTemplate::new(StatusCode::OK),
                Err(FailedDelivery::Unconfirmed),
            ),
            (
                "bad request",
                refusal(StatusCode::BAD_REQUEST),
                Err(FailedDelivery::NotDelivered),
            ),
            (
                "forbidden",
                refusal(StatusCode::FORBIDDEN),
                Err(FailedDelivery::NotDelivered),
            ),
            (
                "server error",
                refusal(StatusCode::SERVICE_UNAVAILABLE),
                Err(FailedDelivery::Unconfirmed),
            ),
        ];

        for (label, answer, expected) in cases {
            assert_eq!(
                delivery_of_a_send_answered_with(answer).await,
                expected,
                "{label}"
            );
        }
    }

    #[tokio::test]
    async fn a_send_lost_in_transport_is_unconfirmed_and_never_a_credentials_failure() {
        let (transport, _bus) = observed_helix_at("http://127.0.0.1:1");

        let failure = send_chat(transport.as_ref(), "100", "200", "hello")
            .await
            .unwrap_err()
            .into_failure();

        assert!(
            failure.delivery() == FailedDelivery::Unconfirmed
                && !matches!(
                    failure.cause(),
                    PlatformError::Auth { .. } | PlatformError::ReauthRequired { .. }
                ),
            "{failure:?}"
        );
    }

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
    fn chat_send_debug_line_omits_the_message_text() {
        const MESSAGE_SENTINEL: &str = "CHAT_TEXT_SENTINEL_w4q";

        let line = send_debug_line(&format!("!quote {MESSAGE_SENTINEL}"));

        assert!(
            !line.mentions(MESSAGE_SENTINEL),
            "viewer message text must never reach a log field; got: {:?}",
            line.fields
        );
    }

    #[test]
    fn chat_send_debug_line_counts_characters_not_bytes() {
        let line = send_debug_line(&"я".repeat(10));

        assert_eq!(
            line.field("chars"),
            Some("10"),
            "the length field must be the character count the limit is enforced on"
        );
    }

    #[tokio::test]
    async fn message_limit_enforced_by_character_count_not_byte_count() {
        for (char_count, should_send) in [(500, true), (501, false)] {
            let message = "я".repeat(char_count);
            let transport = MockTransport::returning(Ok(sent_fixture()));

            let result = send_chat(&transport, "100", "100", &message)
                .await
                .map_err(|undelivered| undelivered.error);

            if should_send {
                assert!(
                    result.is_ok(),
                    "{char_count}-char message should be sent (bytes={}, chars={})",
                    message.len(),
                    message.chars().count()
                );
                assert_eq!(
                    transport.call_count(),
                    1,
                    "{char_count}-char message must invoke transport"
                );
            } else {
                assert!(
                    matches!(result, Err(TwitchError::MessageTooLong)),
                    "{char_count}-char message should be rejected with MessageTooLong"
                );
                assert_eq!(
                    transport.call_count(),
                    0,
                    "{char_count}-char message must not invoke transport"
                );
            }
        }
    }
}
