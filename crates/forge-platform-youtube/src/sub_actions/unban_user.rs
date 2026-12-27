use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::fields::CHANNEL_ID;
use super::step_failure;
use crate::chat::moderation::YouTubeModeration;
use crate::vocabulary::sub_action_ids;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&CHANNEL_ID]);

pub(crate) struct UnbanUserRunner {
    moderation: Arc<YouTubeModeration>,
}

impl UnbanUserRunner {
    pub(crate) fn new(moderation: Arc<YouTubeModeration>) -> Self {
        Self { moderation }
    }
}

impl StepCatalogEntry for UnbanUserRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Unban User"
    }
    fn summary(&self) -> &str {
        "Lifts a ban or timeout that forge issued."
    }
    fn search_text(&self) -> &str {
        "youtube moderation unban remove lift restore user channel"
    }
    fn icon_name(&self) -> &str {
        "unlock"
    }
}

#[async_trait]
impl SubActionRunner for UnbanUserRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODERATION_UNBAN_USER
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
        let channel_id = match CHANNEL_ID.read(config, ctx.arg_stack) {
            Ok(channel_id) => channel_id,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let outcome = step_failure::outcome(&self.moderation.unban(&channel_id).await);
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use futures::future::BoxFuture;
    use rstest::rstest;

    use super::*;
    use crate::broadcast::live_chat_id::LiveChatIdHandle;
    use forge_types::Variant;
    use std::collections::BTreeMap;

    fn runner() -> UnbanUserRunner {
        let source: Arc<
            dyn Fn() -> BoxFuture<'static, Result<String, forge_platform_core::PlatformError>>
                + Send
                + Sync,
        > = Arc::new(|| Box::pin(async { Ok(String::new()) }));
        let moderation = YouTubeModeration::new(
            crate::endpoints_test_support::unreachable_data_api(),
            source,
            crate::chat::ban_ledger_test_support::broadcaster_source(),
            LiveChatIdHandle::new(),
            crate::chat::ban_ledger_test_support::MemoryBanLedger::shared(),
        );
        UnbanUserRunner::new(Arc::new(moderation))
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::non_empty(
            BTreeMap::from([("channel_id".to_owned(), Variant::String("UC1".to_owned()))]),
            true
        )]
        #[case::empty(
            BTreeMap::from([("channel_id".to_owned(), Variant::String(String::new()))]),
            false
        )]
        #[case::missing(BTreeMap::new(), false)]
        fn requires_non_empty_channel_id(#[case] cfg: SubActionConfig, #[case] expect_ok: bool) {
            assert_eq!(runner().validate_config(&cfg).is_ok(), expect_ok);
        }
    }
}
