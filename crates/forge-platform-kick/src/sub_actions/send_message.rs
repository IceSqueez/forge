use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSent, EventSource, FailedDelivery, SenderRole, TypedEvent,
};
use forge_platform_core::PlatformError;
use forge_registry::SubActionConfig;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, ToggleField, TypedField,
};
use forge_types::{ArgStack, PlatformId, SubActionOutcome, SubActionTelemetry, UserText};
use futures::future::BoxFuture;

use super::step_failure;
use crate::api::chat_messages::KickSendChat;
use crate::vocabulary::{config_keys, sub_action_ids};

const BROADCASTER_IGNORED_FOR_BOT: u64 = 0;

const MESSAGE: TextField = TextField {
    key: config_keys::MESSAGE,
    label: "Message",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

const AS_BOT: ToggleField = ToggleField {
    key: config_keys::AS_BOT,
    label: "Send as bot",
    default: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE, &AS_BOT]);

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<(String, bool), ConfigProblem> {
    Ok((MESSAGE.read(config, args)?, AS_BOT.read(config, args)?))
}

pub(crate) struct SendMessageRunner {
    client: Arc<KickSendChat>,
    token_source: Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
    broadcaster_id_source:
        Arc<dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync>,
}

impl SendMessageRunner {
    pub(crate) fn new(
        client: Arc<KickSendChat>,
        token_source: Arc<
            dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync,
        >,
        broadcaster_id_source: Arc<
            dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync,
        >,
    ) -> Self {
        Self {
            client,
            token_source,
            broadcaster_id_source,
        }
    }

    async fn send(&self, message: &str, as_bot: bool) -> Result<Option<String>, Box<SendFailure>> {
        let token = (self.token_source)()
            .await
            .map_err(|cause| SendFailure::before_send(step_failure::token_failed(&cause), cause))?;
        let broadcaster_user_id = if as_bot {
            BROADCASTER_IGNORED_FOR_BOT
        } else {
            (self.broadcaster_id_source)().await.map_err(|cause| {
                SendFailure::before_send(step_failure::broadcaster_failed(&cause), cause)
            })?
        };
        self.client
            .send(message, &token, broadcaster_user_id, as_bot)
            .await
            .map_err(|cause| SendFailure::during_send(step_failure::failed(&cause), cause))
    }
}

struct SendFailure {
    step: UserText,
    cause: PlatformError,
    delivery: FailedDelivery,
}

impl SendFailure {
    fn before_send(step: UserText, cause: PlatformError) -> Box<Self> {
        Box::new(Self {
            step,
            cause,
            delivery: FailedDelivery::NotDelivered,
        })
    }

