use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, ProducedVariable, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionIo, SubActionRunner, TextEditor, TextField, TypedField,
    VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};

use crate::engine::scheduled_runs::ScheduledRunsHandle;
use crate::sub_action_runners::step_messages;

pub const CANCEL_SCHEDULED_KIND_ID: &str = "core.action.cancel_scheduled";

pub(crate) const DEFAULT_CANCELLED_VARIABLE: &str = "schedule.cancelled";

const CANCELLED_INTO_KEY: &str = "into_var";

const SCHEDULE_KEY: TextField = TextField {
    key: "key",
    label: "Key (exact match)",
    editor: TextEditor::Line {
        placeholder: "vip-removal:%user_id%",
    },
    default: "",
    required: true,
};

const CANCELLED_INTO: VariableField = VariableField {
    key: CANCELLED_INTO_KEY,
    label: "Output Variable (bool)",
    placeholder: DEFAULT_CANCELLED_VARIABLE,
    default: DEFAULT_CANCELLED_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SCHEDULE_KEY, &CANCELLED_INTO]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String), ConfigProblem> {
    Ok((
        SCHEDULE_KEY.read(config, args)?,
        CANCELLED_INTO.read(config, args)?,
    ))
}

pub(crate) struct CoreActionCancelScheduledRunner {
    scheduled_runs: ScheduledRunsHandle,
}

impl CoreActionCancelScheduledRunner {
    pub(crate) fn new(scheduled_runs: ScheduledRunsHandle) -> Self {
        Self { scheduled_runs }
    }
}

impl StepCatalogEntry for CoreActionCancelScheduledRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Delay
    }
    fn label(&self) -> &str {
        "Cancel Scheduled Action"
    }
    fn summary(&self) -> &str {
        "Cancel the pending scheduled run with this exact key"
    }
    fn search_text(&self) -> &str {
        "cancel scheduled action unschedule remove pending key delay timer"
    }
    fn icon_name(&self) -> &str {
        "circle-x"
    }
}

#[async_trait]
impl SubActionRunner for CoreActionCancelScheduledRunner {
    fn id(&self) -> &str {
        CANCEL_SCHEDULED_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: CANCELLED_INTO_KEY.to_owned(),
                kind: Some(VariantKind::Bool),
                label: "Scheduled run cancelled".to_owned(),
            }],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, CANCEL_SCHEDULED_KIND_ID);
        let (key, into_var) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let cancelled = match self.scheduled_runs.cancel_by_key(&key).await {
            Ok(cancelled) => cancelled,
            Err(e) => return (timer.failed(step_messages::schedule_failed(e).into()), None),
        };
        let stack = ctx
            .arg_stack
            .clone()
            .set(into_var, Variant::Bool(cancelled));
        (timer.success(), Some(stack))
    }
}
