use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_registry::{
    CodeField, CodeKind, CodeLanguage, ConfigProblem, ConfigSpec, DurationBounds, DurationField,
    RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionIo, SubActionRunner,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant};
use tokio::time::Instant;

use forge_engine::ConditionGate;

const POLL_MIN_MS: i64 = 100;
const POLL_MAX_MS: i64 = 30_000;
const DEFAULT_POLL_MS: i64 = 500;
const TIMEOUT_MIN_MS: i64 = 100;
const TIMEOUT_MAX_MS: i64 = 600_000;
const DEFAULT_TIMEOUT_MS: i64 = 30_000;

const WAIT_ELAPSED_MS_VAR: &str = "wait.elapsed_ms";
const WAIT_TIMED_OUT_VAR: &str = "wait.timed_out";

const CONDITION: CodeField = CodeField {
    key: "condition",
    label: "Condition",
    language: CodeLanguage::Rhai,
    kind: CodeKind::Expression,
    default: "",
    required: true,
};

const POLL_INTERVAL: DurationField = DurationField {
    key: "poll_interval_ms",
    label: "Poll Interval",
    default: DEFAULT_POLL_MS,
    bounds: DurationBounds::in_millis(POLL_MIN_MS, POLL_MAX_MS),
};

const TIMEOUT: DurationField = DurationField {
    key: "timeout_ms",
    label: "Timeout",
    default: DEFAULT_TIMEOUT_MS,
    bounds: DurationBounds::in_millis(TIMEOUT_MIN_MS, TIMEOUT_MAX_MS),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&CONDITION, &POLL_INTERVAL, &TIMEOUT]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, Duration, Duration), ConfigProblem> {
    Ok((
        CONDITION.read(config, args)?,
        POLL_INTERVAL.read(config, args)?,
        TIMEOUT.read(config, args)?,
    ))
}

pub struct CoreLogicWaitUntilRunner {
    gate: Arc<ConditionGate>,
}

impl CoreLogicWaitUntilRunner {
    pub fn new(gate: Arc<ConditionGate>) -> Self {
        Self { gate }
    }
}

impl StepCatalogEntry for CoreLogicWaitUntilRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Delay
    }
    fn label(&self) -> &str {
        "Wait Until"
    }
    fn summary(&self) -> &str {
        "Poll a condition until it holds or a timeout elapses"
    }
    fn search_text(&self) -> &str {
        "wait until condition poll block timeout flow control"
    }
    fn icon_name(&self) -> &str {
        "hourglass"
    }
}

#[async_trait]
impl SubActionRunner for CoreLogicWaitUntilRunner {
    fn id(&self) -> &str {
        "core.logic.wait_until"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            fixed_outputs: vec![
                WAIT_ELAPSED_MS_VAR.to_owned(),
                WAIT_TIMED_OUT_VAR.to_owned(),
            ],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (condition, poll_interval, timeout) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let begin = Instant::now();
        let deadline = begin + timeout;

        let mut timed_out = false;
        loop {
            if ctx.cancel.is_cancelled() {
                break;
            }

            match self
                .gate
                .evaluate_with_args(&condition, ctx.arg_stack)
                .await
            {
                Ok(true) => break,
                Ok(false) => {}
                Err(e) => {
                    return (timer.failed(forge_engine::condition_failed(e).into()), None);
                }
            }

            let now = Instant::now();
            if now >= deadline {
                timed_out = true;
                break;
            }
            tokio::select! {
                _ = tokio::time::sleep(poll_interval.min(deadline - now)) => {}
                _ = ctx.cancel.cancelled() => {}
            }
        }

        let elapsed_ms = i64::try_from(begin.elapsed().as_millis()).unwrap_or(i64::MAX);
        let stack = ctx
            .arg_stack
            .clone()
            .set(WAIT_ELAPSED_MS_VAR.to_owned(), Variant::Int(elapsed_ms))
            .set(WAIT_TIMED_OUT_VAR.to_owned(), Variant::Bool(timed_out));

        (timer.success(), Some(stack))
    }
}
