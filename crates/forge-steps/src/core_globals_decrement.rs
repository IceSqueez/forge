use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{EventSource, GlobalDecremented, TypedEvent};
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TypedField,
};
use forge_storage::GlobalsRepo;
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::core_globals_shared::{AMOUNT, GLOBAL_BY_NAME, global_name};
use crate::step_messages;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&GLOBAL_BY_NAME, &AMOUNT]);

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<(String, i64), ConfigProblem> {
    Ok((
        global_name(&GLOBAL_BY_NAME, config, args)?,
        AMOUNT.read(config, args)?,
    ))
}

pub(crate) struct CoreGlobalsDecrementRunner {
    globals: Arc<dyn GlobalsRepo>,
}

impl CoreGlobalsDecrementRunner {
    pub(crate) fn new(globals: Arc<dyn GlobalsRepo>) -> Self {
        Self { globals }
    }
}

impl StepCatalogEntry for CoreGlobalsDecrementRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Globals
    }
    fn label(&self) -> &str {
        "Decrement Global"
    }
    fn summary(&self) -> &str {
        "Decrement a numeric global variable by an amount"
    }
    fn search_text(&self) -> &str {
        "decrement global variable counter subtract minus"
    }
    fn icon_name(&self) -> &str {
        "minus"
    }
}

#[async_trait]
impl SubActionRunner for CoreGlobalsDecrementRunner {
    fn id(&self) -> &str {
        "core.globals.decrement"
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
        let (resolved_key, amount) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let Some(delta) = amount.checked_neg() else {
            return (
                timer.failed(step_messages::amount_not_negatable(amount).into()),
                None,
            );
        };

        let outcome = match self.globals.incr(&resolved_key, delta).await {
            Ok(new_val) => {
                GlobalDecremented {
                    key: resolved_key.clone(),
                    delta: amount,
                    new_value: new_val.to_plain_json(),
                }
                .publish(
                    ctx.publisher,
                    EventSource::Core,
                    Some(ctx.parent_event_id),
                );
                SubActionOutcome::Success
            }
            Err(e) => SubActionOutcome::Failed(forge_engine::storage_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}
