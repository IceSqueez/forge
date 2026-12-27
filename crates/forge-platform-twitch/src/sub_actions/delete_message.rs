use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::ResolvedIdField;
use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const MESSAGE_ID: ResolvedIdField = ResolvedIdField {
    key: config_keys::MESSAGE_ID,
    label: "Message ID",
    default: "%message_id%",
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE_ID]);

pub(crate) struct DeleteMessageRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl DeleteMessageRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn delete(&self, message_id: &str) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = HelixRequest::new(HelixMethod::Delete, "/helix/moderation/chat")
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id)
            .query("message_id", message_id);
        step_failure::outcome(&self.transport.execute(request).await)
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
        "Deletes a specific message from Twitch chat."
    }
    fn search_text(&self) -> &str {
        "twitch chat delete remove message moderation"
    }
    fn icon_name(&self) -> &str {
        "trash"
    }
}

#[async_trait]
impl SubActionRunner for DeleteMessageRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_DELETE_MESSAGE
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
        (timer.finish(self.delete(&message_id).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{SELF_USER_ID, chat_trigger_args, make_ctx};

    mod execute {
        use super::*;

        #[tokio::test]
        async fn deletes_triggering_message_as_self_moderator() {
            let (transport, runner) = crate::test_support::runner_with(
                vec![Ok(serde_json::Value::Null)],
                DeleteMessageRunner::new,
            );

            let (telemetry, _) = runner
                .execute(
                    &runner.default_config(),
                    &make_ctx(&chat_trigger_args("abc-123")),
                )
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.last_request();
            let mut query = request.query.clone();
            query.sort();
            assert_eq!(
                (request.method, request.path, query),
                (
                    HelixMethod::Delete,
                    "/helix/moderation/chat",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("message_id".to_owned(), "abc-123".to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ]
                )
            );
        }
    }
}
