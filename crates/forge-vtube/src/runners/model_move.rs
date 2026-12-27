use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, NumberField, OptionalField, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::fields::{DURATION, IMMEDIATE_SECONDS, ROTATION, X, Y, optional_number};
use crate::runners::step_failure;
use crate::sink::{ModelMove, VTubeSink};
use crate::vocabulary::{config_keys, sub_action_ids};

const SIZE: OptionalField<NumberField> = optional_number(config_keys::SIZE, "Size", "-100 to 100");

const CONFIG: ConfigSpec = ConfigSpec::new(&[&X, &Y, &ROTATION, &SIZE, &DURATION]);

struct MoveTarget {
    x: Option<f64>,
    y: Option<f64>,
    rotation: Option<f64>,
    size: Option<f64>,
    duration: Option<f64>,
}

impl MoveTarget {
    fn is_empty(&self) -> bool {
        self.x.is_none() && self.y.is_none() && self.rotation.is_none() && self.size.is_none()
    }
}

fn read_target(config: &SubActionConfig, args: &ArgStack) -> Result<MoveTarget, ConfigProblem> {
    Ok(MoveTarget {
        x: X.read(config, args)?,
        y: Y.read(config, args)?,
        rotation: ROTATION.read(config, args)?,
        size: SIZE.read(config, args)?,
        duration: DURATION.read(config, args)?,
    })
}

pub(crate) struct ModelMoveRunner {
    sink: Arc<dyn VTubeSink>,
}

impl ModelMoveRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for ModelMoveRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Move Model"
    }
    fn summary(&self) -> &str {
        "Moves or rotates the VTube Studio model on screen."
    }
    fn search_text(&self) -> &str {
        "vtube model move position rotate x y vts"
    }
    fn icon_name(&self) -> &str {
        "arrows-move"
    }
}

#[async_trait]
impl SubActionRunner for ModelMoveRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODEL_MOVE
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
        let target = match read_target(config, ctx.arg_stack) {
            Ok(target) => target,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        if target.is_empty() {
            return (timer.success(), None);
        }
        let outcome = step_failure::outcome(
            &self
                .sink
                .move_model(&ModelMove {
                    x: target.x,
                    y: target.y,
                    rotation: target.rotation,
                    size: target.size,
                    time_in_seconds: target.duration.unwrap_or(IMMEDIATE_SECONDS),
                })
                .await,
        );
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::runners::test_support::{MockSink, make_ctx};
    use forge_types::SubActionOutcome;
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    #[rstest]
    #[case::no_fields(BTreeMap::new())]
    #[case::duration_only(BTreeMap::from([("duration".to_owned(), Variant::Float(0.5))]))]
    #[tokio::test]
    async fn skips_sink_without_coordinates(#[case] config: SubActionConfig) {
        let sink = Arc::new(MockSink::new());
        let runner = ModelMoveRunner::new(Arc::clone(&sink) as Arc<dyn VTubeSink>);
        let stack = ArgStack::new();

        let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            (tel.outcome, sink.was_called()),
            (SubActionOutcome::Success, false)
        );
    }

    #[tokio::test]
    async fn forwards_set_coordinates() {
        let sink = Arc::new(MockSink::new());
        let runner = ModelMoveRunner::new(Arc::clone(&sink) as Arc<dyn VTubeSink>);
        let config = BTreeMap::from([
            ("x".to_owned(), Variant::Float(0.3)),
            ("rotation".to_owned(), Variant::Float(90.0)),
            ("duration".to_owned(), Variant::Float(0.25)),
        ]);
        let stack = ArgStack::new();

        runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            sink.numbers_sent_to("move_model"),
            Some(vec![Some(0.3), None, Some(90.0), None, Some(0.25)])
        );
    }
}
