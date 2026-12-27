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

const HOTKEY_ID: PickedTextField = PickedTextField {
    key: config_keys::HOTKEY_ID,
    label: "Hotkey",
    picker: TextPicker::Options {
        options_key: picker_keys::HOTKEY_IDS,
    },
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&HOTKEY_ID]);

pub(crate) struct HotkeyTriggerRunner {
    sink: Arc<dyn VTubeSink>,
}

impl HotkeyTriggerRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for HotkeyTriggerRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Trigger Hotkey"
    }
    fn summary(&self) -> &str {
        "Triggers a VTube Studio hotkey by its ID."
    }
    fn search_text(&self) -> &str {
        "vtube hotkey trigger animation expression vts"
    }
    fn icon_name(&self) -> &str {
        "bolt"
    }
}

#[async_trait]
impl SubActionRunner for HotkeyTriggerRunner {
    fn id(&self) -> &str {
        sub_action_ids::HOTKEY_TRIGGER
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
        let hotkey_id = match HOTKEY_ID.read(config, ctx.arg_stack) {
            Ok(hotkey_id) => hotkey_id,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = step_failure::outcome(&self.sink.trigger_hotkey(&hotkey_id).await);
        (timer.finish(outcome), None)
    }
}
