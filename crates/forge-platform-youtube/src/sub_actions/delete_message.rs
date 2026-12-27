use std::sync::Arc;

use async_trait::async_trait;
use forge_events::Event;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::step_failure;
use crate::chat::chat_poller::events::tombstone_event;
use crate::chat::send_chat::YouTubeSendChat;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const KIND_ID: &str = sub_action_ids::CHAT_DELETE_MESSAGE;
const MESSAGE_ID_VARIABLE: &str = "%message_id%";
const UNRESOLVED_REFERENCE_MARKER: char = '%';

const MESSAGE_ID: TextField = TextField {
    key: config_keys::MESSAGE_ID,
    label: "Message ID",
    editor: TextEditor::Line {
        placeholder: MESSAGE_ID_VARIABLE,
    },
    default: MESSAGE_ID_VARIABLE,
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE_ID]);

pub(crate) struct DeleteMessageRunner {
    sender: Arc<YouTubeSendChat>,
}

impl DeleteMessageRunner {
    pub(crate) fn new(sender: Arc<YouTubeSendChat>) -> Self {
        Self { sender }
    }
}

impl StepCatalogEntry for DeleteMessageRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Delete Message"
    }
    fn summary(&self) -> &str {
        "Removes a message from the active YouTube live chat by its resource id."
    }
    fn search_text(&self) -> &str {
        "youtube chat delete remove message moderation live"
    }
    fn icon_name(&self) -> &str {
        "delete"
    }
}

