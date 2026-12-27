use crate::step_failure;
use crate::vocabulary::messages;
use crate::vocabulary::sub_action_ids;
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};

pub(crate) struct GetCurrentGoalRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl GetCurrentGoalRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn fetch(&self) -> Result<Option<GoalData>, SubActionOutcome> {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => {
                return Err(step_failure::failed(&e));
            }
        };

        let request =
            HelixRequest::new(HelixMethod::Get, "/helix/goals").query("broadcaster_id", user_id);

        let resp = self
            .transport
            .execute(request)
            .await
            .map_err(|e| step_failure::failed(&e))?;

        let Some(first) = resp["data"].as_array().and_then(|arr| arr.first()) else {
            return Ok(None);
        };

        let id = first["id"]
            .as_str()
            .ok_or_else(|| SubActionOutcome::Failed(messages::response_field_missing("id").into()))?
            .to_owned();

        let goal_type = first["type"]
            .as_str()
            .ok_or_else(|| {
                SubActionOutcome::Failed(messages::response_field_missing("type").into())
            })?
            .to_owned();

        let current_amount = first["current_amount"].as_i64().ok_or_else(|| {
            SubActionOutcome::Failed(messages::response_field_missing("current_amount").into())
        })?;

        let target_amount = first["target_amount"].as_i64().ok_or_else(|| {
            SubActionOutcome::Failed(messages::response_field_missing("target_amount").into())
        })?;

        let is_achieved = current_amount >= target_amount;

        Ok(Some(GoalData {
            id,
            goal_type,
            current_amount,
            target_amount,
            is_achieved,
        }))
    }
}

struct GoalData {
    id: String,
    goal_type: String,
    current_amount: i64,
    target_amount: i64,
    is_achieved: bool,
}

impl StepCatalogEntry for GetCurrentGoalRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Get Current Goal"
    }
    fn summary(&self) -> &str {
        "Reads the broadcaster's active creator goal and exposes its details as variables."
    }
    fn search_text(&self) -> &str {
        "twitch goal creator follower subscription current target progress"
    }
    fn icon_name(&self) -> &str {
        "target"
    }
}

#[async_trait]
impl SubActionRunner for GetCurrentGoalRunner {
    fn id(&self) -> &str {
        sub_action_ids::GOAL_GET_CURRENT
    }

    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());

        match self.fetch().await {
            Ok(Some(goal)) => {
                let output_stack = ctx
                    .arg_stack
                    .clone()
                    .set("goal.exists".to_owned(), Variant::Bool(true))
                    .set("goal.id".to_owned(), Variant::String(goal.id))
                    .set("goal.type".to_owned(), Variant::String(goal.goal_type))
                    .set(
                        "goal.current_amount".to_owned(),
                        Variant::Int(goal.current_amount),
                    )
                    .set(
                        "goal.target_amount".to_owned(),
                        Variant::Int(goal.target_amount),
                    )
                    .set(
                        "goal.is_achieved".to_owned(),
                        Variant::Bool(goal.is_achieved),
                    );
                (timer.success(), Some(output_stack))
            }
            Ok(None) => {
                let output_stack = ctx
                    .arg_stack
                    .clone()
                    .set("goal.exists".to_owned(), Variant::Bool(false));
                (timer.success(), Some(output_stack))
            }
            Err(outcome) => (timer.finish(outcome), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn goal_payload(current: i64, target: i64) -> serde_json::Value {
        serde_json::json!({
            "data": [{
                "id": "goal-1",
                "type": "follower",
                "current_amount": current,
                "target_amount": target,
                "description": "ignored",
            }]
        })
    }

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, GetCurrentGoalRunner) {
        crate::test_support::runner_with(vec![response], GetCurrentGoalRunner::new)
    }

    async fn output_for(response: serde_json::Value) -> (SubActionOutcome, Option<ArgStack>) {
        let (_transport, runner) = runner_with(Ok(response));
        let (telemetry, output) = runner
            .execute(&BTreeMap::new(), &make_ctx(&ArgStack::new()))
            .await;
        (telemetry.outcome, output)
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn reads_goals_of_self_broadcaster() {
            let (transport, runner) = runner_with(Ok(goal_payload(80, 100)));

            runner
                .execute(&BTreeMap::new(), &make_ctx(&ArgStack::new()))
                .await;

            let request = transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query),
                (
                    HelixMethod::Get,
                    "/helix/goals",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())]
                )
            );
        }

        #[rstest]
        #[case::id(serde_json::json!({ "type": "follower", "current_amount": 1, "target_amount": 2 }))]
        #[case::kind(serde_json::json!({ "id": "g", "current_amount": 1, "target_amount": 2 }))]
        #[case::current_amount(serde_json::json!({ "id": "g", "type": "follower", "target_amount": 2 }))]
        #[case::target_amount(serde_json::json!({ "id": "g", "type": "follower", "current_amount": 1 }))]
        #[tokio::test]
        async fn fails_without_output_when_goal_field_missing(#[case] goal: serde_json::Value) {
            let (outcome, output) = output_for(serde_json::json!({ "data": [goal] })).await;

            assert!(matches!(outcome, SubActionOutcome::Failed(_)));
            assert!(output.is_none());
        }
    }

    mod output {
        use super::*;

        #[tokio::test]
        async fn carries_current_goal() {
            let (outcome, output) = output_for(goal_payload(80, 100)).await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let out = output.unwrap();
            assert_eq!(
                (
                    out.get("goal.exists"),
                    out.get("goal.id"),
                    out.get("goal.type"),
                    out.get("goal.current_amount"),
                    out.get("goal.target_amount")
                ),
                (
                    Some(&Variant::Bool(true)),
                    Some(&Variant::String("goal-1".to_owned())),
                    Some(&Variant::String("follower".to_owned())),
                    Some(&Variant::Int(80)),
                    Some(&Variant::Int(100))
                )
            );
        }

        #[rstest]
        #[case::below_target(80, false)]
        #[case::at_target(100, true)]
        #[case::above_target(101, true)]
        #[tokio::test]
        async fn marks_goal_achieved_from_target(#[case] current: i64, #[case] achieved: bool) {
            let (_, output) = output_for(goal_payload(current, 100)).await;

            assert_eq!(
                output.unwrap().get("goal.is_achieved"),
                Some(&Variant::Bool(achieved))
            );
        }

        #[tokio::test]
        async fn marks_absent_goal_without_goal_fields() {
            let (outcome, output) = output_for(serde_json::json!({ "data": [] })).await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let out = output.unwrap();
            let present: Vec<&str> = [
                "goal.id",
                "goal.type",
                "goal.current_amount",
                "goal.target_amount",
                "goal.is_achieved",
            ]
            .into_iter()
            .filter(|key| out.get(key).is_some())
            .collect();
            assert_eq!(
                (out.get("goal.exists"), present),
                (Some(&Variant::Bool(false)), Vec::<&str>::new())
            );
        }
    }
}
