use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigProblem, ConfigSpec, IntegerField, OptionalField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::choices::FadeMode;
use crate::runners::fields::{
    DURATION, IMMEDIATE_SECONDS, ITEM_INSTANCE_ID, ITEM_SIZE, ROTATION, X, Y,
    optional_whole_number, read_non_empty,
};
use crate::runners::step_failure;
use crate::sink::{ItemMove, ItemPlacement, VTubeSink};
use crate::vocabulary::{config_keys, sub_action_ids};

const ORDER: OptionalField<IntegerField> = optional_whole_number(
    config_keys::ORDER,
    "Order",
    ValueBounds {
        min: Some(-1000),
        max: Some(1000),
    },
);

const FADE_MODE: ChoiceField<FadeMode> = ChoiceField {
    key: config_keys::FADE_MODE,
    label: "Fade Mode",
    default: FadeMode::Linear,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &ITEM_INSTANCE_ID,
    &X,
    &Y,
    &ITEM_SIZE,
    &ROTATION,
    &ORDER,
    &DURATION,
    &FADE_MODE,
]);

struct MoveTarget {
    item_instance_id: String,
    x: Option<f64>,
    y: Option<f64>,
    size: Option<f64>,
    rotation: Option<f64>,
    order: Option<i64>,
    duration: Option<f64>,
    fade_mode: FadeMode,
}

impl MoveTarget {
    fn is_empty(&self) -> bool {
        self.x.is_none()
            && self.y.is_none()
            && self.size.is_none()
            && self.rotation.is_none()
            && self.order.is_none()
    }
}

fn read_target(config: &SubActionConfig, args: &ArgStack) -> Result<MoveTarget, ConfigProblem> {
    Ok(MoveTarget {
        item_instance_id: read_non_empty(&ITEM_INSTANCE_ID, config, args)?,
        x: X.read(config, args)?,
        y: Y.read(config, args)?,
        size: ITEM_SIZE.read(config, args)?,
        rotation: ROTATION.read(config, args)?,
        order: ORDER.read(config, args)?,
        duration: DURATION.read(config, args)?,
        fade_mode: FADE_MODE.read(config, args)?,
    })
}

pub(crate) struct ItemMoveRunner {
    sink: Arc<dyn VTubeSink>,
}

impl ItemMoveRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for ItemMoveRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Move Item"
    }
    fn summary(&self) -> &str {
        "Moves, resizes, or rotates a loaded VTube Studio item on screen."
    }
    fn search_text(&self) -> &str {
        "vtube item move position size rotate order fade vts"
    }
    fn icon_name(&self) -> &str {
        "arrows-move"
    }
}

#[async_trait]
impl SubActionRunner for ItemMoveRunner {
    fn id(&self) -> &str {
        sub_action_ids::ITEM_MOVE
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
                .move_item(&ItemMove {
                    item_instance_id: &target.item_instance_id,
                    placement: ItemPlacement {
                        x: target.x,
                        y: target.y,
                        size: target.size,
                        rotation: target.rotation,
                        order: target.order,
                    },
                    time_in_seconds: target.duration.unwrap_or(IMMEDIATE_SECONDS),
                    fade_mode: target.fade_mode,
                })
                .await,
        );
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::runners::test_support::{MockSink, make_ctx, rejected_field};
    use forge_types::SubActionOutcome;
    use forge_types::Variant;
    use std::collections::BTreeMap;

    fn config_with_id(id: &str) -> SubActionConfig {
        BTreeMap::from([(
            "item_instance_id".to_owned(),
            Variant::String(id.to_owned()),
        )])
    }

    fn runner_with_sink() -> (ItemMoveRunner, Arc<MockSink>) {
        let sink = Arc::new(MockSink::new());
        (
            ItemMoveRunner::new(Arc::clone(&sink) as Arc<dyn VTubeSink>),
            sink,
        )
    }

    #[tokio::test]
    async fn skips_sink_when_no_position_set() {
        let (runner, sink) = runner_with_sink();
        let stack = ArgStack::new();

        let (tel, _) = runner
            .execute(&config_with_id("item-1"), &make_ctx(&stack))
            .await;

        assert_eq!(
            (tel.outcome, sink.was_called()),
            (SubActionOutcome::Success, false)
        );
    }

    #[tokio::test]
    async fn forwards_interpolated_id() {
        let (runner, sink) = runner_with_sink();
        let stack =
            ArgStack::new().set("item".to_owned(), Variant::String("resolved-42".to_owned()));
        let mut config = config_with_id("%item%");
        config.insert("x".to_owned(), Variant::Float(0.5));

        runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            sink.strings_sent_to("move_item")
                .map(|args| args[0].clone()),
            Some("resolved-42".to_owned())
        );
    }

    #[tokio::test]
    async fn forwards_position() {
        let (runner, sink) = runner_with_sink();
        let stack = ArgStack::new();
        let mut config = config_with_id("item-1");
        config.insert("x".to_owned(), Variant::Float(0.5));

        runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            sink.numbers_sent_to("move_item").map(|args| args[0]),
            Some(Some(0.5))
        );
    }

    #[tokio::test]
    async fn rejects_unknown_fade_mode_without_moving_item() {
        let (runner, sink) = runner_with_sink();
        let mut config = config_with_id("item-1");
        config.insert("rotation".to_owned(), Variant::Float(10.0));
        config.insert("fade_mode".to_owned(), Variant::String("wobble".to_owned()));
        let stack = ArgStack::new();

        let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

        assert!(
            matches!(&tel.outcome, SubActionOutcome::Failed(reason)
                if rejected_field(reason) == Some("fade_mode")),
            "{:?}",
            tel.outcome,
        );
        assert!(!sink.was_called());
    }

    #[tokio::test]
    async fn forwards_known_fade_mode_verbatim() {
        let (runner, sink) = runner_with_sink();
        let mut config = config_with_id("item-1");
        config.insert("rotation".to_owned(), Variant::Float(10.0));
        config.insert("fade_mode".to_owned(), Variant::String("easeIn".to_owned()));
        let stack = ArgStack::new();

        runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            sink.strings_sent_to("move_item")
                .map(|args| args[1].clone()),
            Some("easeIn".to_owned())
        );
    }
}
