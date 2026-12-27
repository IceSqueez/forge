use crate::error::TwitchError;

use super::send::refusal_text;

use crate::account::user_target::UserTarget;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::undelivered_chat::UndeliveredChat;
use forge_net::status::BAD_REQUEST;

const WHISPERS_PATH: &str = "/helix/whispers";
pub(crate) const MAX_WHISPER_CHARS: usize = 500;
const WHISPER_REFUSAL_MARKERS: [&str; 3] =
    ["stranger", "doesn't allow whisper", "prevent this sender"];

fn classify_rejection(error: TwitchError) -> TwitchError {
    let TwitchError::Http { status, body } = &error else {
        return error;
    };
    let lowered = refusal_text(body).to_lowercase();
    let blocks_strangers = WHISPER_REFUSAL_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker));
    if *status == BAD_REQUEST && blocks_strangers {
        return TwitchError::RecipientRejectsWhispers;
    }
    error
}

pub(crate) async fn send_whisper(
    transport: &dyn HelixTransport,
    from_user_id: &str,
    to_user_login: &str,
    message: &str,
) -> Result<(), UndeliveredChat> {
    let recipient = (!to_user_login.is_empty()).then_some(UserTarget::Login(to_user_login));
    send_whisper_to(transport, from_user_id, recipient, message).await
}

