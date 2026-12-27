use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, IntegerEditor, IntegerField, NumberField, OptionalField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::fields::optional_number;
use crate::runners::step_failure;
use crate::sink::{ModelTint, VTubeSink};
use crate::vocabulary::{config_keys, sub_action_ids};

const CHANNEL_MAX: i64 = 255;

const CHANNEL_BOUNDS: ValueBounds = ValueBounds {
    min: Some(0),
    max: Some(CHANNEL_MAX),
};

const COLOR_R: IntegerField = IntegerField {
    key: config_keys::COLOR_R,
    label: "Red",
    editor: IntegerEditor::Number,
    default: CHANNEL_MAX,
    bounds: CHANNEL_BOUNDS,
};

const COLOR_G: IntegerField = IntegerField {
    key: config_keys::COLOR_G,
    label: "Green",
    editor: IntegerEditor::Number,
    default: CHANNEL_MAX,
    bounds: CHANNEL_BOUNDS,
};

const COLOR_B: IntegerField = IntegerField {
    key: config_keys::COLOR_B,
    label: "Blue",
    editor: IntegerEditor::Number,
    default: CHANNEL_MAX,
    bounds: CHANNEL_BOUNDS,
};

const COLOR_A: IntegerField = IntegerField {
    key: config_keys::COLOR_A,
    label: "Alpha",
    editor: IntegerEditor::Number,
    default: CHANNEL_MAX,
    bounds: CHANNEL_BOUNDS,
};

const MIX_WITH_SCENE_LIGHTING: OptionalField<NumberField> = optional_number(
    config_keys::MIX_WITH_SCENE_LIGHTING,
    "Mix With Scene Lighting",
    "0.0 to 1.0",
);

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &COLOR_R,
    &COLOR_G,
    &COLOR_B,
    &COLOR_A,
    &MIX_WITH_SCENE_LIGHTING,
]);

struct Tint {
    r: i64,
    g: i64,
    b: i64,
    a: i64,
    mix_with_scene_lighting: Option<f64>,
}

fn read_tint(config: &SubActionConfig, args: &ArgStack) -> Result<Tint, ConfigProblem> {
    Ok(Tint {
        r: COLOR_R.read(config, args)?,
        g: COLOR_G.read(config, args)?,
        b: COLOR_B.read(config, args)?,
        a: COLOR_A.read(config, args)?,
        mix_with_scene_lighting: MIX_WITH_SCENE_LIGHTING.read(config, args)?,
    })
}

pub(crate) struct ModelTintRunner {
    sink: Arc<dyn VTubeSink>,
}

impl ModelTintRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for ModelTintRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Tint Model"
    }
    fn summary(&self) -> &str {
        "Applies a color tint over every ArtMesh on the VTube Studio model."
    }
    fn search_text(&self) -> &str {
        "vtube model tint color overlay art mesh vts"
    }
    fn icon_name(&self) -> &str {
        "droplet"
    }
}

#[async_trait]
impl SubActionRunner for ModelTintRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODEL_TINT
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
        let tint = match read_tint(config, ctx.arg_stack) {
            Ok(tint) => tint,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = step_failure::outcome(
            &self
                .sink
                .tint_all_art_meshes(&ModelTint {
                    color_r: tint.r,
                    color_g: tint.g,
                    color_b: tint.b,
                    color_a: tint.a,
                    mix_with_scene_lighting: tint.mix_with_scene_lighting,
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
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with_sink() -> (ModelTintRunner, Arc<MockSink>) {
        let sink = Arc::new(MockSink::new());
        (
            ModelTintRunner::new(Arc::clone(&sink) as Arc<dyn VTubeSink>),
            sink,
        )
    }

    #[tokio::test]
    async fn tints_white_with_default_config() {
        let (runner, sink) = runner_with_sink();
        let stack = ArgStack::new();

        runner
            .execute(&runner.default_config(), &make_ctx(&stack))
            .await;

        assert_eq!(
            sink.numbers_sent_to("tint_all_art_meshes")
                .map(|args| args[..4].to_vec()),
            Some(vec![Some(255.0); 4])
        );
    }

    #[tokio::test]
    async fn forwards_byte_range_ends_unchanged() {
        let (runner, sink) = runner_with_sink();
        let config = BTreeMap::from([
            ("color_r".to_owned(), Variant::Int(0)),
            ("color_g".to_owned(), Variant::String("255".to_owned())),
            ("color_b".to_owned(), Variant::Int(255)),
            ("color_a".to_owned(), Variant::String("0".to_owned())),
        ]);
        let stack = ArgStack::new();

        runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            sink.numbers_sent_to("tint_all_art_meshes")
                .map(|args| args[..4].to_vec()),
            Some(vec![Some(0.0), Some(255.0), Some(255.0), Some(0.0)])
        );
    }

    #[rstest]
    #[case::red_above_range("color_r", Variant::Int(256))]
    #[case::green_below_range("color_g", Variant::String("-1".to_owned()))]
    #[case::blue_below_range("color_b", Variant::Int(-1))]
    #[case::alpha_above_range("color_a", Variant::String("256".to_owned()))]
    #[tokio::test]
    async fn rejects_channel_past_byte_range_without_tinting(
        #[case] key: &str,
        #[case] value: Variant,
    ) {
        let (runner, sink) = runner_with_sink();
        let config = BTreeMap::from([(key.to_owned(), value)]);
        let stack = ArgStack::new();

        let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

        assert!(
            matches!(&tel.outcome, SubActionOutcome::Failed(reason)
                if rejected_field(reason) == Some(key)),
            "{:?}",
            tel.outcome,
        );
        assert!(!sink.was_called());
    }

    #[rstest]
    #[case::blank(Variant::String(" ".to_owned()))]
    #[case::boolean(Variant::Bool(true))]
    #[tokio::test]
    async fn omits_unusable_scene_lighting_mix(#[case] mix: Variant) {
        let (runner, sink) = runner_with_sink();
        let config = BTreeMap::from([("mix_with_scene_lighting".to_owned(), mix)]);
        let stack = ArgStack::new();

        let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            (
                tel.outcome,
                sink.numbers_sent_to("tint_all_art_meshes")
                    .map(|args| args[4])
            ),
            (SubActionOutcome::Success, Some(None))
        );
    }
}
