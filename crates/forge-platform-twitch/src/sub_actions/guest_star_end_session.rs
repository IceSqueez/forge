use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::guest_star::SESSION_ID;
use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SESSION_ID]);

pub(crate) struct GuestStarEndSessionRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl GuestStarEndSessionRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn end(&self, session_id: &str) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => {
                return step_failure::failed(&e);
            }
        };
        let request = HelixRequest::new(HelixMethod::Delete, "/helix/guest_star/session")
            .query("broadcaster_id", user_id)
            .query("session_id", session_id.to_owned());
        match self.transport.execute(request).await {
            Ok(_) => SubActionOutcome::Success,
            Err(e) => step_failure::failed(&e),
        }
    }
}

impl StepCatalogEntry for GuestStarEndSessionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "End Guest Star Session"
    }
    fn summary(&self) -> &str {
        "Ends the active Guest Star session for the broadcaster's channel."
    }
    fn search_text(&self) -> &str {
        "twitch guest star session end close stop collab"
    }
    fn icon_name(&self) -> &str {
        "x-circle"
    }
}

#[async_trait]
impl SubActionRunner for GuestStarEndSessionRunner {
    fn id(&self) -> &str {
        sub_action_ids::GUEST_STAR_END_SESSION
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
        let session_id = match SESSION_ID.read(config, ctx.arg_stack) {
            Ok(session_id) => session_id,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.end(&session_id).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sub_actions::tests::{Harness, config, sorted_query};
    use crate::test_support::SELF_USER_ID;
    use forge_types::Variant;

    mod execute {
        use super::*;

        #[tokio::test]
        async fn deletes_interpolated_session_without_moderator() {
            let harness = Harness::signed_in(vec![Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "guest_star.session_id".to_owned(),
                Variant::String("SESSION-END".to_owned()),
            );

            let (outcome, output) = harness
                .run(
                    sub_action_ids::GUEST_STAR_END_SESSION,
                    &config(&[("session_id", "%guest_star.session_id%")]),
                    &stack,
                )
                .await;

            assert_eq!(
                (outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = harness.transport.request(0);
            assert_eq!(
                (
                    request.method,
                    request.path,
                    sorted_query(&request),
                    request.body
                ),
                (
                    HelixMethod::Delete,
                    "/helix/guest_star/session",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("session_id".to_owned(), "SESSION-END".to_owned()),
                    ],
                    None
                )
            );
        }
    }
}
