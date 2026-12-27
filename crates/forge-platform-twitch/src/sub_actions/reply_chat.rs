use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{EventPublisher, EventSource, SendOrigin};
use forge_platform_core::{ChatSendOutcome, ChatSendTranscript, SenderPreference};
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, EventId, PlatformId, SubActionConfig, SubActionTelemetry};

use super::fields::{ResolvedIdField, SENDER, SendAs};
use crate::account::identity::SelfIdentity;
use crate::bot_account::TwitchBotAccount;
use crate::chat::MAX_MESSAGE_LEN;
use crate::chat_sender::{ChatDelivery, ChatSenders, StepResult, failed_step, step_result};
use crate::helix::HelixTransport;
use crate::step_failure;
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
        let transcript = ChatSendTranscript::reply(
            EventSource::Twitch,
            PlatformId::Twitch.as_str(),
            message,
            parent_message_id,
        );
        let outcomes_caused_by = transcript
            .attempt(SendOrigin::Automation, sender.fixed_role(), caused_by)
            .map_or(caused_by, |attempt| {
                let attempt_id = attempt.id;
                events.publish(attempt);
                attempt_id
            });

        let delivery = ChatDelivery::Reply {
            text: message,
            parent_message_id,
        };
        let (outcome, step): (ChatSendOutcome, _) =
            match self.senders.deliver_tracked(delivery, sender, events).await {
                Ok(delivered) => {
                    let step = step_result(Ok(delivered.sender.clone()));
                    (Ok(delivered.into_sent_chat()), step)
                }
                Err(undelivered) => {
                    let step = failed_step(step_failure::helix_message(&undelivered.error));
                    (Err(undelivered.into_failure()), step)
                }
            };
        events.publish(transcript.outcome(&outcome, outcomes_caused_by));
        step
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
    use rstest::rstest;

    use super::*;
    use crate::error::TwitchError;
    use crate::helix::HelixMethod;
    use crate::test_support::{MockTransport, SELF_USER_ID, chat_trigger_args, make_ctx};
    use forge_platform_core::SENDER_FIELD;

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, ReplyChatRunner) {
        crate::test_support::runner_with(vec![response], ReplyChatRunner::new)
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

    async fn reply_events(
        response: Result<serde_json::Value, TwitchError>,
        config: SubActionConfig,
        stack: ArgStack,
    ) -> (EventId, Vec<forge_events::Event>) {
        let (_transport, runner) = runner_with(response);
        let publisher = forge_events::test_support::CapturingPublisher::default();
        let parent = EventId::new();

        runner
            .execute(&config, &RunContext::leaf(&stack, 0, parent, &publisher))
            .await;

        (parent, publisher.events())
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn replies_to_triggering_message_as_self() {
            let (transport, runner) = runner_with(sent());
            let mut stored = runner.default_config();
            stored.insert("message".to_owned(), Variant::String("hello!".to_owned()));

            let (telemetry, _) = runner
                .execute(&stored, &make_ctx(&chat_trigger_args("msg-abc-123")))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.last_request();
            let body = request.body.unwrap();
            assert_eq!(
                (
                    request.method,
                    request.path,
                    &body["broadcaster_id"],
                    &body["sender_id"],
                    &body["message"],
                    &body["reply_parent_message_id"]
                ),
                (
                    HelixMethod::Post,
                    "/helix/chat/messages",
                    &serde_json::json!(SELF_USER_ID),
                    &serde_json::json!(SELF_USER_ID),
                    &serde_json::json!("hello!"),
                    &serde_json::json!("msg-abc-123")
                )
            );
        }
    }

    mod events {
        use super::*;

        #[tokio::test]
        async fn sent_reply_publishes_attempt_then_chat_send() {
            let (parent, events) =
                reply_events(sent(), config("hello", "parent-1"), ArgStack::new()).await;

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

        #[rstest]
        #[case::streamer("streamer")]
        #[case::bot("bot")]
        #[tokio::test]
        async fn attempt_announces_pinned_sender(#[case] role: &str) {
            let mut stored = config("hello", "parent-1");
            stored.insert(SENDER_FIELD.to_owned(), Variant::String(role.to_owned()));

            let (_parent, events) = reply_events(sent(), stored, ArgStack::new()).await;

            assert_eq!(events[0].payload["sent_as"], serde_json::json!(role));
        }

        #[tokio::test]
        async fn failed_reply_publishes_failure_caused_by_attempt() {
            let refused = Err(TwitchError::Http {
                status: 400,
                body: "message_id not found".to_owned(),
            });

            let (parent, events) =
                reply_events(refused, config("hello", "parent-1"), ArgStack::new()).await;

            let observed: Vec<_> = events
                .iter()
                .map(|event| (event.kind.as_str(), event.caused_by))
                .collect();
            assert_eq!(
                observed,
                vec![
                    ("chat.send.attempt", Some(parent)),
                    ("chat.send.failed", Some(events[0].id)),
                ]
            );
        }

        #[tokio::test]
        async fn over_limit_reply_publishes_nothing() {
            let stack = ArgStack::new().set(
                "msg".to_owned(),
                Variant::String("я".repeat(MAX_MESSAGE_LEN + 1)),
            );

            let (_parent, events) = reply_events(sent(), config("%msg%", "parent-1"), stack).await;

            assert!(events.is_empty(), "{events:?}");
        }
    }
}
