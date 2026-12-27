use crate::step_failure;
use crate::vocabulary::sub_action_ids;
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};

pub(crate) struct ClearChatRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl ClearChatRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn clear(&self) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = HelixRequest::new(HelixMethod::Delete, "/helix/moderation/chat")
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id);
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for ClearChatRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Clear Chat"
    }
    fn summary(&self) -> &str {
        "Clears all messages from Twitch chat."
    }
    fn search_text(&self) -> &str {
        "twitch chat clear wipe moderation purge"
    }
    fn icon_name(&self) -> &str {
        "eraser"
    }
}

#[async_trait]
impl SubActionRunner for ClearChatRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_CLEAR
    }

    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());

        let outcome = self.clear().await;

        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{SELF_USER_ID, make_ctx};
    use std::collections::BTreeMap;

    mod execute {
        use super::*;

        #[tokio::test]
        async fn clears_whole_chat_as_self_moderator() {
            let (transport, runner) = crate::test_support::runner_with(
                vec![Ok(serde_json::Value::Null)],
                ClearChatRunner::new,
            );

            let (telemetry, _) = runner
                .execute(&BTreeMap::new(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.last_request();
            assert_eq!(
                (request.method, request.path, request.query),
                (
                    HelixMethod::Delete,
                    "/helix/moderation/chat",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ]
                )
            );
        }
    }
}
