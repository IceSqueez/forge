use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, DurationBounds, DurationField, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TypedField,
};
use forge_registry::{StepCardDetail, card_int};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

const MAX_DELAY_MS: i64 = 60_000;
const DEFAULT_DELAY_MS: i64 = 1_000;

pub const WAIT_KIND_ID: &str = "core.logic.wait";
pub const WAIT_MS_KEY: &str = "ms";

const DELAY: DurationField = DurationField {
    key: WAIT_MS_KEY,
    label: "Duration",
    default: DEFAULT_DELAY_MS,
    bounds: DurationBounds::in_millis(0, MAX_DELAY_MS),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&DELAY]);

pub struct CoreLogicWaitRunner;

impl StepCatalogEntry for CoreLogicWaitRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Delay
    }
    fn label(&self) -> &str {
        "Wait"
    }
    fn summary(&self) -> &str {
        "Pause execution for a number of milliseconds (capped at 60s)"
    }
    fn search_text(&self) -> &str {
        "wait delay sleep pause ms milliseconds"
    }
    fn icon_name(&self) -> &str {
        "clock-pause"
    }

    fn card_detail(&self, config: &SubActionConfig) -> Option<StepCardDetail> {
        let ms = card_int(config, WAIT_MS_KEY).unwrap_or(0);
        Some(StepCardDetail::Message(
            crate::step_messages::step_wait_detail(ms),
        ))
    }
}

#[async_trait]
impl SubActionRunner for CoreLogicWaitRunner {
    fn id(&self) -> &str {
        WAIT_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, WAIT_KIND_ID);
        let delay = match DELAY.read(config, ctx.arg_stack) {
            Ok(delay) => delay,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = ctx.cancel.cancelled() => {}
        }

        (timer.success(), None)
    }
}
