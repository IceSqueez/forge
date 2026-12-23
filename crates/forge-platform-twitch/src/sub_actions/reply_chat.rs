use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSent, EventPublisher, EventSource, TypedEvent,
};
use forge_platform_core::SenderPreference;
use forge_registry::SubActionConfig;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, EventId, PlatformId, SubActionTelemetry};

use super::fields::{ResolvedIdField, SENDER, SendAs};
use crate::account::identity::SelfIdentity;
use crate::bot_account::TwitchBotAccount;
use crate::chat::MAX_MESSAGE_LEN;
use crate::chat_sender::{ChatDelivery, ChatSenders, StepResult, failed_step, step_result};
use crate::helix::HelixTransport;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const MESSAGE: TextField = TextField {
    key: config_keys::MESSAGE,
    label: "Message",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

const PARENT_MESSAGE_ID: ResolvedIdField = ResolvedIdField {
    key: config_keys::PARENT_MESSAGE_ID,
    label: "Parent Message ID",
    default: "%message_id%",
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE, &PARENT_MESSAGE_ID, &SENDER]);

struct ReplyConfig {
    message: String,
    parent_message_id: String,
    sender: SendAs,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<ReplyConfig, ConfigProblem> {
    Ok(ReplyConfig {
        message: MESSAGE.read(config, args)?,
        parent_message_id: PARENT_MESSAGE_ID.read(config, args)?,
        sender: SENDER.read(config, args)?,
    })
}

pub(crate) struct ReplyChatRunner {
    senders: ChatSenders,
}

impl ReplyChatRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            senders: ChatSenders::new(transport, identity),
        }
    }

    pub(crate) fn with_bot(mut self, bot: Option<Arc<TwitchBotAccount>>) -> Self {
        self.senders = self.senders.with_bot(bot);
        self
    }

    async fn reply(
        &self,
        message: &str,
        parent_message_id: &str,
        sender: SenderPreference,
        events: &dyn EventPublisher,
        caused_by: EventId,
    ) -> StepResult {
        if message.chars().count() > MAX_MESSAGE_LEN {
            return failed_step(messages::message_too_long(MAX_MESSAGE_LEN));
        }
        let channel = PlatformId::Twitch.as_str();
        let attempt = ChatSendAttempt {
            channel: channel.to_owned(),
            message: message.to_owned(),
            sent_as: sender.fixed_role(),
        }
        .into_event(EventSource::Twitch, Some(caused_by));
        let attempt_id = attempt.id;
        events.publish(attempt);

        let delivery = ChatDelivery::Reply {
            text: message,
            parent_message_id,
        };
        let delivered = match self.senders.deliver_tracked(delivery, sender, events).await {
            Ok(delivered) => {
                ChatSent {
                    channel: channel.to_owned(),
                    message: message.to_owned(),
                    reply_to_message_id: Some(parent_message_id.to_owned()),
                    sent_as: Some(delivered.sender.clone()),
                    message_id: delivered.message_id,
                }
                .publish(events, EventSource::Twitch, Some(attempt_id));
                Ok(delivered.sender)
            }
            Err(failure) => {
                ChatSendFailed {
                    channel: channel.to_owned(),
                    error: failure.to_string(),
                    delivery: failure.failed_delivery(),
                }
                .publish(events, EventSource::Twitch, Some(attempt_id));
                Err(failure)
            }
        };
        step_result(delivered)
    }
}

impl StepCatalogEntry for ReplyChatRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Chat
    }
    fn label(&self) -> &str {
        "Reply to Message"
    }
    fn summary(&self) -> &str {
        "Sends a reply to a specific chat message."
    }
    fn search_text(&self) -> &str {
        "twitch chat reply respond message thread"
    }
    fn icon_name(&self) -> &str {
        "reply"
    }
}

