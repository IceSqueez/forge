use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::PlatformError;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};
use futures::future::BoxFuture;

use super::fields::REDEMPTION_IDS;
use super::step_failure;
use crate::api::rewards::KickRewards;
use crate::vocabulary::sub_action_ids;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&REDEMPTION_IDS]);

pub(crate) struct AcceptRedemptionRunner {
    client: Arc<KickRewards>,
    token_source: Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
}

impl AcceptRedemptionRunner {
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

impl StepCatalogEntry for AcceptRedemptionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Accept Reward Redemption(s)"
    }
    fn summary(&self) -> &str {
        "Accepts one or more pending Kick reward redemptions. Requires channel:rewards:write scope."
    }
    fn search_text(&self) -> &str {
        "kick channel reward redemption accept approve fulfill points"
    }
    fn icon_name(&self) -> &str {
        "check"
    }
}

#[async_trait]
impl SubActionRunner for AcceptRedemptionRunner {
    fn id(&self) -> &str {
        sub_action_ids::REWARD_REDEMPTION_ACCEPT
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
        let ids = match REDEMPTION_IDS.read(config, ctx.arg_stack) {
            Ok(ids) => ids,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let outcome = match (self.token_source)().await {
            Err(e) => SubActionOutcome::Failed(step_failure::token_failed(&e)),
            Ok(token) => step_failure::outcome(&self.client.accept_redemptions(&ids, &token).await),
        };
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{make_ctx, token_source};

    use forge_registry::{ConfigProblem, ConfigReason, RegistryError, ValueBounds};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const MAX_BATCH: usize = 25;

    fn runner_on(server: &MockServer) -> AcceptRedemptionRunner {
        let client = KickRewards::new(crate::test_support::api_at(&server.uri()));
        AcceptRedemptionRunner::new(Arc::new(client), token_source())
    }

    fn runner_offline() -> AcceptRedemptionRunner {
        let client = KickRewards::new(crate::test_support::unreachable_api());
        AcceptRedemptionRunner::new(Arc::new(client), token_source())
    }

    fn config(ids: &str) -> SubActionConfig {
        BTreeMap::from([("redemption_ids".to_owned(), Variant::String(ids.to_owned()))])
    }

    async fn last_body(server: &MockServer) -> serde_json::Value {
        let reqs = server.received_requests().await.unwrap();
        serde_json::from_slice(&reqs.last().unwrap().body).unwrap()
    }

    async fn accepting_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/channels/rewards/redemptions/accept"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
            .expect(1)
            .mount(&server)
            .await;
        server
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_interpolated_id_to_accept_endpoint() {
            let server = accepting_server().await;
            let stack = ArgStack::new().set(
                "redemption_id".to_owned(),
                Variant::String("rd_7".to_owned()),
            );

            let (telemetry, _) = runner_on(&server)
                .execute(&config("%redemption_id%"), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert_eq!(last_body(&server).await["ids"], serde_json::json!(["rd_7"]));
        }

        #[tokio::test]
        async fn posts_every_listed_id() {
            let server = accepting_server().await;

            let (telemetry, _) = runner_on(&server)
                .execute(&config("a, b, c"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert_eq!(
                last_body(&server).await["ids"],
                serde_json::json!(["a", "b", "c"])
            );
        }

        #[tokio::test]
        async fn fails_without_request_when_ids_resolve_empty() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;
            let stack = ArgStack::new().set("x".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner_on(&server)
                .execute(&config("%x%"), &make_ctx(&stack))
                .await;

            assert_eq!(
                telemetry.outcome,
                SubActionOutcome::Failed(crate::test_support::step_problem(
                    "kick.reward.redemption_accept",
                    &ConfigProblem::field("redemption_ids", ConfigReason::Required)
                ))
            );
            assert!(server.received_requests().await.unwrap().is_empty());
        }
    }

    mod validate_config {
        use super::*;

        fn ids(count: usize) -> String {
            (0..count)
                .map(|i| format!("r{i}"))
                .collect::<Vec<_>>()
                .join(",")
        }

        #[rstest]
        #[case::at_limit(MAX_BATCH, None)]
        #[case::one_over_limit(
            MAX_BATCH + 1,
            Some(ConfigProblem::field(
                "redemption_ids",
                ConfigReason::CountOutOfRange(ValueBounds::at_most(MAX_BATCH)),
            ))
        )]
        fn caps_batch_at_limit(#[case] count: usize, #[case] expected: Option<ConfigProblem>) {
            assert_eq!(
                runner_offline()
                    .validate_config(&config(&ids(count)))
                    .err()
                    .map(RegistryError::into_config_problem),
                expected
            );
        }
    }
}
