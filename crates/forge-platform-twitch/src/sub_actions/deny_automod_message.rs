use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, SubActionCategory, SubActionRunner,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::approve_automod_message::{AUTOMOD_CONFIG, execute_automod_runner};
use crate::account::identity::SelfIdentity;
use crate::helix::HelixTransport;
use crate::vocabulary::sub_action_ids;

const KIND_ID: &str = sub_action_ids::AUTOMOD_DENY_MESSAGE;

pub(crate) struct DenyAutomodMessageRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl DenyAutomodMessageRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

impl StepCatalogEntry for DenyAutomodMessageRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Deny AutoMod Message"
    }
    fn summary(&self) -> &str {
        "Denies a message held by AutoMod so it is removed from the queue."
    }
    fn search_text(&self) -> &str {
        "twitch automod deny reject remove message held moderation"
    }
    fn icon_name(&self) -> &str {
        "x"
    }
}

#[async_trait]
impl SubActionRunner for DenyAutomodMessageRunner {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(AUTOMOD_CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        execute_automod_runner(
            &self.transport,
            &self.identity,
            KIND_ID,
            "DENY",
            config,
            ctx,
        )
        .await
    }
}
