use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, NumberField, RunContext, StepCatalogEntry, StepTimer, StoredNumber,
    SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use crate::runners::hold_registry::HoldRegistry;
use crate::runners::step_failure;
use crate::sink::VTubeSink;
use crate::vocabulary::{config_keys, sub_action_ids};

const PARAM_HOLD_RESEND_INTERVAL: Duration = Duration::from_millis(400);
const PARAM_HOLD_MAX_SECS: i64 = 600;

const PARAM_ID: TextField = TextField {
    key: config_keys::PARAM_ID,
    label: "Parameter ID",
    editor: TextEditor::Line {
        placeholder: "MyCustomParam",
    },
    default: "",
    required: true,
};

const VALUE: NumberField = NumberField {
    key: config_keys::VALUE,
    label: "Value",
    placeholder: "0.0",
    default: StoredNumber::Float(0.0),
    bounds: ValueBounds::UNBOUNDED,
};

const HOLD_SECS: NumberField = NumberField {
    key: config_keys::HOLD_SECS,
    label: "Hold (seconds, 0 = one-shot)",
    placeholder: "0",
    default: StoredNumber::Float(0.0),
    bounds: ValueBounds {
        min: Some(0),
        max: Some(PARAM_HOLD_MAX_SECS),
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&PARAM_ID, &VALUE, &HOLD_SECS]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, f64, f64), ConfigProblem> {
    Ok((
        PARAM_ID.read(config, args)?,
        VALUE.read(config, args)?,
        HOLD_SECS.read(config, args)?,
    ))
}

pub(crate) struct ParamSetRunner {
    sink: Arc<dyn VTubeSink>,
    holds: Arc<HoldRegistry>,
}

impl ParamSetRunner {
    pub(crate) fn new(sink: Arc<dyn VTubeSink>, holds: Arc<HoldRegistry>) -> Self {
        Self { sink, holds }
    }

    fn start_hold(&self, param_id: String, value: f64, hold_secs: f64) {
        let sink = Arc::clone(&self.sink);
        let resend_id = param_id.clone();
        let ticks = (hold_secs / PARAM_HOLD_RESEND_INTERVAL.as_secs_f64()).ceil() as u32;
        let handle = tokio::spawn(async move {
            for _ in 0..ticks {
                tokio::time::sleep(PARAM_HOLD_RESEND_INTERVAL).await;
                if sink.set_param(&resend_id, value).await.is_err() {
                    break;
                }
            }
        });
        self.holds.insert(param_id, handle);
    }
}

impl StepCatalogEntry for ParamSetRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Set Parameter"
    }
    fn summary(&self) -> &str {
        "Injects a value into a VTube Studio parameter, optionally held for a duration."
    }
    fn search_text(&self) -> &str {
        "vtube parameter inject set value hold face tracking vts"
    }
    fn icon_name(&self) -> &str {
        "sliders"
    }
}

#[async_trait]
impl SubActionRunner for ParamSetRunner {
    fn id(&self) -> &str {
        sub_action_ids::PARAM_SET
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
        let (param_id, value, hold_secs) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        self.holds.abort(&param_id);
        let result = self.sink.set_param(&param_id, value).await;
        if result.is_ok() && hold_secs > 0.0 {
            self.start_hold(param_id, value, hold_secs);
        }
        (timer.finish(step_failure::outcome(&result)), None)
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

    const LONG_AFTER: Duration = Duration::from_secs(60);

    fn runner_with_log() -> (ParamSetRunner, Arc<MockSink>) {
        let log = Arc::new(MockSink::new());
        let runner = ParamSetRunner::new(
            Arc::clone(&log) as Arc<dyn VTubeSink>,
            Arc::new(HoldRegistry::new()),
        );
        (runner, log)
    }

    fn config(param_id: &str, value: f64, hold_secs: Option<Variant>) -> SubActionConfig {
        let mut config = BTreeMap::from([
            ("param_id".to_owned(), Variant::String(param_id.to_owned())),
            ("value".to_owned(), Variant::Float(value)),
        ]);
        if let Some(hold) = hold_secs {
            config.insert("hold_secs".to_owned(), hold);
        }
        config
    }

    async fn run(runner: &ParamSetRunner, config: &SubActionConfig) -> SubActionOutcome {
        let stack = ArgStack::new();
        runner.execute(config, &make_ctx(&stack)).await.0.outcome
    }

    fn values_after(log: &MockSink, start: usize) -> Vec<f64> {
        log.params_sent()[start..]
            .iter()
            .map(|(_, value)| *value)
            .collect()
    }

    #[tokio::test]
    async fn forwards_interpolated_param_id() {
        let (runner, log) = runner_with_log();
        let stack =
            ArgStack::new().set("pid".to_owned(), Variant::String("DynamicParam".to_owned()));

        runner
            .execute(&config("%pid%", 0.75, None), &make_ctx(&stack))
            .await;

        assert_eq!(log.params_sent(), vec![("DynamicParam".to_owned(), 0.75)]);
    }

    mod hold_secs {
        use super::*;

        #[rstest]
        #[case::zero(Variant::Float(0.0))]
        #[case::cap(Variant::Int(600))]
        fn accepts_declared_bound(#[case] hold: Variant) {
            let (runner, _) = runner_with_log();
            let result = runner.validate_config(&config("P", 1.0, Some(hold)));
            assert!(result.is_ok(), "{result:?}");
        }

        #[rstest]
        #[case::below_zero(Variant::Float(-0.001))]
        #[case::above_cap(Variant::Float(600.001))]
        fn rejects_value_past_bound_on_own_key(#[case] hold: Variant) {
            let (runner, _) = runner_with_log();
            let field = runner
                .validate_config(&config("P", 1.0, Some(hold)))
                .err()
                .and_then(|error| error.into_config_problem().field);
            assert_eq!(field.as_deref(), Some("hold_secs"));
        }

        #[rstest]
        #[case::below_zero(Variant::Float(-0.001))]
        #[case::above_cap(Variant::Float(600.001))]
        #[tokio::test]
        async fn fails_run_past_bound_without_sending(#[case] hold: Variant) {
            let (runner, log) = runner_with_log();

            let outcome = run(&runner, &config("P", 0.5, Some(hold))).await;

            assert!(
                matches!(&outcome, SubActionOutcome::Failed(reason)
                    if rejected_field(reason) == Some("hold_secs")),
                "{outcome:?}",
            );
            assert!(log.params_sent().is_empty());
        }

        #[tokio::test]
        async fn fails_without_sending_when_template_is_not_number() {
            let (runner, log) = runner_with_log();
            let stack = ArgStack::new().set("hold".to_owned(), Variant::String("soon".to_owned()));
            let config = config("P", 1.0, Some(Variant::String("%hold%".to_owned())));

            let (tel, _) = runner.execute(&config, &make_ctx(&stack)).await;

            assert!(
                matches!(tel.outcome, SubActionOutcome::Failed(_)),
                "{:?}",
                tel.outcome
            );
            assert!(log.params_sent().is_empty());
        }
    }

    mod hold {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn resends_every_interval_until_duration_covered() {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 0.5, Some(Variant::Float(1.0)))).await;

            let mut observed = Vec::new();
            let mut elapsed = Duration::ZERO;
            for at in [399, 401, 1199, 1201, 60_000].map(Duration::from_millis) {
                tokio::time::sleep(at - elapsed).await;
                elapsed = at;
                observed.push(log.sends_to_param("P"));
            }

            assert_eq!(observed, vec![1, 2, 3, 4, 4]);
        }

