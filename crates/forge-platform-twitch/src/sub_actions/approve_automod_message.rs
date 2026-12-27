use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const KIND_ID: &str = sub_action_ids::AUTOMOD_APPROVE_MESSAGE;
const MESSAGE_ID_TEMPLATE: &str = "%automod.message_id%";

const MESSAGE_ID: TextField = TextField {
    key: config_keys::MESSAGE_ID,
    label: "Message ID",
    editor: TextEditor::Line {
        placeholder: MESSAGE_ID_TEMPLATE,
    },
    default: MESSAGE_ID_TEMPLATE,
    required: true,
};

pub(crate) const AUTOMOD_CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE_ID]);

pub(crate) struct ApproveAutomodMessageRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl ApproveAutomodMessageRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

async fn manage_automod_message(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    message_id: &str,
    action: &str,
) -> SubActionOutcome {
    let user_id = match identity.user_id().await {
        Ok(id) => id,
        Err(e) => return step_failure::failed(&e),
    };
    let body = serde_json::json!({
        "user_id": user_id,
        "msg_id": message_id,
        "action": action,
    });
    let request =
        HelixRequest::new(HelixMethod::Post, "/helix/moderation/automod/message").body(body);
    match transport.execute(request).await {
        Ok(_) => SubActionOutcome::Success,
        Err(e) => step_failure::failed(&e),
    }
}

pub(crate) async fn execute_automod_runner(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    kind_id: &str,
    action: &str,
    config: &SubActionConfig,
    ctx: &RunContext<'_>,
) -> (SubActionTelemetry, Option<ArgStack>) {
    let timer = StepTimer::start(ctx, kind_id);
    let message_id = match MESSAGE_ID.read(config, ctx.arg_stack) {
        Ok(message_id) => message_id,
        Err(problem) => return (timer.invalid_config(&problem), None),
    };
    let outcome = manage_automod_message(transport, identity, &message_id, action).await;
    (timer.finish(outcome), None)
}

impl StepCatalogEntry for ApproveAutomodMessageRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Approve AutoMod Message"
    }
    fn summary(&self) -> &str {
        "Allows a message held by AutoMod to appear in chat."
    }
    fn search_text(&self) -> &str {
        "twitch automod approve allow message held moderation"
    }
    fn icon_name(&self) -> &str {
        "check"
    }
}

#[async_trait]
impl SubActionRunner for ApproveAutomodMessageRunner {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(AUTOMOD_CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        execute_automod_runner(
            &self.transport,
            &self.identity,
            KIND_ID,
            "ALLOW",
            config,
            ctx,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helix::HelixMethod;
    use crate::sub_actions::tests::Harness;
    use crate::test_support::SELF_USER_ID;
    use forge_types::Variant;
    use rstest::rstest;

    mod execute {
        use super::*;

        #[rstest]
        #[case::approve(sub_action_ids::AUTOMOD_APPROVE_MESSAGE, "ALLOW")]
        #[case::deny(sub_action_ids::AUTOMOD_DENY_MESSAGE, "DENY")]
        #[tokio::test]
        async fn posts_verdict_for_interpolated_message(#[case] id: &str, #[case] action: &str) {
            let harness = Harness::signed_in(vec![Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "automod.message_id".to_owned(),
                Variant::String("msg77".to_owned()),
            );

            let (outcome, output) = harness
                .run(id, &AUTOMOD_CONFIG.default_config(), &stack)
                .await;

            assert_eq!(
                (outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = harness.transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query, request.body),
                (
                    HelixMethod::Post,
                    "/helix/moderation/automod/message",
                    Vec::new(),
                    Some(serde_json::json!({
                        "user_id": SELF_USER_ID,
                        "msg_id": "msg77",
                        "action": action,
                    }))
                )
            );
        }
    }
}