#[async_trait]
impl SubActionRunner for ReplyChatRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_REPLY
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
        let read = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let (outcome, produced) = self
            .reply(
                &read.message,
                &read.parent_message_id,
                read.sender.0,
                ctx.publisher,
                ctx.parent_event_id,
            )
            .await;
        let mut telemetry = timer.finish(outcome);
        telemetry.produced = produced;
        (telemetry, None)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::{ArgStack, SubActionOutcome, Variant};

    use super::*;
    use crate::error::TwitchError;
    use crate::helix::HelixMethod;
    use crate::test_support::{
        MockTransport, SELF_USER_ID, TOKEN_SENTINEL, assert_failed_with_detail, chat_trigger_args,
        make_ctx, self_identity,
    };
    use forge_platform_core::SENDER_FIELD;

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
        identity: Arc<SelfIdentity>,
    ) -> (Arc<MockTransport>, ReplyChatRunner) {
        let transport = Arc::new(MockTransport::returning(response));
        let runner =
            ReplyChatRunner::new(Arc::clone(&transport) as Arc<dyn HelixTransport>, identity);
        (transport, runner)
    }

    fn sent() -> Result<serde_json::Value, TwitchError> {
        Ok(serde_json::json!({ "data": [{ "message_id": "m-1", "is_sent": true }] }))
    }

    fn config(message: &str, parent_message_id: &str) -> SubActionConfig {
        BTreeMap::from([
            ("message".to_owned(), Variant::String(message.to_owned())),
            (
                "parent_message_id".to_owned(),
                Variant::String(parent_message_id.to_owned()),
            ),
        ])
    }

    fn default_config_saying(runner: &ReplyChatRunner, message: &str) -> SubActionConfig {
        let mut config = runner.default_config();
        config.insert("message".to_owned(), Variant::String(message.to_owned()));
        config
    }

    #[tokio::test]
    async fn default_config_replies_to_the_message_that_fired_the_chat_trigger_as_self() {
        let (transport, runner) = runner_with(sent(), self_identity());
        let stack = chat_trigger_args("msg-abc-123");

        let (telemetry, _) = runner
            .execute(&default_config_saying(&runner, "hello!"), &make_ctx(&stack))
            .await;

        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        let request = transport.last_request();
        assert_eq!(request.method, HelixMethod::Post);
        assert_eq!(request.path, "/helix/chat/messages");
        let body = request.body.unwrap();
        assert_eq!(body["broadcaster_id"], SELF_USER_ID);
        assert_eq!(body["sender_id"], SELF_USER_ID);
        assert_eq!(body["message"], "hello!");
        assert_eq!(body["reply_parent_message_id"], "msg-abc-123");
    }

    #[tokio::test]
    async fn a_reply_without_text_or_a_resolved_parent_fails_before_transport_call() {
        let unresolved = ArgStack::new();
        let empty_id = chat_trigger_args("");
        let with_parent = chat_trigger_args("msg-abc-123");
        let cases: [(&str, &str, &str, &ArgStack); 4] = [
            ("empty message", "%m%", "%message_id%", &with_parent),
            ("empty parent id", "hello", "%message_id%", &empty_id),
            (
                "no chat trigger in scope",
                "hello",
                "%message_id%",
                &unresolved,
            ),
            (
                "unresolved reference beside a resolved one",
                "hello",
                "%message_id%-%typo_id%",
                &with_parent,
            ),
        ];

        for (case, message, parent, stack) in cases {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null), self_identity());
            let stack = stack
                .clone()
                .set("m".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner
                .execute(&config(message, parent), &make_ctx(&stack))
                .await;

            assert!(
                matches!(telemetry.outcome, SubActionOutcome::Failed(_)),
                "{case}"
            );
            assert_eq!(transport.call_count(), 0, "{case}");
        }
    }

    #[tokio::test]
    async fn message_limit_enforced_by_character_count_not_byte_count() {
        for (char_count, should_send) in [(500usize, true), (501, false)] {
            let (transport, runner) = runner_with(sent(), self_identity());
            let stack =
                ArgStack::new().set("msg".to_owned(), Variant::String("я".repeat(char_count)));

            let (telemetry, _) = runner
                .execute(&config("%msg%", "parent-id-fixed"), &make_ctx(&stack))
                .await;

            if should_send {
                assert_eq!(
                    telemetry.outcome,
                    SubActionOutcome::Success,
                    "{char_count}-char message must send"
                );
                assert_eq!(transport.call_count(), 1);
            } else {
                assert!(
                    matches!(telemetry.outcome, SubActionOutcome::Failed(_)),
                    "{char_count}-char message must fail"
                );
                assert_eq!(
                    transport.call_count(),
                    0,
                    "over-limit message must not reach Helix"
                );
            }
        }
    }

    #[tokio::test]
    async fn helix_4xx_surfaces_its_status_in_the_failure_detail() {
        let (_transport, runner) = runner_with(
            Err(TwitchError::Http {
                status: 400,
                body: "message_id not found".to_owned(),
            }),
            self_identity(),
        );
        let stack = ArgStack::new();

        let (telemetry, _) = runner
            .execute(&config("hello", "msg-parent-123"), &make_ctx(&stack))
            .await;

        assert_failed_with_detail(&telemetry.outcome, "twitch.request_failed", "HTTP 400");
    }

    #[tokio::test]
    async fn execute_records_the_acting_sender_only_when_the_reply_is_sent() {
        let cases: [(
            Result<serde_json::Value, TwitchError>,
            Option<serde_json::Value>,
        ); 2] = [
            (
                sent(),
                Some(serde_json::json!({ "role": "streamer", "login": "streamer" })),
            ),
            (
                Err(TwitchError::Http {
                    status: 400,
                    body: format!("message_id not found {TOKEN_SENTINEL}"),
                }),
                None,
            ),
        ];

        for (response, expected) in cases {
            let (_transport, runner) = runner_with(response, self_identity());

            let (telemetry, _) = runner
                .execute(&config("hello", "parent-1"), &make_ctx(&ArgStack::new()))
                .await;

            let recorded = telemetry
                .produced
                .get(forge_platform_core::SENT_AS_FIELD)
                .map(|json| serde_json::from_str::<serde_json::Value>(json).unwrap());
            assert_eq!(recorded, expected);
        }
    }

    #[tokio::test]
    async fn unknown_sender_is_rejected_by_validate_and_by_execute_without_a_helix_call() {
        let (transport, runner) = runner_with(sent(), self_identity());
        let mut config = config("hello", "parent-1");
        config.insert(
            SENDER_FIELD.to_owned(),
            Variant::String("moderator".to_owned()),
        );

        let validation = runner.validate_config(&config);
        let (telemetry, _) = runner.execute(&config, &make_ctx(&ArgStack::new())).await;

        assert!(validation.is_err());
        assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
        assert!(telemetry.produced.is_empty());
        assert_eq!(transport.call_count(), 0);
    }

    fn published_kinds_and_causes(
        publisher: &forge_events::test_support::CapturingPublisher,
    ) -> Vec<(EventSource, String, Option<EventId>)> {
        publisher
            .events()
            .into_iter()
            .map(|event| (event.source, event.kind, event.caused_by))
            .collect()
    }

    async fn reply_events(
        response: Result<serde_json::Value, TwitchError>,
        config: SubActionConfig,
    ) -> (EventId, Vec<forge_events::Event>) {
        let (_transport, runner) = runner_with(response, self_identity());
        let publisher = forge_events::test_support::CapturingPublisher::default();
        let parent = EventId::new();
        let stack = ArgStack::new();

        runner
            .execute(&config, &RunContext::leaf(&stack, 0, parent, &publisher))
            .await;

        (parent, publisher.events())
    }

    #[tokio::test]
    async fn a_sent_reply_publishes_its_attempt_then_chat_send_with_the_message_id() {
        let (parent, events) = reply_events(sent(), config("hello", "parent-1")).await;

        let observed: Vec<_> = events
            .iter()
            .map(|event| (event.kind.as_str(), event.payload.clone(), event.caused_by))
            .collect();
        assert_eq!(
            observed,
            vec![
                (
                    "chat.send.attempt",
                    serde_json::json!({ "channel": "twitch", "message": "hello" }),
                    Some(parent),
                ),
                (
                    "chat.send",
                    serde_json::json!({
                        "channel": "twitch",
                        "message": "hello",
                        "reply_to_message_id": "parent-1",
                        "sent_as": { "role": "streamer", "login": "streamer" },
                        "message_id": "m-1",
                    }),
                    Some(events[0].id),
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_reply_pinned_to_a_sender_announces_that_role_in_its_attempt() {
        for (wire, role) in [("streamer", "streamer"), ("bot", "bot")] {
            let mut config = config("hello", "parent-1");
            config.insert(SENDER_FIELD.to_owned(), Variant::String(wire.to_owned()));

            let (_parent, events) = reply_events(sent(), config).await;

            assert_eq!(
                events[0].payload["sent_as"],
                serde_json::json!(role),
                "{wire}"
            );
        }
    }

    #[tokio::test]
    async fn a_failed_reply_publishes_a_failure_caused_by_its_attempt_with_its_delivery_class() {
        for (response, delivery) in [
            (
                Err(TwitchError::Http {
                    status: 400,
                    body: "message_id not found".to_owned(),
                }),
                forge_events::FailedDelivery::NotDelivered,
            ),
            (
                Err(TwitchError::Http {
                    status: 503,
                    body: "unavailable".to_owned(),
                }),
                forge_events::FailedDelivery::Unconfirmed,
            ),
            (
                Ok(serde_json::json!({ "data": [] })),
                forge_events::FailedDelivery::Unconfirmed,
            ),
        ] {
            let (parent, events) = reply_events(response, config("hello", "parent-1")).await;

            let observed: Vec<_> = events
                .iter()
                .map(|event| (event.kind.as_str(), event.caused_by))
                .collect();
            assert_eq!(
                (
                    observed,
                    ChatSendFailed::from_event(&events[1]).map(|failed| failed.delivery)
                ),
                (
                    vec![
                        ("chat.send.attempt", Some(parent)),
                        ("chat.send.failed", Some(events[0].id)),
                    ],
                    Some(delivery)
                ),
                "{delivery:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_over_limit_reply_publishes_no_attempt() {
        let (_transport, runner) = runner_with(sent(), self_identity());
        let publisher = forge_events::test_support::CapturingPublisher::default();
        let stack = ArgStack::new().set("msg".to_owned(), Variant::String("я".repeat(501)));

        runner
            .execute(
                &config("%msg%", "parent-1"),
                &RunContext::leaf(&stack, 0, EventId::new(), &publisher),
            )
            .await;

        assert_eq!(published_kinds_and_causes(&publisher), vec![]);
    }
}
