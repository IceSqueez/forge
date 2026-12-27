use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, SubActionCategory, SubActionRegistry,
    SubActionRunner,
};
use forge_types::{
    Action, ActionId, ArgStack, DEFAULT_QUEUE_ID, ExecutionMode, SubActionConfig, SubActionStep,
    SubActionTelemetry, Variant,
};

pub(crate) const PICKING_STEP: &str = "fixture.pick_item";
pub(crate) const PICKED_KEY: &str = "target";

struct PickingStep {
    options_key: &'static str,
}

impl StepCatalogEntry for PickingStep {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Chat
    }

    fn label(&self) -> &str {
        PICKING_STEP
    }

    fn summary(&self) -> &str {
        PICKING_STEP
    }

    fn search_text(&self) -> &str {
        PICKING_STEP
    }

    fn icon_name(&self) -> &str {
        "bolt"
    }
}

#[async_trait::async_trait]
impl SubActionRunner for PickingStep {
    fn id(&self) -> &str {
        PICKING_STEP
    }

    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![FormField::DynamicSelect {
            key: PICKED_KEY,
            label: PICKED_KEY,
            options_key: self.options_key,
        }]
    }

    fn validate_config(&self, _: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }

    async fn execute(
        &self,
        _: &SubActionConfig,
        _: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        unreachable!("picking steps are inspected for references, never run")
    }
}

pub(crate) fn picking_registry(options_key: &'static str) -> SubActionRegistry {
    let mut registry = SubActionRegistry::new();
    registry
        .register(Box::new(PickingStep { options_key }))
        .expect("the picking step registers under its own id");
    registry
}

fn picking_step(picked: &str) -> SubActionStep {
    SubActionStep {
        kind_id: PICKING_STEP.to_owned(),
        config: SubActionConfig::from([(
            PICKED_KEY.to_owned(),
            Variant::String(picked.to_owned()),
        )]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

pub(crate) fn action_picking(name: &str, picked: &[&str]) -> Action {
    Action {
        id: ActionId::new(),
        name: name.to_owned(),
        group: None,
        queue_id: DEFAULT_QUEUE_ID,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::Sequential,
        description: None,
        sub_actions: picked.iter().map(|picked| picking_step(picked)).collect(),
    }
}
