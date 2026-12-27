use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const KIND_ID: &str = sub_action_ids::PREDICTION_LOCK;
const PREDICTION_ID_TEMPLATE: &str = "%prediction.id%";

pub(crate) const PREDICTION_ID: TextField = TextField {
    key: config_keys::PREDICTION_ID,
    label: "Prediction ID",
    editor: TextEditor::Line {
        placeholder: PREDICTION_ID_TEMPLATE,
    },
    default: PREDICTION_ID_TEMPLATE,
    required: true,
};

pub(crate) const PREDICTION_CONFIG: ConfigSpec = ConfigSpec::new(&[&PREDICTION_ID]);

pub(crate) struct LockPredictionRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl LockPredictionRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

pub(crate) struct PredictionUpdate<'a> {
    pub(crate) kind_id: &'a str,
    pub(crate) status: &'a str,
    pub(crate) winning_outcome: Option<&'a TextField>,
}

struct ResolvedUpdate {
    prediction_id: String,
    winning_outcome_id: Option<String>,
}

impl PredictionUpdate<'_> {
    fn read(
        &self,
        config: &SubActionConfig,
        args: &ArgStack,
    ) -> Result<ResolvedUpdate, ConfigProblem> {
        Ok(ResolvedUpdate {
            prediction_id: PREDICTION_ID.read(config, args)?,
            winning_outcome_id: self
                .winning_outcome
                .map(|field| field.read(config, args))
                .transpose()?,
        })
    }

    async fn patch(
        &self,
        transport: &Arc<dyn HelixTransport>,
        identity: &Arc<SelfIdentity>,
        resolved: ResolvedUpdate,
    ) -> SubActionOutcome {
        if resolved
            .winning_outcome_id
            .as_ref()
            .is_some_and(String::is_empty)
        {
            return SubActionOutcome::Failed(messages::field_required("winning_outcome_id").into());
        }
        let user_id = match identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let mut body = serde_json::Map::new();
        body.insert("id".to_owned(), resolved.prediction_id.into());
        body.insert("status".to_owned(), self.status.into());
        if let Some(winning_outcome_id) = resolved.winning_outcome_id {
            body.insert("winning_outcome_id".to_owned(), winning_outcome_id.into());
        }
        let request = HelixRequest::new(HelixMethod::Patch, "/helix/predictions")
            .query("broadcaster_id", user_id)
            .body(serde_json::Value::Object(body));
        match transport.execute(request).await {
            Ok(_) => SubActionOutcome::Success,
            Err(e) => step_failure::failed(&e),
        }
    }

    pub(crate) async fn execute(
        &self,
        transport: &Arc<dyn HelixTransport>,
        identity: &Arc<SelfIdentity>,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.kind_id);
        let resolved = match self.read(config, ctx.arg_stack) {
            Ok(resolved) => resolved,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (
            timer.finish(self.patch(transport, identity, resolved).await),
            None,
        )
    }
}

impl StepCatalogEntry for LockPredictionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::PollsPredictions
    }
    fn label(&self) -> &str {
        "Lock Prediction"
    }
    fn summary(&self) -> &str {
        "Locks an active prediction, preventing new votes. Viewers can no longer change their outcome."
    }
    fn search_text(&self) -> &str {
        "twitch prediction lock stop votes"
    }
    fn icon_name(&self) -> &str {
        "lock"
    }
}

#[async_trait]
impl SubActionRunner for LockPredictionRunner {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(PREDICTION_CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        PredictionUpdate {
            kind_id: KIND_ID,
            status: "LOCKED",
            winning_outcome: None,
        }
        .execute(&self.transport, &self.identity, config, ctx)
        .await
    }
}

#[cfg(test)]
mod tests {
    use forge_types::SubActionOutcome;

    use super::*;
    use crate::sub_actions::tests::{Harness, config};
    use crate::test_support::SELF_USER_ID;
    use forge_types::Variant;
    use rstest::rstest;

    fn prediction_stack() -> ArgStack {
        ArgStack::new()
            .set(
                "prediction.id".to_owned(),
                Variant::String("pr42".to_owned()),
            )
            .set(
                "prediction.outcome.id".to_owned(),
                Variant::String("outA".to_owned()),
            )
    }

    mod execute {
        use super::*;

        #[rstest]
        #[case::lock(
            sub_action_ids::PREDICTION_LOCK,
            PREDICTION_CONFIG.default_config(),
            serde_json::json!({ "id": "pr42", "status": "LOCKED" })
        )]
        #[case::cancel(
            sub_action_ids::PREDICTION_CANCEL,
            PREDICTION_CONFIG.default_config(),
            serde_json::json!({ "id": "pr42", "status": "CANCELED" })
        )]
        #[case::resolve(
            sub_action_ids::PREDICTION_RESOLVE,
            config(&[
                ("prediction_id", "%prediction.id%"),
                ("winning_outcome_id", "%prediction.outcome.id%"),
            ]),
            serde_json::json!({ "id": "pr42", "status": "RESOLVED", "winning_outcome_id": "outA" })
        )]
        #[tokio::test]
        async fn patches_interpolated_prediction_status(
            #[case] id: &str,
            #[case] stored: SubActionConfig,
            #[case] body: serde_json::Value,
        ) {
            let harness = Harness::signed_in(vec![Ok(serde_json::Value::Null)]);

            let (outcome, output) = harness.run(id, &stored, &prediction_stack()).await;

            assert_eq!(
                (outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = harness.transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query, request.body),
                (
                    HelixMethod::Patch,
                    "/helix/predictions",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    Some(body)
                )
            );
        }
    }
}
