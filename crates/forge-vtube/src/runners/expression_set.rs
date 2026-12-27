use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, PickedTextField, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TextPicker, ToggleField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::step_failure;
use crate::sink::VTubeSink;
use crate::vocabulary::{config_keys, picker_keys, sub_action_ids};

const EXPRESSION_FILE: PickedTextField = PickedTextField {
    key: config_keys::EXPRESSION_FILE,
    label: "Expression",
    picker: TextPicker::Options {
        options_key: picker_keys::EXPRESSION_FILES,
    },
    default: "",
    required: true,
};

const ACTIVE: ToggleField = ToggleField {
    key: config_keys::ACTIVE,
    label: "Active",
    default: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&EXPRESSION_FILE, &ACTIVE]);

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<(String, bool), ConfigProblem> {
    Ok((
        EXPRESSION_FILE.read(config, args)?,
        ACTIVE.read(config, args)?,
    ))
}

pub(crate) struct ExpressionSetRunner {
    sink: Arc<dyn VTubeSink>,
}

impl ExpressionSetRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for ExpressionSetRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Set Expression"
    }
    fn summary(&self) -> &str {
        "Activates or deactivates a VTube Studio expression."
    }
    fn search_text(&self) -> &str {
        "vtube expression activate toggle face vts"
    }
    fn icon_name(&self) -> &str {
        "mood-smile"
    }
}

#[async_trait]
impl SubActionRunner for ExpressionSetRunner {
    fn id(&self) -> &str {
        sub_action_ids::EXPRESSION_SET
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
        let (expression_file, active) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome =
            step_failure::outcome(&self.sink.set_expression(&expression_file, active).await);
        (timer.finish(outcome), None)
    }
}
