use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::guest_star::{GUEST_LOGIN, GuestStarContext, SESSION_ID, SLOT_ID};
use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

pub(crate) const GUEST_SLOT_CONFIG: ConfigSpec =
    ConfigSpec::new(&[&SESSION_ID, &GUEST_LOGIN, &SLOT_ID]);

pub(crate) struct GuestSlot {
    pub(crate) session_id: String,
    pub(crate) target_login: String,
    pub(crate) slot_id: String,
}

impl GuestSlot {
    pub(crate) fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        Ok(Self {
            session_id: SESSION_ID.read(config, args)?,
            target_login: GUEST_LOGIN.read(config, args)?,
            slot_id: SLOT_ID.read(config, args)?,
        })
    }
}

pub(crate) struct GuestStarAssignSlotRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl GuestStarAssignSlotRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn assign(&self, slot: &GuestSlot) -> SubActionOutcome {
        let ctx = match GuestStarContext::resolve(
            self.transport.as_ref(),
            &self.identity,
            &slot.target_login,
        )
        .await
        {
            Ok(c) => c,
            Err(e) => {
                return step_failure::failed(&e);
            }
        };
        let request = HelixRequest::new(HelixMethod::Post, "/helix/guest_star/slot")
            .query("broadcaster_id", ctx.self_id.clone())
            .query("moderator_id", ctx.self_id)
            .query("session_id", slot.session_id.clone())
            .query("guest_id", ctx.guest_id)
            .query("slot_id", slot.slot_id.clone());
        match self.transport.execute(request).await {
            Ok(_) => SubActionOutcome::Success,
            Err(e) => step_failure::failed(&e),
        }
    }
}

impl StepCatalogEntry for GuestStarAssignSlotRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Assign Guest Star Slot"
    }
    fn summary(&self) -> &str {
        "Assigns an invited guest to a numbered slot in the Guest Star session."
    }
    fn search_text(&self) -> &str {
        "twitch guest star slot assign seat layout collab session"
    }
    fn icon_name(&self) -> &str {
        "layout"
    }
}

#[async_trait]
impl SubActionRunner for GuestStarAssignSlotRunner {
    fn id(&self) -> &str {
        sub_action_ids::GUEST_STAR_ASSIGN_SLOT
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(GUEST_SLOT_CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let slot = match GuestSlot::read(config, ctx.arg_stack) {
            Ok(slot) => slot,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.assign(&slot).await), None)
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
        async fn posts_slot_for_resolved_guest() {
            let harness =
                Harness::signed_in(vec![users_fixture("55"), Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "guest_star.session_id".to_owned(),
                Variant::String("SESSION-XYZ".to_owned()),
            );

            let (outcome, _) = harness
                .run(
                    sub_action_ids::GUEST_STAR_ASSIGN_SLOT,
                    &config(&[
                        ("session_id", "%guest_star.session_id%"),
                        ("target_user_login", "ghost"),
                        ("slot_id", "3"),
                    ]),
                    &stack,
                )
                .await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let act = harness.transport.request(1);
            assert_eq!(
                (act.method, act.path, sorted_query(&act)),
                (
                    HelixMethod::Post,
                    "/helix/guest_star/slot",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("guest_id".to_owned(), "55".to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("session_id".to_owned(), "SESSION-XYZ".to_owned()),
                        ("slot_id".to_owned(), "3".to_owned()),
                    ]
                )
            );
        }
    }
}
