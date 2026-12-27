use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, NumberField, PickedTextField, RunContext, StepCatalogEntry,
    StepTimer, StoredNumber, SubActionCategory, SubActionRunner, TextPicker, TypedField,
    ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::step_failure;
use crate::ObsSink;
use crate::vocabulary::{config_keys, picker_keys, sub_action_ids};

const SOURCE: PickedTextField = PickedTextField {
    key: config_keys::SOURCE,
    label: "Audio Input",
    picker: TextPicker::Options {
        options_key: picker_keys::AUDIO_INPUTS,
    },
    default: "",
    required: true,
};

const VOLUME_DB: NumberField = NumberField {
    key: config_keys::VOLUME_DB,
    label: "Volume (dB)",
    placeholder: "e.g. -6.0",
    default: StoredNumber::Text("0.0"),
    bounds: ValueBounds::UNBOUNDED,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SOURCE, &VOLUME_DB]);

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<(String, f64), ConfigProblem> {
    Ok((SOURCE.read(config, args)?, VOLUME_DB.read(config, args)?))
}

pub(crate) struct SetVolumeRunner {
    sink: Arc<dyn ObsSink>,
}

impl SetVolumeRunner {
    pub(crate) fn new(sink: Arc<dyn ObsSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for SetVolumeRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Set Source Volume"
    }
    fn summary(&self) -> &str {
        "Sets the volume of an audio input in dB."
    }
    fn search_text(&self) -> &str {
        "obs audio volume input set db decibel source"
    }
    fn icon_name(&self) -> &str {
        "volume-2"
    }
}

#[async_trait]
impl SubActionRunner for SetVolumeRunner {
    fn id(&self) -> &str {
        sub_action_ids::AUDIO_SET_VOLUME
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
        let (source, db) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = step_failure::outcome(&self.sink.set_input_volume_db(&source, db).await);
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runners::test_support::{RecordingSink, make_ctx, rejected_field};
    use forge_types::SubActionOutcome;
    use forge_types::Variant;
    use std::collections::BTreeMap;

    fn with_db(db: Option<Variant>) -> SubActionConfig {
        let mut config = BTreeMap::from([("source".to_owned(), Variant::String("Mic".to_owned()))]);
        if let Some(db) = db {
            config.insert("volume_db".to_owned(), db);
        }
        config
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn sets_zero_db_when_level_absent() {
            let sink = RecordingSink::new();
            let runner = SetVolumeRunner::new(Arc::clone(&sink) as Arc<dyn ObsSink>);
            let stack = ArgStack::new();

            let (tel, _) = runner.execute(&with_db(None), &make_ctx(&stack)).await;

            assert_eq!(
                (tel.outcome, sink.calls()),
                (
                    SubActionOutcome::Success,
                    vec!["set_input_volume_db(Mic,0)".to_owned()]
                )
            );
        }

        #[tokio::test]
        async fn fails_unparseable_level_without_sink_call() {
            let sink = RecordingSink::new();
            let runner = SetVolumeRunner::new(Arc::clone(&sink) as Arc<dyn ObsSink>);
            let stack = ArgStack::new();
            let config = with_db(Some(Variant::String("loud".to_owned())));

            let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

            let failed_field = match &tel.outcome {
                SubActionOutcome::Failed(reason) => rejected_field(reason),
                _ => None,
            };
            assert_eq!(
                (failed_field, sink.calls().is_empty()),
                (Some("volume_db"), true)
            );
        }

        #[tokio::test]
        async fn sets_configured_level_on_configured_source() {
            let sink = RecordingSink::new();
            let stack = ArgStack::new();
            let config = with_db(Some(Variant::String("-6.0".to_owned())));

            let (tel, extra) = SetVolumeRunner::new(sink.clone())
                .execute(&config, &make_ctx(&stack))
                .await;

            assert_eq!(
                (tel.outcome, sink.calls(), extra.is_none()),
                (
                    SubActionOutcome::Success,
                    vec!["set_input_volume_db(Mic,-6)".to_owned()],
                    true
                )
            );
        }
    }
}
