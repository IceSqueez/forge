use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, ToggleField, TypedField,
};
use forge_types::{ArgStack, QueueId, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::core_queue_shared::QUEUE;
use crate::sub_action_runners::step_messages;
use forge_engine::{ClearMode, QueueSchedulerHandle};

const KEEP_CURRENT: ToggleField = ToggleField {
    key: "keep_current",
    label: "Keep running action",
    default: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&QUEUE, &KEEP_CURRENT]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(QueueId, bool), ConfigProblem> {
    Ok((QUEUE.read(config, args)?, KEEP_CURRENT.read(config, args)?))
}

pub(crate) struct CoreQueueClearRunner {
    scheduler: QueueSchedulerHandle,
}

impl CoreQueueClearRunner {
    pub(crate) fn new(scheduler: QueueSchedulerHandle) -> Self {
        Self { scheduler }
    }

    async fn run(&self, queue_id: QueueId, keep_current: bool) -> SubActionOutcome {
        let mode = if keep_current {
            ClearMode::KeepCurrent
        } else {
            ClearMode::CancelCurrent
        };
        match self.scheduler.clear(queue_id, mode).await {
            Ok(_) => SubActionOutcome::Success,
            Err(e) => SubActionOutcome::Failed(step_messages::scheduler_failed(e).into()),
        }
    }
}

impl StepCatalogEntry for CoreQueueClearRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Clear Queue"
    }
    fn summary(&self) -> &str {
        "Drop a queue's pending actions, optionally stopping the running one"
    }
    fn search_text(&self) -> &str {
        "clear queue empty flush drop pending purge"
    }
    fn icon_name(&self) -> &str {
        "trash"
    }
}

#[async_trait]
impl SubActionRunner for CoreQueueClearRunner {
    fn id(&self) -> &str {
        "core.queue.clear"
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
        let (queue_id, keep_current) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = self.run(queue_id, keep_current).await;
        (timer.finish(outcome), None)
    }
}
