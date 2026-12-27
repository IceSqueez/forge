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

const TERM_ID_TEMPLATE: &str = "%blocked_term.id%";

const TERM_ID: TextField = TextField {
    key: config_keys::TERM_ID,
    label: "Blocked Term ID",
    editor: TextEditor::Line {
        placeholder: TERM_ID_TEMPLATE,
    },
    default: TERM_ID_TEMPLATE,
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TERM_ID]);

pub(crate) struct RemoveBlockedTermRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl RemoveBlockedTermRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

impl StepCatalogEntry for RemoveBlockedTermRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Remove Blocked Term"
    }
    fn summary(&self) -> &str {
        "Removes a term from the AutoMod blocked terms list by its ID."
    }
    fn search_text(&self) -> &str {
        "twitch automod blocked term remove delete unblock word phrase moderation"
    }
    fn icon_name(&self) -> &str {
        "slash-off"
    }
}

#[async_trait]
impl SubActionRunner for RemoveBlockedTermRunner {
    fn id(&self) -> &str {
        sub_action_ids::AUTOMOD_REMOVE_BLOCKED_TERM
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
        let term_id = match TERM_ID.read(config, ctx.arg_stack) {
            Ok(term_id) => term_id,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = delete_blocked_term(&self.transport, &self.identity, &term_id).await;
        (timer.finish(outcome), None)
    }
}

async fn delete_blocked_term(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    term_id: &str,
) -> SubActionOutcome {
    let user_id = match identity.user_id().await {
        Ok(id) => id,
        Err(e) => return step_failure::failed(&e),
    };
    let request = HelixRequest::new(HelixMethod::Delete, "/helix/moderation/blocked_terms")
        .query("broadcaster_id", user_id.clone())
        .query("moderator_id", user_id)
        .query("id", term_id.to_owned());
    match transport.execute(request).await {
        Ok(_) => SubActionOutcome::Success,
        Err(e) => step_failure::failed(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{SELF_USER_ID, make_ctx};
    use forge_types::Variant;

    mod execute {
        use super::*;

        #[tokio::test]
        async fn deletes_interpolated_term_without_body() {
            let (transport, runner) = crate::test_support::runner_with(
                vec![Ok(serde_json::Value::Null)],
                RemoveBlockedTermRunner::new,
            );
            let stack = ArgStack::new().set(
                "blocked_term.id".to_owned(),
                Variant::String("bt99".to_owned()),
            );

            let (telemetry, out) = runner
                .execute(&CONFIG.default_config(), &make_ctx(&stack))
                .await;

            assert_eq!(
                (telemetry.outcome, out.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = transport.request(0);
            let mut query = request.query.clone();
            query.sort();
            assert_eq!(
                (request.method, request.path, query, request.body),
                (
                    HelixMethod::Delete,
                    "/helix/moderation/blocked_terms",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("id".to_owned(), "bt99".to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ],
                    None
                )
            );
        }
    }
}
