use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::reward_toggle::{REWARD_CONFIG, REWARD_ID};
use crate::account::identity::SelfIdentity;
use crate::custom_rewards::delete_request;
use crate::helix::HelixTransport;
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

pub(crate) struct DeleteRewardRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl DeleteRewardRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn apply(&self, reward_id: &str) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = delete_request(user_id, reward_id);
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for DeleteRewardRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Delete Channel Point Reward"
    }
    fn summary(&self) -> &str {
        "Permanently deletes a custom channel point reward."
    }
    fn search_text(&self) -> &str {
        "twitch channel points custom reward delete remove redemption"
    }
    fn icon_name(&self) -> &str {
        "star"
    }
}

#[async_trait]
impl SubActionRunner for DeleteRewardRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_POINTS_DELETE_REWARD
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(REWARD_CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let reward_id = match REWARD_ID.read(config, ctx.arg_stack) {
            Ok(reward_id) => reward_id,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(&reward_id).await), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{ArgStack, SubActionOutcome, Variant};

    use super::*;
    use crate::helix::HelixMethod;
    use crate::test_support::{SELF_USER_ID, make_ctx};

    mod execute {
        use super::*;

        #[tokio::test]
        async fn deletes_interpolated_reward_without_body() {
            let (transport, runner) = crate::test_support::runner_with(
                vec![Ok(serde_json::Value::Null)],
                DeleteRewardRunner::new,
            );
            let stack =
                ArgStack::new().set("reward.id".to_owned(), Variant::String("rw7".to_owned()));

            let (telemetry, out) = runner
                .execute(&REWARD_CONFIG.default_config(), &make_ctx(&stack))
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
                    "/helix/channel_points/custom_rewards",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("id".to_owned(), "rw7".to_owned()),
                    ],
                    None
                )
            );
        }
    }
}
