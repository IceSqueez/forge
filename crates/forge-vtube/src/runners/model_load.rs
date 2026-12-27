use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, PickedTextField, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextPicker, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::step_failure;
use crate::sink::VTubeSink;
use crate::vocabulary::{config_keys, picker_keys, sub_action_ids};

const MODEL_ID: PickedTextField = PickedTextField {
    key: config_keys::MODEL_ID,
    label: "Model",
    picker: TextPicker::Options {
        options_key: picker_keys::MODEL_IDS,
    },
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MODEL_ID]);

pub(crate) struct ModelLoadRunner {
    sink: Arc<dyn VTubeSink>,
}

impl ModelLoadRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for ModelLoadRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Load Model"
    }
    fn summary(&self) -> &str {
        "Loads a VTube Studio model by its ID."
    }
    fn search_text(&self) -> &str {
        "vtube model load avatar character vts"
    }
    fn icon_name(&self) -> &str {
        "user"
    }
}

#[async_trait]
impl SubActionRunner for ModelLoadRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODEL_LOAD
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
        let model_id = match MODEL_ID.read(config, ctx.arg_stack) {
            Ok(model_id) => model_id,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = step_failure::outcome(&self.sink.load_model(&model_id).await);
        (timer.finish(outcome), None)
    }
}
