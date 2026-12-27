use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, NumberField, OptionalField, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, ToggleField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::fields::optional_number;
use crate::runners::step_failure;
use crate::sink::VTubeSink;
use crate::vocabulary::{config_keys, sub_action_ids};

const DEFAULT_OVERRIDE_SECONDS: f64 = 2.0;
const FULL_STRENGTH: f64 = 1.0;
const NO_STRENGTH: f64 = 0.0;

const ENABLED: ToggleField = ToggleField {
    key: config_keys::ENABLED,
    label: "Physics Enabled",
    default: true,
};

const OVERRIDE_DURATION: OptionalField<NumberField> =
    optional_number(config_keys::DURATION, "Duration (s)", "0.5 to 5");

const CONFIG: ConfigSpec = ConfigSpec::new(&[&ENABLED, &OVERRIDE_DURATION]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(bool, Option<f64>), ConfigProblem> {
    Ok((
        ENABLED.read(config, args)?,
        OVERRIDE_DURATION.read(config, args)?,
    ))
}

pub(crate) struct ModelSetPhysicsRunner {
    sink: Arc<dyn VTubeSink>,
}

impl ModelSetPhysicsRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for ModelSetPhysicsRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Toggle Physics"
    }
    fn summary(&self) -> &str {
        "Temporarily overrides the VTube Studio model's physics strength."
    }
    fn search_text(&self) -> &str {
        "vtube model physics toggle strength override wind vts"
    }
    fn icon_name(&self) -> &str {
        "activity"
    }
}

#[async_trait]
impl SubActionRunner for ModelSetPhysicsRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODEL_SET_PHYSICS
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
        let (enabled, duration) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let strength = if enabled { FULL_STRENGTH } else { NO_STRENGTH };
        let outcome = step_failure::outcome(
            &self
                .sink
                .set_physics_override(strength, duration.unwrap_or(DEFAULT_OVERRIDE_SECONDS))
                .await,
        );
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runners::test_support::{MockSink, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    #[rstest]
    #[case::enabled_by_default(BTreeMap::new(), 1.0)]
    #[case::disabled(BTreeMap::from([("enabled".to_owned(), Variant::Bool(false))]), 0.0)]
    #[tokio::test]
    async fn sends_strength_for_enabled_flag(
        #[case] config: SubActionConfig,
        #[case] expected: f64,
    ) {
        let sink = Arc::new(MockSink::new());
        let runner = ModelSetPhysicsRunner::new(Arc::clone(&sink) as Arc<dyn VTubeSink>);
        let stack = ArgStack::new();

        runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            sink.numbers_sent_to("set_physics_override")
                .map(|args| args[0]),
            Some(Some(expected))
        );
    }
}
