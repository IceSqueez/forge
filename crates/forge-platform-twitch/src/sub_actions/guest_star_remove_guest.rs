use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::guest_star::GuestStarContext;
use super::guest_star_assign_slot::{GUEST_SLOT_CONFIG, GuestSlot};
use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

pub(crate) struct GuestStarRemoveGuestRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl GuestStarRemoveGuestRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn remove(&self, slot: &GuestSlot) -> SubActionOutcome {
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
        let request = HelixRequest::new(HelixMethod::Delete, "/helix/guest_star/slot")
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

impl StepCatalogEntry for GuestStarRemoveGuestRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Remove Guest Star Guest"
    }
    fn summary(&self) -> &str {
        "Removes a guest from their slot in the active Guest Star session."
    }
    fn search_text(&self) -> &str {
        "twitch guest star remove kick guest slot session collab"
    }
    fn icon_name(&self) -> &str {
        "user-minus"
    }
}

#[async_trait]
impl SubActionRunner for GuestStarRemoveGuestRunner {
    fn id(&self) -> &str {
        sub_action_ids::GUEST_STAR_REMOVE_GUEST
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
        (timer.finish(self.remove(&slot).await), None)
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
        async fn deletes_slot_of_resolved_guest() {
            let harness =
                Harness::signed_in(vec![users_fixture("55"), Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "guest_star.session_id".to_owned(),
                Variant::String("SESSION-XYZ".to_owned()),
            );

            let (outcome, _) = harness
                .run(
                    sub_action_ids::GUEST_STAR_REMOVE_GUEST,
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
                    HelixMethod::Delete,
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
