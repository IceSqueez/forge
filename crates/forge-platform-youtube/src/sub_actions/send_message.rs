use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSent, EventSource, SenderRole, TypedEvent,
};
use forge_registry::SubActionConfig;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, PlatformId, SubActionOutcome, SubActionTelemetry};

use super::step_failure;
use crate::chat::send_chat::YouTubeSendChat;
use crate::vocabulary::{config_keys, sub_action_ids};

const MESSAGE: TextField = TextField {
    key: config_keys::MESSAGE,
    label: "Message",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE]);

pub(crate) struct SendMessageRunner {
    sender: Arc<YouTubeSendChat>,
}

impl SendMessageRunner {
    pub(crate) fn new(sender: Arc<YouTubeSendChat>) -> Self {
        Self { sender }
    }
}

impl StepCatalogEntry for SendMessageRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Chat
    }
    fn label(&self) -> &str {
        "Send Message"
    }
    fn summary(&self) -> &str {
        "Posts a message in the active YouTube live chat."
    }
    fn search_text(&self) -> &str {
        "youtube chat message send say post live"
    }
    fn icon_name(&self) -> &str {
        "chat"
    }
}

#[async_trait]
impl SubActionRunner for SendMessageRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_SEND_MESSAGE
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let message = match MESSAGE.read(config, ctx.arg_stack) {
            Ok(message) => message,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let channel = PlatformId::YouTube.as_str().to_owned();
        let attempt = ChatSendAttempt {
            channel: channel.clone(),
            message: message.clone(),
            sent_as: Some(SenderRole::Streamer),
        }
        .into_event(EventSource::YouTube, Some(ctx.parent_event_id));
        let attempt_id = attempt.id;
        ctx.publisher.publish(attempt);

        let outcome = match self.sender.send(&message).await {
            Ok(message_id) => {
                ChatSent {
                    channel,
                    message,
                    reply_to_message_id: None,
                    sent_as: None,
                    message_id,
                }
                .publish(ctx.publisher, EventSource::YouTube, Some(attempt_id));
                SubActionOutcome::Success
            }
            Err(failure) => {
                ChatSendFailed {
                    channel,
                    error: failure.cause().to_string(),
                    delivery: failure.delivery(),
                }
                .publish(ctx.publisher, EventSource::YouTube, Some(attempt_id));
                SubActionOutcome::Failed(step_failure::failed(failure.cause()))
            }
        };
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use std::sync::Arc;

    use forge_types::EventId;
    use futures::future::BoxFuture;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    use crate::broadcast::live_chat_id::LiveChatIdHandle;
    use forge_events::test_support::CapturingPublisher;
    use forge_types::Variant;
    use std::collections::BTreeMap;

    const TOKEN_SENTINEL: &str = "yt-secret-token";

    fn make_ctx(stack: &ArgStack) -> RunContext<'_> {
        RunContext::leaf(stack, 0, EventId::new(), &NullPublisher)
    }

    fn token_source() -> Arc<
        dyn Fn() -> BoxFuture<'static, Result<String, forge_platform_core::PlatformError>>
            + Send
            + Sync,
    > {
        Arc::new(|| Box::pin(async { Ok(TOKEN_SENTINEL.to_owned()) }))
    }

    fn runner_on(server: &MockServer) -> SendMessageRunner {
        let handle = LiveChatIdHandle::new();
        handle.set(Some("lc-test".to_owned()));
        let sender = YouTubeSendChat::new(
            crate::endpoints_test_support::data_api_at(&server.uri()),
            token_source(),
            handle,
        );
        SendMessageRunner::new(Arc::new(sender))
    }

    fn config(message: &str) -> SubActionConfig {
        BTreeMap::from([("message".to_owned(), Variant::String(message.to_owned()))])
    }

    fn published(
        publisher: &CapturingPublisher,
    ) -> Vec<(EventSource, String, serde_json::Value, Option<EventId>)> {
        publisher
            .events()
            .into_iter()
            .map(|event| (event.source, event.kind, event.payload, event.caused_by))
            .collect()
    }

    #[tokio::test]
    async fn execute_interpolates_message_template_before_send() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/liveChat/messages"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({"kind": "x"})),
            )
            .expect(1)
            .mount(&server)
            .await;

        let runner = runner_on(&server);
        let stack = ArgStack::new().set("user".to_owned(), Variant::String("viewer42".to_owned()));

        let (telemetry, _) = runner
            .execute(&config("Welcome %user%!"), &make_ctx(&stack))
            .await;

        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        let req = &server.received_requests().await.unwrap()[0];
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        assert_eq!(
            body["snippet"]["textMessageDetails"]["messageText"],
            "Welcome viewer42!"
        );
    }

    #[tokio::test]
    async fn empty_message_after_interpolation_fails_without_send() {
        let server = MockServer::start().await;
        let runner = runner_on(&server);
        let stack = ArgStack::new().set("greeting".to_owned(), Variant::String(String::new()));

        let (telemetry, _) = runner
            .execute(&config("%greeting%"), &make_ctx(&stack))
            .await;

        assert_eq!(
            telemetry.outcome,
            crate::sub_actions::rejected_config(
                &telemetry.kind,
                forge_registry::ConfigProblem::field(
                    crate::vocabulary::config_keys::MESSAGE,
                    forge_registry::ConfigReason::Required
                )
            )
        );
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "empty message must not reach the send transport"
        );
    }

    #[tokio::test]
    async fn send_error_maps_to_failed_without_leaking_token_or_url() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/liveChat/messages"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)
                    .set_body_string("forbidden: insufficient scope"),
            )
            .mount(&server)
            .await;

        let runner = runner_on(&server);
        let stack = ArgStack::new();

        let (telemetry, _) = runner.execute(&config("hello"), &make_ctx(&stack)).await;

        let SubActionOutcome::Failed(msg) = telemetry.outcome else {
            panic!("expected Failed, got {:?}", telemetry.outcome);
        };
        let forge_types::UserText::Message(message) = &msg else {
            panic!("expected a catalogued message, got {msg:?}");
        };
        assert_eq!(message.code().to_string(), "youtube.request_refused");
        assert_eq!(
            message.arg("status"),
            Some(&forge_types::MessageArg::Int(403))
        );
        assert!(
            !serde_json::to_string(&msg)
                .unwrap()
                .contains(TOKEN_SENTINEL),
            "outcome must not leak the bearer token: {msg:?}"
        );
        assert!(
            !serde_json::to_string(&msg).unwrap().contains(&server.uri()),
            "outcome must not leak the request URL: {msg:?}"
        );
        assert!(
            !serde_json::to_string(&msg)
                .unwrap()
                .to_lowercase()
                .contains("googleapis"),
            "outcome must not leak the API host: {msg:?}"
        );
    }

    #[test]
    fn validate_config_rejects_empty_or_non_string_message_and_accepts_valid() {
        let server_uri = "http://127.0.0.1:0".to_owned();
        let handle = LiveChatIdHandle::new();
        let sender = YouTubeSendChat::new(
            crate::endpoints_test_support::data_api_at(&server_uri),
            token_source(),
            handle,
        );
        let runner = SendMessageRunner::new(Arc::new(sender));

        let cases: Vec<(&str, SubActionConfig, bool)> = vec![
            ("non-empty message", config("hi"), true),
            ("empty message", config(""), false),
            ("missing message", BTreeMap::new(), false),
            (
                "non-string message",
                BTreeMap::from([("message".to_owned(), Variant::Int(3))]),
                false,
            ),
        ];

        for (label, cfg, expect_ok) in cases {
            assert_eq!(
                runner.validate_config(&cfg).is_ok(),
                expect_ok,
                "case: {label}"
            );
        }
    }

    async fn run_against(
        status: reqwest::StatusCode,
        body: serde_json::Value,
    ) -> (EventId, Vec<forge_events::Event>) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/liveChat/messages"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        let runner = runner_on(&server);
        let stack = ArgStack::new().set("user".to_owned(), Variant::String("viewer42".to_owned()));
        let publisher = CapturingPublisher::default();
        let parent = EventId::new();

        runner
            .execute(
                &config("Welcome %user%!"),
                &RunContext::leaf(&stack, 0, parent, &publisher),
            )
            .await;

        (parent, publisher.events())
    }

    #[tokio::test]
    async fn a_delivered_message_publishes_its_attempt_then_chat_send_caused_by_the_attempt() {
        let (parent, events) = run_against(
            reqwest::StatusCode::OK,
            json!({ "kind": "youtube#liveChatMessage", "id": "yt-msg-1" }),
        )
        .await;

        let observed: Vec<_> = events
            .iter()
            .map(|event| {
                (
                    event.source,
                    event.kind.as_str(),
                    event.payload.clone(),
                    event.caused_by,
                )
            })
            .collect();
        assert_eq!(
            observed,
            vec![
                (
                    EventSource::YouTube,
                    "chat.send.attempt",
                    json!({ "channel": "youtube", "message": "Welcome viewer42!", "sent_as": "streamer" }),
                    Some(parent),
                ),
                (
                    EventSource::YouTube,
                    "chat.send",
                    json!({ "channel": "youtube", "message": "Welcome viewer42!", "message_id": "yt-msg-1" }),
                    Some(events[0].id),
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_delivered_message_without_an_id_in_the_reply_still_counts_as_sent() {
        let (_parent, events) =
            run_against(reqwest::StatusCode::OK, json!({ "kind": "x", "id": 7 })).await;

        assert_eq!(
            ChatSent::from_event(&events[1]).map(|sent| sent.message_id),
            Some(None)
        );
    }

    #[tokio::test]
    async fn an_undelivered_message_publishes_a_failure_caused_by_its_attempt() {
        for (status, delivery) in [
            (
                reqwest::StatusCode::FORBIDDEN,
                forge_events::FailedDelivery::NotDelivered,
            ),
            (
                reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                forge_events::FailedDelivery::Unconfirmed,
            ),
        ] {
            let (parent, events) = run_against(status, json!({ "kind": "x" })).await;

            let observed: Vec<_> = events
                .iter()
                .map(|event| (event.source, event.kind.as_str(), event.caused_by))
                .collect();
            assert_eq!(
                observed,
                [
                    (EventSource::YouTube, "chat.send.attempt", Some(parent)),
                    (EventSource::YouTube, "chat.send.failed", Some(events[0].id)),
                ],
                "{status}"
            );
            assert_eq!(
                ChatSendFailed::from_event(&events[1]).map(|failed| failed.delivery),
                Some(delivery),
                "{status}"
            );
        }
    }

    #[tokio::test]
    async fn a_message_with_no_live_chat_to_go_to_fails_as_not_delivered() {
        let sender = YouTubeSendChat::new(
            crate::endpoints_test_support::unreachable_data_api(),
            token_source(),
            LiveChatIdHandle::new(),
        );
        let runner = SendMessageRunner::new(Arc::new(sender));
        let stack = ArgStack::new();
        let publisher = CapturingPublisher::default();

        runner
            .execute(
                &config("hello"),
                &RunContext::leaf(&stack, 0, EventId::new(), &publisher),
            )
            .await;

        let failed = publisher
            .events()
            .iter()
            .find_map(ChatSendFailed::from_event);
        assert_eq!(
            failed.map(|failed| failed.delivery),
            Some(forge_events::FailedDelivery::NotDelivered)
        );
    }

    #[tokio::test]
    async fn a_message_empty_after_interpolation_publishes_nothing() {
        let server = MockServer::start().await;
        let runner = runner_on(&server);
        let stack = ArgStack::new().set("greeting".to_owned(), Variant::String(String::new()));
        let publisher = CapturingPublisher::default();

        runner
            .execute(
                &config("%greeting%"),
                &RunContext::leaf(&stack, 0, EventId::new(), &publisher),
            )
            .await;

        assert_eq!(published(&publisher), vec![]);
    }
}
