use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionIo, SubActionRunner,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant};

use super::step_failure;
use crate::ObsSink;
use crate::vocabulary::{sub_action_ids, variables};

pub(crate) struct QueryRecordStatusRunner {
    sink: Arc<dyn ObsSink>,
}

impl QueryRecordStatusRunner {
    pub(crate) fn new(sink: Arc<dyn ObsSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for QueryRecordStatusRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Get Recording Status"
    }
    fn summary(&self) -> &str {
        "Queries OBS for the current recording state, pause state, and elapsed duration."
    }
    fn search_text(&self) -> &str {
        "obs record recording get status active paused duration"
    }
    fn icon_name(&self) -> &str {
        "circle"
    }
}

#[async_trait]
impl SubActionRunner for QueryRecordStatusRunner {
    fn id(&self) -> &str {
        sub_action_ids::RECORDING_GET_STATUS
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            fixed_outputs: vec![
                variables::recording::IS_ACTIVE.to_owned(),
                variables::recording::IS_PAUSED.to_owned(),
                variables::recording::DURATION_MS.to_owned(),
            ],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());

        match self.sink.get_record_status().await {
            Ok(status) => {
                let stack = ctx
                    .arg_stack
                    .clone()
                    .set(
                        variables::recording::IS_ACTIVE.to_owned(),
                        Variant::Bool(status.active),
                    )
                    .set(
                        variables::recording::IS_PAUSED.to_owned(),
                        Variant::Bool(status.paused),
                    )
                    .set(
                        variables::recording::DURATION_MS.to_owned(),
                        Variant::Int(status.duration_ms),
                    );
                (timer.success(), Some(stack))
            }
            Err(e) => (timer.finish(step_failure::failed(&e)), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runners::test_support::{MockSink, make_ctx};
    use forge_types::SubActionOutcome;
    use std::collections::BTreeMap;

    async fn queried() -> ArgStack {
        let runner = QueryRecordStatusRunner::new(Arc::new(MockSink));
        let empty = ArgStack::new();
        let (telemetry, stack) = runner.execute(&BTreeMap::new(), &make_ctx(&empty)).await;
        assert!(matches!(telemetry.outcome, SubActionOutcome::Success));
        stack.unwrap()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn sets_status_fields() {
            let stack = queried().await;

            assert_eq!(
                [
                    stack.get("obs.record.is_active"),
                    stack.get("obs.record.is_paused"),
                    stack.get("obs.record.duration_ms"),
                ],
                [
                    Some(&Variant::Bool(true)),
                    Some(&Variant::Bool(false)),
                    Some(&Variant::Int(12_000)),
                ]
            );
        }

        #[tokio::test]
        async fn omits_absent_output_path() {
            assert_eq!(queried().await.get("obs.record.output_path"), None);
        }
    }
}
