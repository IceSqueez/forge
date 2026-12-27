use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::PlatformError;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, Interpolation, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};
use futures::future::BoxFuture;

use super::field_kinds::{Blankable, WholeNumberField, non_empty, stores_blank};
use super::fields::REWARD_ID;
use super::step_failure;
use crate::api::rewards::{KickRewards, UpdateRewardParams};
use crate::vocabulary::messages;
use crate::vocabulary::{config_keys, sub_action_ids};

const MIN_COST: i64 = 1;
const KEEP_CURRENT_HINT: &str = "Leave empty to keep current";

const TITLE: TextField = TextField {
    key: config_keys::TITLE,
    label: "New Title (optional)",
    editor: TextEditor::Line {
        placeholder: KEEP_CURRENT_HINT,
    },
    default: "",
    required: false,
};

const COST: Blankable<WholeNumberField> = Blankable(WholeNumberField {
    key: config_keys::COST,
    label: "New Cost (optional)",
    placeholder: KEEP_CURRENT_HINT,
    bounds: ValueBounds {
        min: Some(MIN_COST),
        max: None,
    },
});

const DESCRIPTION: TextField = TextField {
    key: config_keys::DESCRIPTION,
    label: "New Description (optional)",
    editor: TextEditor::Line {
        placeholder: KEEP_CURRENT_HINT,
    },
    default: "",
    required: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&REWARD_ID, &TITLE, &COST, &DESCRIPTION]);

struct RewardUpdate {
    reward_id: String,
    title: Option<String>,
    cost: Option<u64>,
    description: Option<String>,
}

impl RewardUpdate {
    fn changes_nothing(&self) -> bool {
        self.title.is_none() && self.cost.is_none() && self.description.is_none()
    }
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<RewardUpdate, ConfigProblem> {
    Ok(RewardUpdate {
        reward_id: REWARD_ID.read(config, args)?,
        title: non_empty(TITLE.read(config, args)?),
        cost: COST.read(config, args)?,
        description: non_empty(DESCRIPTION.read(config, args)?),
    })
}

pub(crate) struct UpdateRewardRunner {
    client: Arc<KickRewards>,
    token_source: Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
}

impl UpdateRewardRunner {
    pub(crate) fn new(
        client: Arc<KickRewards>,
        token_source: Arc<
            dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync,
        >,
    ) -> Self {
        Self {
            client,
            token_source,
        }
    }
}

impl StepCatalogEntry for UpdateRewardRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Update Channel Reward"
    }
    fn summary(&self) -> &str {
        "Updates an existing Kick channel reward. Requires channel:rewards:write scope and reward ownership."
    }
    fn search_text(&self) -> &str {
        "kick channel reward update edit points"
    }
    fn icon_name(&self) -> &str {
        "edit"
    }
}

#[async_trait]
impl SubActionRunner for UpdateRewardRunner {
    fn id(&self) -> &str {
        sub_action_ids::REWARD_UPDATE
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        _interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        let updatable = [
            config_keys::TITLE,
            config_keys::COST,
            config_keys::DESCRIPTION,
        ];
        if updatable.iter().all(|key| stores_blank(config, key)) {
            Err(ConfigProblem::whole(ConfigReason::any_of(updatable)))
        } else {
            Ok(())
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let update = match read_config(config, ctx.arg_stack) {
            Ok(update) => update,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        if update.changes_nothing() {
            return (timer.failed(messages::nothing_to_update().into()), None);
        }

        let outcome = match (self.token_source)().await {
            Err(e) => SubActionOutcome::Failed(step_failure::token_failed(&e)),
            Ok(token) => step_failure::outcome(
                &self
                    .client
                    .update(
                        &update.reward_id,
                        UpdateRewardParams {
                            title: update.title,
                            cost: update.cost,
                            description: update.description,
                        },
                        &token,
                    )
                    .await,
            ),
        };
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{make_ctx, token_source};

    use forge_registry::RegistryError;
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn runner_on(server: &MockServer) -> UpdateRewardRunner {
        let client = KickRewards::new(crate::test_support::api_at(&server.uri()));
        UpdateRewardRunner::new(Arc::new(client), token_source())
    }

    fn runner_offline() -> UpdateRewardRunner {
        let client = KickRewards::new(crate::test_support::unreachable_api());
        UpdateRewardRunner::new(Arc::new(client), token_source())
    }

    fn config(reward_id: &str, title: &str, cost: &str, description: &str) -> SubActionConfig {
        BTreeMap::from([
            (
                "reward_id".to_owned(),
                Variant::String(reward_id.to_owned()),
            ),
            ("title".to_owned(), Variant::String(title.to_owned())),
            ("cost".to_owned(), Variant::String(cost.to_owned())),
            (
                "description".to_owned(),
                Variant::String(description.to_owned()),
            ),
        ])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_reward_with_one_field() {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .expect(1)
                .mount(&server)
                .await;

            let (telemetry, _) = runner_on(&server)
                .execute(
                    &config("rw_1", "New Title", "", ""),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        }

        #[rstest]
        #[case::reward_id_resolving_empty(config("%id%", "New", "", ""))]
        #[case::non_numeric_cost(config("rw_1", "", "lots", ""))]
        #[tokio::test]
        async fn fails_without_request(#[case] step_config: SubActionConfig) {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;
            let stack = ArgStack::new().set("id".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner_on(&server)
                .execute(&step_config, &make_ctx(&stack))
                .await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert!(server.received_requests().await.unwrap().is_empty());
        }

        #[tokio::test]
        async fn fails_with_nothing_to_update_when_fields_resolve_empty() {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;
            let stack = ArgStack::new().set("e".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner_on(&server)
                .execute(&config("rw_1", "%e%", "%e%", "%e%"), &make_ctx(&stack))
                .await;

            assert!(
                matches!(&telemetry.outcome, SubActionOutcome::Failed(reason)
                    if reason.code_or_text() == "kick.nothing_to_update")
            );
            assert!(server.received_requests().await.unwrap().is_empty());
        }
    }

    mod validate_config {
        use super::*;

        #[test]
        fn asks_for_any_updatable_field_when_all_are_empty() {
            assert_eq!(
                runner_offline()
                    .validate_config(&config("rw_1", "", "", ""))
                    .err()
                    .map(RegistryError::into_config_problem),
                Some(forge_registry::ConfigProblem::whole(ConfigReason::any_of(
                    ["title", "cost", "description",]
                )))
            );
        }

        #[rstest]
        #[case::title(config("rw_1", "New", "", ""))]
        #[case::cost(config("rw_1", "", "500", ""))]
        #[case::description(config("rw_1", "", "", "d"))]
        fn accepts_single_updatable_field(#[case] cfg: SubActionConfig) {
            assert!(runner_offline().validate_config(&cfg).is_ok());
        }
    }
}