    fn during_send(step: UserText, cause: PlatformError) -> Box<Self> {
        let delivery = cause.failed_delivery();
        Box::new(Self {
            step,
            cause,
            delivery,
        })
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
        "Posts a message to the Kick channel chat."
    }
    fn search_text(&self) -> &str {
        "kick chat message send say post"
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
        let (message, as_bot) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let channel = PlatformId::Kick.as_str().to_owned();
        let attempt = ChatSendAttempt {
            channel: channel.clone(),
            message: message.clone(),
            sent_as: Some(if as_bot {
                SenderRole::Bot
            } else {
                SenderRole::Streamer
            }),
        }
        .into_event(EventSource::Kick, Some(ctx.parent_event_id));
        let attempt_id = attempt.id;
        ctx.publisher.publish(attempt);

        let outcome = match self.send(&message, as_bot).await {
            Ok(message_id) => {
                ChatSent {
                    channel,
                    message,
                    reply_to_message_id: None,
                    sent_as: None,
                    message_id,
                }
                .publish(ctx.publisher, EventSource::Kick, Some(attempt_id));
                SubActionOutcome::Success
            }
            Err(failure) => {
                ChatSendFailed {
                    channel,
                    error: failure.cause.to_string(),
                    delivery: failure.delivery,
                }
                .publish(ctx.publisher, EventSource::Kick, Some(attempt_id));
                SubActionOutcome::Failed(failure.step)
            }
        };
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{CapturingPublisher, broadcaster_id_source, make_ctx, token_source};

    use forge_types::EventId;
    use forge_types::Variant;
    use std::collections::BTreeMap;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn failing_broadcaster_id_source()
    -> Arc<dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync> {
        Arc::new(|| {
            Box::pin(async {
                Err(PlatformError::Network {
                    reason: "channel lookup failed".to_owned(),
                })
            })
        })
    }

    fn runner_on(server: &MockServer) -> SendMessageRunner {
        let client = KickSendChat::new(crate::test_support::api_at(&server.uri()));
        SendMessageRunner::new(Arc::new(client), token_source(), broadcaster_id_source(42))
    }

    fn config(message: &str) -> SubActionConfig {
        BTreeMap::from([("message".to_owned(), Variant::String(message.to_owned()))])
    }

    fn bot_config(message: &str) -> SubActionConfig {
        BTreeMap::from([
            ("message".to_owned(), Variant::String(message.to_owned())),
            ("as_bot".to_owned(), Variant::Bool(true)),
        ])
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
    async fn execute_posts_interpolated_message_and_reports_success() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
            .expect(1)
            .mount(&server)
            .await;

        let runner = runner_on(&server);
        let stack = ArgStack::new().set("u".to_owned(), Variant::String("alice".to_owned()));

        let (telemetry, _) = runner.execute(&config("hi %u%"), &make_ctx(&stack)).await;

        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
    }

    #[tokio::test]
    async fn empty_message_after_interpolation_fails_without_request() {
        let server = MockServer::start().await;
        let runner = runner_on(&server);
        let stack = ArgStack::new().set("u".to_owned(), Variant::String(String::new()));

        let (telemetry, _) = runner.execute(&config("%u%"), &make_ctx(&stack)).await;

        assert!(
            matches!(&telemetry.outcome, SubActionOutcome::Failed(reason)
                if crate::test_support::rejected_field(reason) == Some(config_keys::MESSAGE))
        );
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "empty message must not reach the send transport"
        );
    }

    #[tokio::test]
    async fn bot_mode_sends_even_when_the_broadcaster_id_cannot_be_resolved() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
            .expect(1)
            .mount(&server)
            .await;

        let client = KickSendChat::new(crate::test_support::api_at(&server.uri()));
        let runner = SendMessageRunner::new(
            Arc::new(client),
            token_source(),
            failing_broadcaster_id_source(),
        );
        let stack = ArgStack::new();

