use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, PickedTextField, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextPicker, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::collection_keys::MANAGEABLE_REWARD_OPTIONS_KEY;
use crate::custom_rewards::{RewardBody, update_request};
use crate::helix::HelixTransport;
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

pub(crate) const REWARD_ID: PickedTextField = PickedTextField {
    key: config_keys::REWARD_ID,
    label: "Reward ID",
    picker: TextPicker::Options {
        options_key: MANAGEABLE_REWARD_OPTIONS_KEY,
    },
    default: "%reward.id%",
    required: true,
};

pub(crate) const REWARD_CONFIG: ConfigSpec = ConfigSpec::new(&[&REWARD_ID]);

#[derive(Clone, Copy)]
struct RewardToggleSpec {
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    search_text: &'static str,
    icon: &'static str,
    body: fn() -> RewardBody,
}

const ENABLE: RewardToggleSpec = RewardToggleSpec {
    id: sub_action_ids::CHANNEL_POINTS_ENABLE_REWARD,
    label: "Enable Channel Point Reward",
    summary: "Enables a custom channel point reward so viewers can redeem it.",
    search_text: "twitch channel points custom reward enable on redemption",
    icon: "star",
    body: || RewardBody::new().enabled(true),
};

const DISABLE: RewardToggleSpec = RewardToggleSpec {
    id: sub_action_ids::CHANNEL_POINTS_DISABLE_REWARD,
    label: "Disable Channel Point Reward",
    summary: "Disables a custom channel point reward so viewers cannot redeem it.",
    search_text: "twitch channel points custom reward disable off redemption",
    icon: "star",
    body: || RewardBody::new().enabled(false),
};

const PAUSE: RewardToggleSpec = RewardToggleSpec {
    id: sub_action_ids::CHANNEL_POINTS_PAUSE_REWARD,
    label: "Pause Channel Point Reward",
    summary: "Pauses a custom channel point reward, queueing new redemptions without fulfilling them.",
    search_text: "twitch channel points custom reward pause hold queue redemption",
    icon: "star",
    body: || RewardBody::new().paused(true),
};

const RESUME: RewardToggleSpec = RewardToggleSpec {
    id: sub_action_ids::CHANNEL_POINTS_RESUME_REWARD,
    label: "Resume Channel Point Reward",
    summary: "Resumes a paused custom channel point reward so redemptions are fulfilled normally.",
    search_text: "twitch channel points custom reward resume unpause redemption",
    icon: "star",
    body: || RewardBody::new().paused(false),
};

pub(crate) struct RewardToggleRunner {
    spec: RewardToggleSpec,
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl RewardToggleRunner {
    fn new(
        spec: RewardToggleSpec,
        transport: Arc<dyn HelixTransport>,
        identity: Arc<SelfIdentity>,
    ) -> Self {
        Self {
            spec,
            transport,
            identity,
        }
    }

    pub(crate) fn enable(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self::new(ENABLE, transport, identity)
    }

    pub(crate) fn disable(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self::new(DISABLE, transport, identity)
    }

    pub(crate) fn pause(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self::new(PAUSE, transport, identity)
    }

    pub(crate) fn resume(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self::new(RESUME, transport, identity)
    }
}

async fn patch_reward_bool(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    reward_id: &str,
    body: RewardBody,
) -> SubActionOutcome {
    let user_id = match identity.user_id().await {
        Ok(id) => id,
        Err(e) => return step_failure::failed(&e),
    };
    let request = update_request(user_id, reward_id, body);
    step_failure::outcome(&transport.execute(request).await)
}

async fn execute_bool_runner(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    kind_id: &str,
    body: RewardBody,
    config: &SubActionConfig,
    ctx: &RunContext<'_>,
) -> (SubActionTelemetry, Option<ArgStack>) {
    let timer = StepTimer::start(ctx, kind_id);
    let reward_id = match REWARD_ID.read(config, ctx.arg_stack) {
        Ok(reward_id) => reward_id,
        Err(problem) => return (timer.invalid_config(&problem), None),
    };
    let outcome = patch_reward_bool(transport, identity, &reward_id, body).await;
    (timer.finish(outcome), None)
}

impl StepCatalogEntry for RewardToggleRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        self.spec.label
    }
    fn summary(&self) -> &str {
        self.spec.summary
    }
    fn search_text(&self) -> &str {
        self.spec.search_text
    }
    fn icon_name(&self) -> &str {
        self.spec.icon
    }
}

#[async_trait]
impl SubActionRunner for RewardToggleRunner {
    fn id(&self) -> &str {
        self.spec.id
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(REWARD_CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        execute_bool_runner(
            &self.transport,
            &self.identity,
            self.spec.id,
            (self.spec.body)(),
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
    use crate::sub_actions::tests::{Harness, sorted_query};
    use crate::test_support::SELF_USER_ID;
    use forge_types::Variant;
    use rstest::rstest;

    mod execute {
        use super::*;

        #[rstest]
        #[case::enable("twitch.channel_points.enable_reward", "is_enabled", true)]
        #[case::disable("twitch.channel_points.disable_reward", "is_enabled", false)]
        #[case::pause("twitch.channel_points.pause_reward", "is_paused", true)]
        #[case::resume("twitch.channel_points.resume_reward", "is_paused", false)]
        #[tokio::test]
        async fn patches_only_its_flag_on_interpolated_reward(
            #[case] id: &str,
            #[case] flag: &str,
            #[case] value: bool,
        ) {
            let harness = Harness::signed_in(vec![Ok(serde_json::Value::Null)]);
            let stack =
                ArgStack::new().set("reward.id".to_owned(), Variant::String("rw9".to_owned()));

            let (outcome, output) = harness
                .run(id, &REWARD_CONFIG.default_config(), &stack)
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
                    HelixMethod::Patch,
                    "/helix/channel_points/custom_rewards",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("id".to_owned(), "rw9".to_owned()),
                    ],
                    Some(serde_json::json!({ flag: value }))
                )
            );
        }
    }
}
