use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, PickedTextField, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TextEditor, TextField, TextPicker, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::collection_keys::REWARD_OPTIONS_KEY;
use crate::custom_rewards::CUSTOM_REWARD_REDEMPTIONS_PATH;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const KIND_ID: &str = sub_action_ids::CHANNEL_POINTS_FULFILL_REDEMPTION;
const REDEMPTION_ID_TEMPLATE: &str = "%redemption.id%";

const REDEMPTION_ID: TextField = TextField {
    key: config_keys::REDEMPTION_ID,
    label: "Redemption ID",
    editor: TextEditor::Line {
        placeholder: REDEMPTION_ID_TEMPLATE,
    },
    default: REDEMPTION_ID_TEMPLATE,
    required: true,
};

const REWARD_ID: PickedTextField = PickedTextField {
    key: config_keys::REWARD_ID,
    label: "Reward ID",
    picker: TextPicker::Options {
        options_key: REWARD_OPTIONS_KEY,
    },
    default: "%reward.id%",
    required: true,
};

pub(crate) const REDEMPTION_CONFIG: ConfigSpec = ConfigSpec::new(&[&REDEMPTION_ID, &REWARD_ID]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String), ConfigProblem> {
    Ok((
        REDEMPTION_ID.read(config, args)?,
        REWARD_ID.read(config, args)?,
    ))
}

pub(crate) struct FulfillRedemptionRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl FulfillRedemptionRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

async fn patch_redemption_status(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    redemption_id: &str,
    reward_id: &str,
    status: &str,
) -> SubActionOutcome {
    let user_id = match identity.user_id().await {
        Ok(id) => id,
        Err(e) => return step_failure::failed(&e),
    };
    let mut body = serde_json::Map::new();
    body.insert("status".to_owned(), status.into());
    let request = HelixRequest::new(HelixMethod::Patch, CUSTOM_REWARD_REDEMPTIONS_PATH)
        .query("broadcaster_id", user_id)
        .query("reward_id", reward_id.to_owned())
        .query("id", redemption_id.to_owned())
        .body(serde_json::Value::Object(body));
    match transport.execute(request).await {
        Ok(_) => SubActionOutcome::Success,
        Err(e) => step_failure::failed(&e),
    }
}

pub(crate) async fn execute_redemption_runner(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    kind_id: &str,
    status: &str,
    config: &SubActionConfig,
    ctx: &RunContext<'_>,
) -> (SubActionTelemetry, Option<ArgStack>) {
    let timer = StepTimer::start(ctx, kind_id);
    let (redemption_id, reward_id) = match read_config(config, ctx.arg_stack) {
        Ok(values) => values,
        Err(problem) => return (timer.invalid_config(&problem), None),
    };
    let outcome =
        patch_redemption_status(transport, identity, &redemption_id, &reward_id, status).await;
    (timer.finish(outcome), None)
}

impl StepCatalogEntry for FulfillRedemptionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Fulfill Channel Point Redemption"
    }
    fn summary(&self) -> &str {
        "Marks a channel point redemption as fulfilled."
    }
    fn search_text(&self) -> &str {
        "twitch channel points redemption fulfill complete done"
    }
    fn icon_name(&self) -> &str {
        "check"
    }
}

#[async_trait]
impl SubActionRunner for FulfillRedemptionRunner {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(REDEMPTION_CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        execute_redemption_runner(
            &self.transport,
            &self.identity,
            KIND_ID,
            "FULFILLED",
            config,
            ctx,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sub_actions::tests::{Harness, sorted_query};
    use crate::test_support::SELF_USER_ID;
    use forge_types::Variant;
    use rstest::rstest;

    fn redemption_stack() -> ArgStack {
        ArgStack::new()
            .set(
                "redemption.id".to_owned(),
                Variant::String("rd5".to_owned()),
            )
            .set("reward.id".to_owned(), Variant::String("rw7".to_owned()))
    }

    mod execute {
        use super::*;

        #[rstest]
        #[case::fulfill(sub_action_ids::CHANNEL_POINTS_FULFILL_REDEMPTION, "FULFILLED")]
        #[case::cancel(sub_action_ids::CHANNEL_POINTS_CANCEL_REDEMPTION, "CANCELED")]
        #[tokio::test]
        async fn patches_interpolated_redemption_status(#[case] id: &str, #[case] status: &str) {
            let harness = Harness::signed_in(vec![Ok(serde_json::Value::Null)]);

            let (outcome, output) = harness
                .run(id, &REDEMPTION_CONFIG.default_config(), &redemption_stack())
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
                    "/helix/channel_points/custom_rewards/redemptions",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("id".to_owned(), "rd5".to_owned()),
                        ("reward_id".to_owned(), "rw7".to_owned()),
                    ],
                    Some(serde_json::json!({ "status": status }))
                )
            );
        }
    }
}
