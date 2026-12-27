use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, SubActionCategory, SubActionRunner,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::fulfill_redemption::{REDEMPTION_CONFIG, execute_redemption_runner};
use crate::account::identity::SelfIdentity;
use crate::helix::HelixTransport;
use crate::vocabulary::sub_action_ids;

const KIND_ID: &str = sub_action_ids::CHANNEL_POINTS_CANCEL_REDEMPTION;

pub(crate) struct CancelRedemptionRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl CancelRedemptionRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

impl StepCatalogEntry for CancelRedemptionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Cancel Channel Point Redemption"
    }
    fn summary(&self) -> &str {
        "Cancels a channel point redemption and refunds the viewer's points."
    }
    fn search_text(&self) -> &str {
        "twitch channel points redemption cancel reject refund"
    }
    fn icon_name(&self) -> &str {
        "x"
    }
}

#[async_trait]
impl SubActionRunner for CancelRedemptionRunner {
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
            "CANCELED",
            config,
            ctx,
        )
        .await
    }
}
