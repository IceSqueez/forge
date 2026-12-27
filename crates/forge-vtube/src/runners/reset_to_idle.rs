use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::hold_registry::HoldRegistry;
use crate::runners::step_failure;
use crate::sink::VTubeSink;
use crate::vocabulary::sub_action_ids;

pub(crate) struct ResetToIdleRunner {
    sink: Arc<dyn VTubeSink>,
    holds: Arc<HoldRegistry>,
}

impl ResetToIdleRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>, holds: Arc<HoldRegistry>) -> Self {
        Self { sink, holds }
    }
}

impl StepCatalogEntry for ResetToIdleRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Reset to Idle"
    }
    fn summary(&self) -> &str {
        "Deactivates every currently active expression, returning the model to idle."
    }
    fn search_text(&self) -> &str {
        "vtube expression reset idle deactivate default vts"
    }
    fn icon_name(&self) -> &str {
        "refresh"
    }
}

#[async_trait]
impl SubActionRunner for ResetToIdleRunner {
    fn id(&self) -> &str {
        sub_action_ids::RESET_TO_IDLE
    }

    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());

        self.holds.abort_all();
        let outcome = step_failure::outcome(&self.sink.deactivate_all_expressions().await);

        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runners::test_support::{MockSink, make_ctx};
    use forge_types::SubActionOutcome;
    use std::collections::BTreeMap;

    #[tokio::test]
    async fn deactivates_expressions() {
        let sink = Arc::new(MockSink::new());
        let runner = ResetToIdleRunner::new(
            Arc::clone(&sink) as Arc<dyn VTubeSink>,
            Arc::new(HoldRegistry::new()),
        );
        let stack = ArgStack::new();

        let (tel, _) = runner.execute(&BTreeMap::new(), &make_ctx(&stack)).await;

        assert_eq!(
            (tel.outcome, sink.methods_called()),
            (
                SubActionOutcome::Success,
                vec!["deactivate_all_expressions"]
            )
        );
    }
}