        #[rstest]
        #[case::absent(None)]
        #[case::zero_float(Some(Variant::Float(0.0)))]
        #[case::zero_int(Some(Variant::Int(0)))]
        #[tokio::test(start_paused = true)]
        async fn sends_once_without_duration(#[case] hold: Option<Variant>) {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 0.5, hold)).await;

            tokio::time::sleep(LONG_AFTER).await;

            assert_eq!(log.sends_to_param("P"), 1);
        }

        #[tokio::test(start_paused = true)]
        async fn resends_for_whole_cap() {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 0.5, Some(Variant::Float(600.0)))).await;

            tokio::time::sleep(Duration::from_secs(700)).await;

            assert_eq!(log.sends_to_param("P"), 1 + 600_000 / 400);
        }

        #[tokio::test(start_paused = true)]
        async fn new_hold_replaces_running_hold_on_same_parameter() {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 1.0, Some(Variant::Float(10.0)))).await;
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let before_replacement = log.params_sent().len();

            run(&runner, &config("P", 2.0, Some(Variant::Float(1.0)))).await;
            tokio::time::sleep(LONG_AFTER).await;

            assert_eq!(values_after(&log, before_replacement), vec![2.0; 4]);
        }

        #[tokio::test(start_paused = true)]
        async fn one_shot_set_ends_hold() {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 1.0, Some(Variant::Float(10.0)))).await;
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let before_one_shot = log.params_sent().len();

            run(&runner, &config("P", 0.0, Some(Variant::Float(0.0)))).await;
            tokio::time::sleep(LONG_AFTER).await;

            assert_eq!(values_after(&log, before_one_shot), vec![0.0]);
        }

        #[tokio::test(start_paused = true)]
        async fn failed_set_ends_hold() {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 1.0, Some(Variant::Float(10.0)))).await;
            tokio::time::sleep(Duration::from_millis(1000)).await;
            log.reject_value(2.0);
            let before_failed_set = log.params_sent().len();

            run(&runner, &config("P", 2.0, None)).await;
            tokio::time::sleep(LONG_AFTER).await;

            assert_eq!(values_after(&log, before_failed_set), vec![2.0]);
        }

        #[tokio::test(start_paused = true)]
        async fn runs_per_parameter() {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 1.0, Some(Variant::Float(1.0)))).await;
            run(&runner, &config("Q", 2.0, Some(Variant::Float(1.0)))).await;

            tokio::time::sleep(LONG_AFTER).await;

            assert_eq!((log.sends_to_param("P"), log.sends_to_param("Q")), (4, 4));
        }

        #[tokio::test(start_paused = true)]
        async fn stops_at_first_failed_resend() {
            let (runner, log) = runner_with_log();
            run(&runner, &config("P", 1.0, Some(Variant::Float(10.0)))).await;
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let before_disconnect = log.sends_to_param("P");

            log.fail_from_now();
            tokio::time::sleep(LONG_AFTER).await;

            assert_eq!(log.sends_to_param("P"), before_disconnect + 1);
        }

        mod failed_first_send {
            use super::*;

            #[tokio::test(start_paused = true)]
            async fn fails_step() {
                let (runner, log) = runner_with_log();
                log.fail_from_now();

                let outcome = run(&runner, &config("P", 1.0, Some(Variant::Float(10.0)))).await;

                assert!(
                    matches!(outcome, SubActionOutcome::Failed(_)),
                    "{outcome:?}"
                );
            }

            #[tokio::test(start_paused = true)]
            async fn starts_no_hold() {
                let (runner, log) = runner_with_log();
                log.fail_from_now();

                run(&runner, &config("P", 1.0, Some(Variant::Float(10.0)))).await;
                tokio::time::sleep(LONG_AFTER).await;

                assert_eq!(log.sends_to_param("P"), 1);
            }
        }
    }
}
