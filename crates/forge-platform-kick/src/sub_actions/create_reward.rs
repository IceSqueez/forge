use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::PlatformError;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionIo, SubActionRunner, TextEditor, TextField, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant};
use futures::future::BoxFuture;

use super::field_kinds::{WholeNumberField, non_empty};
use super::step_failure;
use crate::api::rewards::{CreateRewardParams, KickRewards};
use crate::vocabulary::variables::created_reward;
use crate::vocabulary::{config_keys, sub_action_ids};

const MIN_COST: i64 = 1;

const TITLE: TextField = TextField {
    key: config_keys::TITLE,
    label: "Reward Title",
    editor: TextEditor::Line {
        placeholder: "e.g. Hydrate",
    },
    default: "",
    required: true,
};

const COST: WholeNumberField = WholeNumberField {
    key: config_keys::COST,
    label: "Cost (channel points)",
    placeholder: "e.g. 500",
    bounds: ValueBounds {
        min: Some(MIN_COST),
        max: None,
    },
};

const DESCRIPTION: TextField = TextField {
    key: config_keys::DESCRIPTION,
    label: "Description (optional)",
    editor: TextEditor::Line {
        placeholder: "Leave empty to omit",
    },
    default: "",
    required: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TITLE, &COST, &DESCRIPTION]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<CreateRewardParams, ConfigProblem> {
    Ok(CreateRewardParams {
        title: TITLE.read(config, args)?,
        cost: COST.read(config, args)?,
        description: non_empty(DESCRIPTION.read(config, args)?),
    })
}

pub(crate) struct CreateRewardRunner {
    client: Arc<KickRewards>,
    token_source: Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
}

impl CreateRewardRunner {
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

impl StepCatalogEntry for CreateRewardRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Create Channel Reward"
    }
    fn summary(&self) -> &str {
        "Creates a new channel point reward on Kick. Requires channel:rewards:write scope."
    }
    fn search_text(&self) -> &str {
        "kick channel reward create points redeem"
    }
    fn icon_name(&self) -> &str {
        "gift"
    }
}

#[async_trait]
impl SubActionRunner for CreateRewardRunner {
    fn id(&self) -> &str {
        sub_action_ids::REWARD_CREATE
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            fixed_outputs: vec![created_reward::ID.to_owned()],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let params = match read_config(config, ctx.arg_stack) {
            Ok(params) => params,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let token = match (self.token_source)().await {
            Ok(token) => token,
            Err(e) => {
                return (timer.failed(step_failure::token_failed(&e)), None);
            }
        };
        match self.client.create(params, &token).await {
            Ok(Some(reward_id)) => {
                let stack = ctx
                    .arg_stack
                    .clone()
                    .set(created_reward::ID.to_owned(), Variant::String(reward_id));
                (timer.success(), Some(stack))
            }
            Ok(None) => (timer.success(), None),
            Err(e) => (timer.failed(step_failure::failed(&e)), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{make_ctx, token_source};

    use forge_types::SubActionOutcome;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn runner_on(server: &MockServer) -> CreateRewardRunner {
        let client = KickRewards::new(crate::test_support::api_at(&server.uri()));
        CreateRewardRunner::new(Arc::new(client), token_source())
    }

    fn config(title: &str, cost: &str, description: &str) -> SubActionConfig {
        BTreeMap::from([
            ("title".to_owned(), Variant::String(title.to_owned())),
            ("cost".to_owned(), Variant::String(cost.to_owned())),
            (
                "description".to_owned(),
                Variant::String(description.to_owned()),
            ),
        ])
    }

    async fn created_with_response(body: ResponseTemplate) -> Option<ArgStack> {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/channels/rewards"))
            .respond_with(body)
            .mount(&server)
            .await;
        let stack = ArgStack::new().set("user".to_owned(), Variant::String("alice".to_owned()));

        let (telemetry, produced) = runner_on(&server)
            .execute(&config("Hydrate", "500", ""), &make_ctx(&stack))
            .await;

        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        produced
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_interpolated_title_with_cost() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/channels/rewards"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(serde_json::json!({"id": "x"})),
                )
                .expect(1)
                .mount(&server)
                .await;
            let stack = ArgStack::new().set("g".to_owned(), Variant::String("Hydrate".to_owned()));

            let (telemetry, _) = runner_on(&server)
                .execute(&config("%g%", "500", ""), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let requests = server.received_requests().await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
            assert_eq!(
                (body["title"].clone(), body["cost"].clone()),
                (serde_json::json!("Hydrate"), serde_json::json!(500))
            );
        }

        #[rstest]
        #[case::top_level(serde_json::json!({"id": "rw-9"}))]
        #[case::data_wrapped(serde_json::json!({"data": {"id": "rw-9"}}))]
        #[tokio::test]
        async fn publishes_reward_id_over_incoming_variables(#[case] body: serde_json::Value) {
            let produced = created_with_response(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(&body),
            )
            .await
            .unwrap();

            assert_eq!(
                (produced.get("kick.reward.id"), produced.get("user")),
                (
                    Some(&Variant::String("rw-9".to_owned())),
                    Some(&Variant::String("alice".to_owned()))
                )
            );
        }

        #[rstest]
        #[case::empty_data(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(serde_json::json!({"data": {}}))
        )]
        #[case::not_json(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("not json"))]
        #[case::no_content(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))]
        #[tokio::test]
        async fn succeeds_without_arg_stack_when_id_is_unreadable(#[case] body: ResponseTemplate) {
            assert!(created_with_response(body).await.is_none());
        }

        #[rstest]
        #[case::non_numeric_cost("Hydrate", "lots")]
        #[case::zero_cost("Hydrate", "0")]
        #[case::title_resolving_empty("%g%", "500")]
        #[tokio::test]
        async fn fails_without_request(#[case] title: &str, #[case] cost: &str) {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;
            let stack = ArgStack::new().set("g".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner_on(&server)
                .execute(&config(title, cost, ""), &make_ctx(&stack))
                .await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert!(server.received_requests().await.unwrap().is_empty());
        }
    }
}