#[async_trait]
impl SubActionRunner for DeleteMessageRunner {
    fn id(&self) -> &str {
        KIND_ID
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
        let message_id = match MESSAGE_ID.read(config, ctx.arg_stack) {
            Ok(message_id) => message_id,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        if message_id.contains(UNRESOLVED_REFERENCE_MARKER) {
            return (
                timer.failed(messages::unresolved_reference(config_keys::MESSAGE_ID).into()),
                None,
            );
        }

        let outcome = step_failure::outcome(&self.sender.delete(&message_id).await);
        if matches!(outcome, SubActionOutcome::Success) {
            let deleted = tombstone_event(message_id);
            ctx.publisher.publish(Event::child_of(
                deleted.source,
                deleted.kind,
                deleted.payload,
                ctx.parent_event_id,
            ));
        }
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_events::Event;
    use forge_events::test_support::{CapturingPublisher, NullPublisher};
    use forge_types::EventId;
    use forge_types::{ChatModerationAction, ChatModerationPayload, ChatPayload};
    use futures::future::BoxFuture;
    use rstest::rstest;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use forge_registry::TriggerKindDescriptor;

    use super::*;
    use crate::broadcast::live_chat_id::LiveChatIdHandle;
    use forge_types::SubActionOutcome;
    use forge_types::Variant;
    use std::collections::BTreeMap;

    fn make_ctx(stack: &ArgStack) -> RunContext<'_> {
        RunContext::leaf(stack, 0, EventId::new(), &NullPublisher)
    }

    fn token_source() -> Arc<
        dyn Fn() -> BoxFuture<'static, Result<String, forge_platform_core::PlatformError>>
            + Send
            + Sync,
    > {
        Arc::new(|| Box::pin(async { Ok("yt-token".to_owned()) }))
    }

    fn runner_on(server: &MockServer) -> DeleteMessageRunner {
        let handle = LiveChatIdHandle::new();
        let sender = YouTubeSendChat::new(
            crate::endpoints_test_support::data_api_at(&server.uri()),
            token_source(),
            handle,
        );
        DeleteMessageRunner::new(Arc::new(sender))
    }

    fn config(message_id: &str) -> SubActionConfig {
        BTreeMap::from([(
            "message_id".to_owned(),
            Variant::String(message_id.to_owned()),
        )])
    }

    fn chat_trigger_event() -> Event {
        Event::new(
            forge_events::EventSource::YouTube,
            "youtube.chat.message",
            serde_json::json!({
                "message_id": "LCC.abc-123",
                "message_text": "!roll 1d6",
                "author": { "display_name": "Viewer", "channel_id": "UCabc" }
            }),
        )
    }

    fn validating_runner() -> DeleteMessageRunner {
        DeleteMessageRunner::new(Arc::new(YouTubeSendChat::new(
            crate::endpoints_test_support::unreachable_data_api(),
            token_source(),
            LiveChatIdHandle::new(),
        )))
    }

    async fn server_answering_delete(status: reqwest::StatusCode) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/liveChat/messages"))
            .and(query_param("id", "LCC.gone-1"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        server
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn deletes_interpolated_message_id() {
            let server = MockServer::start().await;
            Mock::given(method("DELETE"))
                .and(path("/liveChat/messages"))
                .and(query_param("id", "abc-123"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;

            let runner = runner_on(&server);
            let stack =
                ArgStack::new().set("mid".to_owned(), Variant::String("abc-123".to_owned()));

            let (telemetry, _) = runner.execute(&config("%mid%"), &make_ctx(&stack)).await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        }

        #[tokio::test]
        async fn publishes_message_deleted_caused_by_step_when_delete_succeeds() {
            let server = server_answering_delete(reqwest::StatusCode::NO_CONTENT).await;
            let runner = runner_on(&server);
            let bus = CapturingPublisher::default();
            let parent = EventId::new();
            let stack = ArgStack::new();
            let ctx = RunContext::leaf(&stack, 0, parent, &bus);

            let (telemetry, _) = runner.execute(&config("LCC.gone-1"), &ctx).await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let published = bus.events();
            assert_eq!(published.len(), 1);
            let deleted = &published[0];
            assert_eq!(deleted.kind, "youtube.chat.message_deleted");
            assert_eq!(deleted.caused_by, Some(parent));
            assert!(deleted.payload.get(ChatPayload::KEY).is_none());
            assert_eq!(
                serde_json::from_value::<ChatModerationPayload>(
                    deleted.payload[ChatModerationPayload::KEY].clone()
                )
                .unwrap()
                .action,
                ChatModerationAction::DeleteMessage {
                    message_id: "LCC.gone-1".to_owned()
                }
            );
        }

        #[tokio::test]
        async fn publishes_nothing_when_delete_is_rejected() {
            let server = server_answering_delete(reqwest::StatusCode::FORBIDDEN).await;
            let runner = runner_on(&server);
            let bus = CapturingPublisher::default();
            let stack = ArgStack::new();
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &bus);

            let (telemetry, _) = runner.execute(&config("LCC.gone-1"), &ctx).await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert!(bus.events().is_empty());
        }

        #[tokio::test]
        async fn fails_without_request_when_message_id_is_blank() {
            let server = MockServer::start().await;
            let runner = runner_on(&server);
            let blank = ArgStack::new().set("mid".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner.execute(&config("%mid%"), &make_ctx(&blank)).await;

            assert_eq!(
                (
                    telemetry.outcome,
                    server.received_requests().await.unwrap().len()
                ),
                (
                    crate::sub_actions::rejected_config(
                        KIND_ID,
                        forge_registry::ConfigProblem::field(
                            crate::vocabulary::config_keys::MESSAGE_ID,
                            forge_registry::ConfigReason::Required,
                        ),
                    ),
                    0
                )
            );
        }

        #[rstest]
        #[case::bare("%message_id%")]
        #[case::prefixed("prefix-%missing%")]
        #[tokio::test]
        async fn fails_without_request_when_message_id_is_unresolved(#[case] template: &str) {
            let server = MockServer::start().await;
            let runner = runner_on(&server);

            let (telemetry, _) = runner
                .execute(&config(template), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                (
                    telemetry.outcome,
                    server.received_requests().await.unwrap().len()
                ),
                (
                    SubActionOutcome::Failed(
                        crate::vocabulary::messages::unresolved_reference(
                            crate::vocabulary::config_keys::MESSAGE_ID,
                        )
                        .into(),
                    ),
                    0
                )
            );
        }
    }

    mod default_config {
        use super::*;

        #[rstest]
        #[case::chat_message(
            crate::triggers::chat_message::ChatMessageDescriptor.build_arg_stack(&chat_trigger_event())
        )]
        #[case::chat_command(
            crate::triggers::chat_command::ChatCommandDescriptor.build_arg_stack(&chat_trigger_event())
        )]
        #[tokio::test]
        async fn deletes_triggering_message(#[case] stack: ArgStack) {
            let server = MockServer::start().await;
            Mock::given(method("DELETE"))
                .and(path("/liveChat/messages"))
                .and(query_param("id", "LCC.abc-123"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;
            let runner = runner_on(&server);

            let (telemetry, _) = runner
                .execute(&runner.default_config(), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::non_empty(config("msg-1"))]
        #[case::missing_uses_trigger_id(BTreeMap::new())]
        fn accepts_message_id(#[case] cfg: SubActionConfig) {
            assert!(validating_runner().validate_config(&cfg).is_ok());
        }

        #[rstest]
        #[case::empty(config(""))]
        #[case::whitespace(config(" \t "))]
        fn rejects_blank_message_id(#[case] cfg: SubActionConfig) {
            assert!(validating_runner().validate_config(&cfg).is_err());
        }
    }
}
