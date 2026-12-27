use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, SubActionCategory, SubActionRunner, TextEditor,
    TextField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::lock_prediction::{PREDICTION_ID, PredictionUpdate};
use crate::account::identity::SelfIdentity;
use crate::helix::HelixTransport;
use crate::vocabulary::{config_keys, sub_action_ids};

const KIND_ID: &str = sub_action_ids::PREDICTION_RESOLVE;

const WINNING_OUTCOME_ID: TextField = TextField {
    key: config_keys::WINNING_OUTCOME_ID,
    label: "Winning Outcome ID",
    editor: TextEditor::Line {
        placeholder: "%prediction.outcome.id%",
    },
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&PREDICTION_ID, &WINNING_OUTCOME_ID]);

pub(crate) struct ResolvePredictionRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl ResolvePredictionRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

impl StepCatalogEntry for ResolvePredictionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::PollsPredictions
    }
    fn label(&self) -> &str {
        "Resolve Prediction"
    }
    fn summary(&self) -> &str {
        "Resolves a prediction by declaring a winning outcome and distributing points to winners."
    }
    fn search_text(&self) -> &str {
        "twitch prediction resolve win outcome declare result"
    }
    fn icon_name(&self) -> &str {
        "trophy"
    }
}

#[async_trait]
impl SubActionRunner for ResolvePredictionRunner {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        PredictionUpdate {
            kind_id: KIND_ID,
            status: "RESOLVED",
            winning_outcome: Some(&WINNING_OUTCOME_ID),
        }
        .execute(&self.transport, &self.identity, config, ctx)
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::Variant;

    use super::*;
    use crate::test_support::MockTransport;

    mod validate_config {
        use super::*;

        #[test]
        fn rejects_missing_winning_outcome() {
            let runner = ResolvePredictionRunner::new(
                Arc::new(MockTransport::returning(Ok(serde_json::Value::Null))),
                crate::test_support::self_identity(),
            );
            let stored = BTreeMap::from([(
                "prediction_id".to_owned(),
                Variant::String("pred-1".to_owned()),
            )]);

            assert!(runner.validate_config(&stored).is_err());
        }
    }
}