pub(crate) async fn send_whisper_to(
    transport: &dyn HelixTransport,
    from_user_id: &str,
    recipient: Option<UserTarget<'_>>,
    message: &str,
) -> Result<(), UndeliveredChat> {
    let Some(recipient) = recipient else {
        return Err(UndeliveredChat::before_hand_off(
            TwitchError::WhisperRecipientEmpty,
        ));
    };
    if message.is_empty() {
        return Err(UndeliveredChat::before_hand_off(
            TwitchError::WhisperMessageEmpty,
        ));
    }
    if message.chars().count() > MAX_WHISPER_CHARS {
        return Err(UndeliveredChat::before_hand_off(
            TwitchError::WhisperTooLong,
        ));
    }
    let to_user_id = recipient
        .user_id(transport)
        .await
        .map_err(UndeliveredChat::before_hand_off)?;
    let request = HelixRequest::new(HelixMethod::Post, WHISPERS_PATH)
        .query("from_user_id", from_user_id)
        .query("to_user_id", to_user_id)
        .body(serde_json::json!({ "message": message }));
    let request = WHISPER_REFUSAL_MARKERS
        .iter()
        .fold(request, |request, marker| {
            request.expect_status_with_excerpt(BAD_REQUEST, marker)
        });
    transport
        .dispatch(request)
        .await
        .map_err(|failure| UndeliveredChat::helix(failure).relabel(classify_rejection))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{MockTransport, REQUEST_FAIL_KIND, observed_helix_at, users_fixture};
    use forge_events::FailedDelivery;
    use reqwest::StatusCode;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn whisper_server(lookup: ResponseTemplate, whisper: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/helix/users"))
            .respond_with(lookup)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(WHISPERS_PATH))
            .respond_with(whisper)
            .mount(&server)
            .await;
        server
    }

    fn recipient_found() -> ResponseTemplate {
        ResponseTemplate::new(StatusCode::OK)
            .set_body_json(serde_json::json!({ "data": [{ "id": "555", "login": "viewer" }] }))
    }

    async fn whisper_posts(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path() == WHISPERS_PATH)
            .count()
    }

    fn resolved_then_accepted() -> MockTransport {
        MockTransport::returning_sequence(vec![users_fixture("555"), Ok(serde_json::Value::Null)])
    }

    mod send_whisper {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn looks_up_recipient_login_first() {
            let transport = resolved_then_accepted();

            send_whisper(&transport, "100", "viewer", "psst")
                .await
                .unwrap();

            assert!(
                transport
                    .request(0)
                    .query
                    .contains(&("login".to_owned(), "viewer".to_owned()))
            );
        }

        #[tokio::test]
        async fn posts_to_whispers_endpoint() {
            let transport = resolved_then_accepted();

            send_whisper(&transport, "100", "viewer", "psst")
                .await
                .unwrap();

            let whisper = transport.last_request();
            assert_eq!(
                (whisper.method, whisper.path),
                (HelixMethod::Post, WHISPERS_PATH)
            );
        }

        #[tokio::test]
        async fn posts_from_sender_to_resolved_user_id() {
            let transport = resolved_then_accepted();

            send_whisper(&transport, "100", "viewer", "psst")
                .await
                .unwrap();

            let query = transport.last_request().query;
            assert_eq!(
                (
                    query.contains(&("from_user_id".to_owned(), "100".to_owned())),
                    query.contains(&("to_user_id".to_owned(), "555".to_owned()))
                ),
                (true, true)
            );
        }

        #[tokio::test]
        async fn body_carries_message() {
            let transport = resolved_then_accepted();

            send_whisper(&transport, "100", "viewer", "psst")
                .await
                .unwrap();

            assert_eq!(
                transport.last_request().body,
                Some(serde_json::json!({ "message": "psst" }))
            );
        }

        #[rstest]
        #[case::empty_recipient("", "hello".to_owned(), |e: &TwitchError| matches!(e, TwitchError::WhisperRecipientEmpty))]
        #[case::empty_message("viewer", String::new(), |e: &TwitchError| matches!(e, TwitchError::WhisperMessageEmpty))]
        #[case::one_over_limit(
            "viewer",
            "я".repeat(MAX_WHISPER_CHARS + 1),
            |e: &TwitchError| matches!(e, TwitchError::WhisperTooLong)
        )]
        #[tokio::test]
        async fn rejects_invalid_whisper(
            #[case] login: &str,
            #[case] message: String,
            #[case] is_expected: impl Fn(&TwitchError) -> bool,
        ) {
            let transport = MockTransport::returning(users_fixture("555"));

            let err = send_whisper(&transport, "100", login, &message)
                .await
                .unwrap_err()
                .error;

            assert!(is_expected(&err), "got {err:?}");
        }

        #[rstest]
        #[case::empty_recipient("", "hello".to_owned())]
        #[case::empty_message("viewer", String::new())]
        #[case::one_over_limit("viewer", "я".repeat(MAX_WHISPER_CHARS + 1))]
        #[tokio::test]
        async fn invalid_whisper_makes_no_helix_call(#[case] login: &str, #[case] message: String) {
            let transport = MockTransport::returning(users_fixture("555"));

            send_whisper(&transport, "100", login, &message)
                .await
                .unwrap_err();

            assert_eq!(transport.call_count(), 0);
        }

        #[tokio::test]
        async fn sends_whisper_at_character_limit() {
            let transport = resolved_then_accepted();

            let result =
                send_whisper(&transport, "100", "viewer", &"я".repeat(MAX_WHISPER_CHARS)).await;

            assert!(result.is_ok(), "got {result:?}");
        }

        #[tokio::test]
        async fn unknown_recipient_is_not_delivered() {
            let transport = MockTransport::returning(Ok(serde_json::json!({ "data": [] })));

            let failure = send_whisper(&transport, "100", "ghost", "hello")
                .await
                .unwrap_err()
                .into_failure();

            assert_eq!(failure.delivery(), FailedDelivery::NotDelivered);
        }

        #[tokio::test]
        async fn unknown_recipient_posts_no_whisper() {
            let transport = MockTransport::returning(Ok(serde_json::json!({ "data": [] })));

            send_whisper(&transport, "100", "ghost", "hello")
                .await
                .unwrap_err();

            assert_eq!(transport.call_count(), 1);
        }

        #[tokio::test]
        async fn delivered_on_bodyless_acceptance() {
            let server = whisper_server(
                recipient_found(),
                ResponseTemplate::new(StatusCode::NO_CONTENT),
            )
            .await;
            let (transport, _bus) = observed_helix_at(&server.uri());

            let result = send_whisper(transport.as_ref(), "100", "viewer", "psst").await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test]
        async fn failed_recipient_lookup_is_not_delivered_without_post() {
            let server = whisper_server(
                ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE),
                ResponseTemplate::new(StatusCode::NO_CONTENT),
            )
            .await;
            let (transport, _bus) = observed_helix_at(&server.uri());

            let failure = send_whisper(transport.as_ref(), "100", "viewer", "psst")
                .await
                .unwrap_err()
                .into_failure();

            assert_eq!(
                (failure.delivery(), whisper_posts(&server).await),
                (FailedDelivery::NotDelivered, 0)
            );
        }

        async fn failure_after_server_error() -> forge_platform_core::ChatSendFailure {
            let server = whisper_server(
                recipient_found(),
                ResponseTemplate::new(StatusCode::INTERNAL_SERVER_ERROR),
            )
            .await;
            let (transport, _bus) = observed_helix_at(&server.uri());
            send_whisper(transport.as_ref(), "100", "viewer", "psst")
                .await
                .unwrap_err()
                .into_failure()
        }

        #[tokio::test]
        async fn server_error_after_post_is_unconfirmed() {
            assert_eq!(
                failure_after_server_error().await.delivery(),
                FailedDelivery::Unconfirmed
            );
        }

        #[tokio::test]
        async fn server_error_after_post_is_never_credentials_failure() {
            let failure = failure_after_server_error().await;

            assert!(
                !matches!(
                    failure.cause(),
                    forge_platform_core::PlatformError::Auth { .. }
                        | forge_platform_core::PlatformError::ReauthRequired { .. }
                ),
                "{failure:?}"
            );
        }

        fn refusal(status: StatusCode, message: &str) -> ResponseTemplate {
            ResponseTemplate::new(status.as_u16()).set_body_json(
                serde_json::json!({"error": "x", "status": status.as_u16(), "message": message}),
            )
        }

        #[rstest]
        #[case::strangers_blocked(
            refusal(StatusCode::BAD_REQUEST, "Strangers are not allowed to whisper"),
            true,
            0
        )]
        #[case::blocked_you(
            refusal(StatusCode::BAD_REQUEST, "Recipient has BLOCKED you"),
            false,
            1
        )]
        #[case::doesnt_allow_whispers(
            refusal(StatusCode::BAD_REQUEST, "This user DOESN'T ALLOW whispers"),
            true,
            0
        )]
        #[case::prevents_this_sender(
            refusal(
                StatusCode::BAD_REQUEST,
                "Settings PREVENT THIS SENDER from whispering them"
            ),
            true,
            0
        )]
        #[case::empty_message_rule(
            refusal(StatusCode::BAD_REQUEST, "The message field may not be empty"),
            false,
            1
        )]
        #[case::forbidden_naming_block(
            refusal(StatusCode::FORBIDDEN, "Blocked by policy"),
            false,
            1
        )]
        #[tokio::test]
        async fn classes_refusal_by_rule_marker_under_bad_request(
            #[case] reply: ResponseTemplate,
            #[case] rejects: bool,
            #[case] request_fails: usize,
        ) {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(WHISPERS_PATH))
                .respond_with(reply)
                .mount(&server)
                .await;
            let (transport, bus) = observed_helix_at(&server.uri());

            let err = send_whisper_to(
                transport.as_ref(),
                "100",
                Some(UserTarget::Id("1001")),
                "psst",
            )
            .await
            .unwrap_err()
            .error;

            assert_eq!(
                (
                    matches!(err, TwitchError::RecipientRejectsWhispers),
                    bus.of_kind(REQUEST_FAIL_KIND).len()
                ),
                (rejects, request_fails),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn rate_limit_is_not_recipient_refusal() {
            let transport = MockTransport::returning(Err(TwitchError::RateLimited));

            let err = send_whisper_to(&transport, "100", Some(UserTarget::Id("1001")), "psst")
                .await
                .unwrap_err()
                .error;

            assert!(matches!(err, TwitchError::RateLimited), "{err:?}");
        }
    }

    mod send_whisper_to {
        use super::*;

        #[tokio::test]
        async fn user_id_target_skips_login_lookup() {
            let transport = MockTransport::returning(Ok(serde_json::Value::Null));

            send_whisper_to(&transport, "100", Some(UserTarget::Id("1001")), "psst")
                .await
                .unwrap();

            assert_eq!(transport.call_count(), 1);
        }

        #[tokio::test]
        async fn user_id_target_posts_to_that_id() {
            let transport = MockTransport::returning(Ok(serde_json::Value::Null));

            send_whisper_to(&transport, "100", Some(UserTarget::Id("1001")), "psst")
                .await
                .unwrap();

            assert!(
                transport
                    .last_request()
                    .query
                    .contains(&("to_user_id".to_owned(), "1001".to_owned()))
            );
        }
    }
}