        let (telemetry, _) = runner.execute(&bot_config("hi"), &make_ctx(&stack)).await;

        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
    }

    #[tokio::test]
    async fn user_mode_reports_a_broadcaster_id_failure_without_sending() {
        let server = MockServer::start().await;
        let client = KickSendChat::new(crate::test_support::api_at(&server.uri()));
        let runner = SendMessageRunner::new(
            Arc::new(client),
            token_source(),
            failing_broadcaster_id_source(),
        );
        let stack = ArgStack::new();

        let (telemetry, _) = runner.execute(&config("hi"), &make_ctx(&stack)).await;

        match telemetry.outcome {
            SubActionOutcome::Failed(reason) => {
                assert_eq!(
                    reason.code_or_text(),
                    "kick.broadcaster_unavailable",
                    "unresolved identity must be attributed to the broadcaster id, got: {reason:?}"
                );
            }
            other => panic!("expected Failed, got {other:?}"),
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[test]
    fn validate_config_accepts_non_empty_and_rejects_empty_missing_non_string() {
        let runner = SendMessageRunner::new(
            Arc::new(KickSendChat::new(crate::test_support::unreachable_api())),
            token_source(),
            broadcaster_id_source(42),
        );

        let cases: Vec<(&str, SubActionConfig, bool)> = vec![
            ("non-empty", config("hello"), true),
            ("empty", config(""), false),
            ("missing", BTreeMap::new(), false),
            (
                "non-string",
                BTreeMap::from([("message".to_owned(), Variant::Int(7))]),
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
        broadcaster_ids: Arc<
            dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync,
        >,
        cfg: SubActionConfig,
    ) -> (EventId, Vec<forge_events::Event>) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        let client = KickSendChat::new(crate::test_support::api_at(&server.uri()));
        let runner = SendMessageRunner::new(Arc::new(client), token_source(), broadcaster_ids);
        let stack = ArgStack::new().set("u".to_owned(), Variant::String("alice".to_owned()));
        let publisher = CapturingPublisher::default();
        let parent = EventId::new();

        runner
            .execute(&cfg, &RunContext::leaf(&stack, 0, parent, &publisher))
            .await;

        (parent, publisher.events())
    }

    fn sent_body(message_id: &str) -> serde_json::Value {
        serde_json::json!({ "data": { "is_sent": true, "message_id": message_id } })
    }

    #[tokio::test]
    async fn a_delivered_message_publishes_its_attempt_then_chat_send_caused_by_the_attempt() {
        let (parent, events) = run_against(
            reqwest::StatusCode::OK,
            sent_body("k-msg-1"),
            broadcaster_id_source(42),
            config("hi %u%"),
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
                    EventSource::Kick,
                    "chat.send.attempt",
                    serde_json::json!({ "channel": "kick", "message": "hi alice", "sent_as": "streamer" }),
                    Some(parent),
                ),
                (
                    EventSource::Kick,
                    "chat.send",
                    serde_json::json!({ "channel": "kick", "message": "hi alice", "message_id": "k-msg-1" }),
                    Some(events[0].id),
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_bot_send_announces_its_attempt_as_the_bot() {
        let (_parent, events) = run_against(
            reqwest::StatusCode::OK,
            sent_body("k-msg-2"),
            broadcaster_id_source(42),
            bot_config("hi"),
        )
        .await;

        assert_eq!(events[0].payload["sent_as"], serde_json::json!("bot"));
    }

    #[tokio::test]
    async fn a_delivered_message_without_an_id_in_the_reply_still_counts_as_sent() {
        for body in [
            serde_json::json!({ "data": {} }),
            serde_json::json!({ "unexpected": true }),
        ] {
            let (_parent, events) = run_against(
                reqwest::StatusCode::OK,
                body.clone(),
                broadcaster_id_source(42),
                config("hi"),
            )
            .await;

            let sent = forge_events::ChatSent::from_event(&events[1]);
            assert_eq!(sent.map(|sent| sent.message_id), Some(None), "{body}");
        }
    }

    #[tokio::test]
    async fn an_undelivered_message_publishes_a_failure_caused_by_its_attempt() {
        for (label, status, broadcaster_ids, delivery) in [
            (
                "kick refuses the send",
                reqwest::StatusCode::FORBIDDEN,
                broadcaster_id_source(42),
                forge_events::FailedDelivery::NotDelivered,
            ),
            (
                "kick fails mid-send",
                reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                broadcaster_id_source(42),
                forge_events::FailedDelivery::Unconfirmed,
            ),
            (
                "broadcaster id unresolved",
                reqwest::StatusCode::OK,
                failing_broadcaster_id_source(),
                forge_events::FailedDelivery::NotDelivered,
            ),
        ] {
            let (parent, events) =
                run_against(status, serde_json::json!({}), broadcaster_ids, config("hi")).await;

            let observed: Vec<_> = events
                .iter()
                .map(|event| (event.source, event.kind.as_str(), event.caused_by))
                .collect();
            assert_eq!(
                observed,
                [
                    (EventSource::Kick, "chat.send.attempt", Some(parent)),
                    (EventSource::Kick, "chat.send.failed", Some(events[0].id)),
                ],
                "{label}"
            );
            assert_eq!(
                ChatSendFailed::from_event(&events[1]).map(|failed| failed.delivery),
                Some(delivery),
                "{label}"
            );
        }
    }

    #[tokio::test]
    async fn a_message_with_no_token_to_send_with_fails_as_not_delivered() {
        let failing_token: Arc<
            dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync,
        > = Arc::new(|| {
            Box::pin(async {
                Err(PlatformError::Network {
                    reason: "token refresh failed".to_owned(),
                })
            })
        });
        let runner = SendMessageRunner::new(
            Arc::new(KickSendChat::new(crate::test_support::unreachable_api())),
            failing_token,
            broadcaster_id_source(42),
        );
        let stack = ArgStack::new();
        let publisher = CapturingPublisher::default();

        runner
            .execute(
                &config("hi"),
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
        let stack = ArgStack::new().set("u".to_owned(), Variant::String(String::new()));
        let publisher = CapturingPublisher::default();

        runner
            .execute(
                &config("%u%"),
                &RunContext::leaf(&stack, 0, EventId::new(), &publisher),
            )
            .await;

        assert_eq!(published(&publisher), vec![]);
    }
}
