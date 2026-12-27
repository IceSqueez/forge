use crate::step_failure;
use crate::vocabulary::sub_action_ids;
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};

async fn set_shield(
    transport: &dyn HelixTransport,
    identity: &SelfIdentity,
    is_active: bool,
) -> SubActionOutcome {
    let self_id = match identity.user_id().await {
        Ok(id) => id,
        Err(e) => return step_failure::failed(&e),
    };
    let request = HelixRequest::new(HelixMethod::Put, "/helix/moderation/shield_mode")
        .query("broadcaster_id", self_id.clone())
        .query("moderator_id", self_id)
        .body(serde_json::json!({ "is_active": is_active }));
    step_failure::outcome(&transport.execute(request).await)
}

struct ShieldSwitch {
    id: &'static str,
    is_active: bool,
    label: &'static str,
    summary: &'static str,
    search_text: &'static str,
    icon_name: &'static str,
}

const SHIELD_ON: ShieldSwitch = ShieldSwitch {
    id: sub_action_ids::MODERATION_SHIELD_MODE_ON,
    is_active: true,
    label: "Enable Shield Mode",
    summary: "Activates Shield Mode on the broadcaster's channel.",
    search_text: "twitch moderation shield mode on enable activate protect",
    icon_name: "shield",
};

const SHIELD_OFF: ShieldSwitch = ShieldSwitch {
    id: sub_action_ids::MODERATION_SHIELD_MODE_OFF,
    is_active: false,
    label: "Disable Shield Mode",
    summary: "Deactivates Shield Mode on the broadcaster's channel.",
    search_text: "twitch moderation shield mode off disable deactivate",
    icon_name: "shield-off",
};

pub(crate) struct ShieldModeRunner {
    switch: ShieldSwitch,
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl ShieldModeRunner {
    pub(crate) fn on(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            switch: SHIELD_ON,
            transport,
            identity,
        }
    }

    pub(crate) fn off(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            switch: SHIELD_OFF,
            transport,
            identity,
        }
    }
}

impl StepCatalogEntry for ShieldModeRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        self.switch.label
    }
    fn summary(&self) -> &str {
        self.switch.summary
    }
    fn search_text(&self) -> &str {
        self.switch.search_text
    }
    fn icon_name(&self) -> &str {
        self.switch.icon_name
    }
}

#[async_trait]
impl SubActionRunner for ShieldModeRunner {
    fn id(&self) -> &str {
        self.switch.id
    }

    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.switch.id);
        let outcome = set_shield(
            self.transport.as_ref(),
            &self.identity,
            self.switch.is_active,
        )
        .await;
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::{ArgStack, SubActionOutcome};
    use rstest::rstest;

    use crate::helix::HelixMethod;
    use crate::sub_actions::tests::{Harness, sorted_query};
    use crate::test_support::SELF_USER_ID;

    mod execute {
        use super::*;

        #[rstest]
        #[case::on("twitch.moderation.shield_mode_on", true)]
        #[case::off("twitch.moderation.shield_mode_off", false)]
        #[tokio::test]
        async fn puts_shield_state_as_self_moderator(#[case] id: &str, #[case] active: bool) {
            let harness = Harness::signed_in(vec![Ok(serde_json::Value::Null)]);

            let (outcome, _) = harness.run(id, &BTreeMap::new(), &ArgStack::new()).await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let request = harness.transport.last_request();
            assert_eq!(
                (
                    harness.transport.call_count(),
                    request.method,
                    request.path,
                    sorted_query(&request),
                    request.body
                ),
                (
                    1,
                    HelixMethod::Put,
                    "/helix/moderation/shield_mode",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ],
                    Some(serde_json::json!({ "is_active": active }))
                )
            );
        }
    }
}
