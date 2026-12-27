use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, SubActionCategory, SubActionRunner,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::lock_prediction::{PREDICTION_CONFIG, PredictionUpdate};
use crate::account::identity::SelfIdentity;
use crate::helix::HelixTransport;
use crate::vocabulary::sub_action_ids;

const KIND_ID: &str = sub_action_ids::PREDICTION_CANCEL;

pub(crate) struct CancelPredictionRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl CancelPredictionRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

impl StepCatalogEntry for CancelPredictionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::PollsPredictions
    }
    fn label(&self) -> &str {
        "Cancel Prediction"
    }
    fn summary(&self) -> &str {
        "Cancels an active prediction and refunds all channel points to voters."
    }
    fn search_text(&self) -> &str {
        "twitch prediction cancel refund abort"
    }
    fn icon_name(&self) -> &str {
        "x"
    }
}

#[async_trait]
impl SubActionRunner for CancelPredictionRunner {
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
            status: "CANCELED",
            winning_outcome: None,
        }
        .execute(&self.transport, &self.identity, config, ctx)
        .await
    }
}
