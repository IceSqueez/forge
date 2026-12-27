use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, JsonObjectField, PickedTextField, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TextPicker, ToggleField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};
use serde_json::{Map, Value};

use super::step_failure;
use crate::ObsSink;
use crate::vocabulary::{config_keys, picker_keys, sub_action_ids};

const SOURCE: PickedTextField = PickedTextField {
    key: config_keys::SOURCE,
    label: "Input Source",
    picker: TextPicker::Options {
        options_key: picker_keys::INPUT_NAMES,
    },
    default: "",
    required: true,
};

const SETTINGS_JSON: JsonObjectField = JsonObjectField {
    key: config_keys::SETTINGS_JSON,
    label: "Settings (JSON)",
    default: "{}",
};

const OVERLAY: ToggleField = ToggleField {
    key: config_keys::OVERLAY,
    label: "Overlay (merge with existing settings)",
    default: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SOURCE, &SETTINGS_JSON, &OVERLAY]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, Map<String, Value>, bool), ConfigProblem> {
    Ok((
        SOURCE.read(config, args)?,
        SETTINGS_JSON.read(config, args)?,
        OVERLAY.read(config, args)?,
    ))
}

pub(crate) struct SetInputSettingsRunner {
    sink: Arc<dyn ObsSink>,
}

impl SetInputSettingsRunner {
    pub(crate) fn new(sink: Arc<dyn ObsSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for SetInputSettingsRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Set Input Settings"
    }
    fn summary(&self) -> &str {
        "Applies a JSON settings object to an OBS input source."
    }
    fn search_text(&self) -> &str {
        "obs input source settings json apply configure properties"
    }
    fn icon_name(&self) -> &str {
        "settings"
    }
}

#[async_trait]
impl SubActionRunner for SetInputSettingsRunner {
    fn id(&self) -> &str {
        sub_action_ids::SOURCE_SET_INPUT_SETTINGS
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
        let (source, settings, overlay) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = step_failure::outcome(
            &self
                .sink
                .set_input_settings(&source, &settings, overlay)
                .await,
        );
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runners::test_support::{RecordingSink, make_ctx, rejected_field};
    use forge_types::SubActionOutcome;
    use forge_types::Variant;
    use rstest::rstest;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn config_with(settings: Variant, overlay: bool) -> SubActionConfig {
        BTreeMap::from([
            ("source".to_owned(), Variant::String("Webcam".to_owned())),
            ("settings_json".to_owned(), settings),
            ("overlay".to_owned(), Variant::Bool(overlay)),
        ])
    }

    mod execute {
        use super::*;

        #[rstest]
        #[case::overlay(true)]
        #[case::replace(false)]
        #[tokio::test]
        async fn passes_object_unchanged(#[case] overlay: bool) {
            let settings = json!({
                "url": null,
                "transform": {"crop": {"left": 4, "label": null}, "flip": true},
                "source": {"type": "x", "value": 1},
                "items": [1, null, "two"],
            });
            let text = serde_json::to_string(&settings).unwrap();
            let serde_json::Value::Object(expected) = settings else {
                unreachable!()
            };
            let sink = RecordingSink::new();
            let runner = SetInputSettingsRunner::new(Arc::clone(&sink) as Arc<dyn ObsSink>);
            let stack = ArgStack::new();

            let (tel, _) = runner
                .execute(
                    &config_with(Variant::String(text), overlay),
                    &make_ctx(&stack),
                )
                .await;

            assert_eq!(
                (tel.outcome, sink.input_settings_calls()),
                (
                    SubActionOutcome::Success,
                    vec![("Webcam".to_owned(), expected, overlay)]
                )
            );
        }

        #[tokio::test]
        async fn substitutes_referenced_text() {
            let sink = RecordingSink::new();
            let runner = SetInputSettingsRunner::new(Arc::clone(&sink) as Arc<dyn ObsSink>);
            let stack =
                ArgStack::new().set("left_text".to_owned(), Variant::String("12:34".to_owned()));
            let config = config_with(
                Variant::String(r#"{"text": "%left_text%"}"#.to_owned()),
                true,
            );

            let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

            let serde_json::Value::Object(expected) = json!({"text": "12:34"}) else {
                unreachable!()
            };
            assert_eq!(
                (tel.outcome, sink.input_settings_calls()),
                (
                    SubActionOutcome::Success,
                    vec![("Webcam".to_owned(), expected, true)]
                )
            );
        }

        #[tokio::test]
        async fn fails_malformed_settings_without_sink_call() {
            let sink = RecordingSink::new();
            let runner = SetInputSettingsRunner::new(Arc::clone(&sink) as Arc<dyn ObsSink>);
            let config = config_with(Variant::String("{not valid".to_owned()), true);
            let stack = ArgStack::new();

            let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

            let failed_field = match &tel.outcome {
                SubActionOutcome::Failed(reason) => rejected_field(reason),
                _ => None,
            };
            assert_eq!(
                (failed_field, sink.calls().is_empty()),
                (Some("settings_json"), true)
            );
        }
    }
}
