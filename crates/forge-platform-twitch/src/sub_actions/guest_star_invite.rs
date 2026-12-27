use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::guest_star::{GUEST_LOGIN, GuestStarContext, SESSION_ID};
use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SESSION_ID, &GUEST_LOGIN]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String), ConfigProblem> {
    Ok((
        SESSION_ID.read(config, args)?,
        GUEST_LOGIN.read(config, args)?,
    ))
}

pub(crate) struct GuestStarInviteRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl GuestStarInviteRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn invite(&self, session_id: &str, target_login: &str) -> SubActionOutcome {
        let ctx =
            match GuestStarContext::resolve(self.transport.as_ref(), &self.identity, target_login)
                .await
            {
                Ok(c) => c,
                Err(e) => {
                    return step_failure::failed(&e);
                }
            };
        let request = HelixRequest::new(HelixMethod::Post, "/helix/guest_star/invites")
            .query("broadcaster_id", ctx.self_id.clone())
            .query("moderator_id", ctx.self_id)
            .query("session_id", session_id.to_owned())
            .query("guest_id", ctx.guest_id);
        match self.transport.execute(request).await {
            Ok(_) => SubActionOutcome::Success,
            Err(e) => step_failure::failed(&e),
        }
    }
}

impl StepCatalogEntry for GuestStarInviteRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Send Guest Star Invite"
    }
    fn summary(&self) -> &str {
        "Invites a viewer to join the active Guest Star session."
    }
    fn search_text(&self) -> &str {
        "twitch guest star invite collab session viewer join"
    }
    fn icon_name(&self) -> &str {
        "user-plus"
    }
}

#[async_trait]
impl SubActionRunner for GuestStarInviteRunner {
    fn id(&self) -> &str {
        sub_action_ids::GUEST_STAR_INVITE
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
        let (session_id, target_login) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (
            timer.finish(self.invite(&session_id, &target_login).await),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sub_actions::tests::{Harness, config, sorted_query};
    use crate::test_support::{SELF_USER_ID, users_fixture};
    use forge_types::Variant;

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_invite_for_resolved_guest() {
            let harness =
                Harness::signed_in(vec![users_fixture("55"), Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "guest_star.session_id".to_owned(),
                Variant::String("SESSION-XYZ".to_owned()),
            );

            let (outcome, output) = harness
                .run(
                    sub_action_ids::GUEST_STAR_INVITE,
                    &config(&[
                        ("session_id", "%guest_star.session_id%"),
                        ("target_user_login", "ghost"),
                    ]),
                    &stack,
                )
                .await;

            assert_eq!(
                (outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let act = harness.transport.request(1);
            assert_eq!(
                (act.method, act.path, sorted_query(&act)),
                (
                    HelixMethod::Post,
                    "/helix/guest_star/invites",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("guest_id".to_owned(), "55".to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("session_id".to_owned(), "SESSION-XYZ".to_owned()),
                    ]
                )
            );
        }
    }
}
