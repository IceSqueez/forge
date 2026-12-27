use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    BoundedTextField, ConfigProblem, ConfigSpec, DurationBounds, DurationField, RunContext,
    SeparatedListField, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextEditor, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const MAX_TITLE_CHARS: i64 = 45;
const MIN_OUTCOMES: i64 = 2;
const MAX_OUTCOMES: i64 = 10;
const MAX_OUTCOME_TITLE_CHARS: i64 = 25;
const DEFAULT_WINDOW_SECS: i64 = 120;
const MIN_WINDOW_SECS: i64 = 30;
const MAX_WINDOW_SECS: i64 = 1800;

const TITLE: BoundedTextField = BoundedTextField {
    key: config_keys::TITLE,
    label: "Question",
    editor: TextEditor::Line {
        placeholder: "Will I win this game?",
    },
    default: "",
    required: true,
    length: ValueBounds {
        min: None,
        max: Some(MAX_TITLE_CHARS),
    },
};

const OUTCOMES: SeparatedListField = SeparatedListField {
    key: config_keys::OUTCOMES,
    label: "Outcomes (one per line or comma-separated, 2-10)",
    default: "",
    count: ValueBounds {
        min: Some(MIN_OUTCOMES),
        max: Some(MAX_OUTCOMES),
    },
    item_length: ValueBounds {
        min: None,
        max: Some(MAX_OUTCOME_TITLE_CHARS),
    },
};

pub(crate) const PREDICTION_WINDOW: DurationField = DurationField {
    key: config_keys::PREDICTION_WINDOW_SECONDS,
    label: "Prediction Window",
    default: DEFAULT_WINDOW_SECS,
    bounds: DurationBounds::in_seconds(MIN_WINDOW_SECS, MAX_WINDOW_SECS),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TITLE, &OUTCOMES, &PREDICTION_WINDOW]);

struct ResolvedConfig {
    title: String,
    outcomes: Vec<String>,
    prediction_window_seconds: u64,
}

impl ResolvedConfig {
    fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        Ok(Self {
            title: TITLE.read(config, args)?,
            outcomes: OUTCOMES.read(config, args)?,
            prediction_window_seconds: PREDICTION_WINDOW.read(config, args)?.as_secs(),
        })
    }
}

pub(crate) struct StartPredictionRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl StartPredictionRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn start(&self, cfg: &ResolvedConfig) -> Result<String, SubActionOutcome> {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => {
                return Err(step_failure::failed(&e));
            }
        };
        let outcomes: Vec<serde_json::Value> = cfg
            .outcomes
            .iter()
            .map(|o| serde_json::json!({ "title": o }))
            .collect();
        let mut body = serde_json::Map::new();
        body.insert("title".to_owned(), cfg.title.clone().into());
        body.insert("outcomes".to_owned(), outcomes.into());
        body.insert(
            "prediction_window".to_owned(),
            cfg.prediction_window_seconds.into(),
        );
        let request = HelixRequest::new(HelixMethod::Post, "/helix/predictions")
            .query("broadcaster_id", user_id)
            .body(serde_json::Value::Object(body));
        let resp = self
            .transport
            .execute(request)
            .await
            .map_err(|e| step_failure::failed(&e))?;
        resp["data"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|r| r["id"].as_str())
            .map(|s| s.to_owned())
            .ok_or_else(|| SubActionOutcome::Failed(messages::empty_response().into()))
    }
}

impl StepCatalogEntry for StartPredictionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::PollsPredictions
    }
    fn label(&self) -> &str {
        "Start Prediction"
    }
    fn summary(&self) -> &str {
        "Creates a new Twitch prediction. Outputs prediction.id for chaining."
    }
    fn search_text(&self) -> &str {
        "twitch prediction vote blue orange start create"
    }
    fn icon_name(&self) -> &str {
        "chart-pie"
    }
}

#[async_trait]
impl SubActionRunner for StartPredictionRunner {
    fn id(&self) -> &str {
        sub_action_ids::PREDICTION_START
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
        let resolved = match ResolvedConfig::read(config, ctx.arg_stack) {
            Ok(resolved) => resolved,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        match self.start(&resolved).await {
            Ok(prediction_id) => {
                let output_stack = ctx
                    .arg_stack
                    .clone()
                    .set("prediction.id".to_owned(), Variant::String(prediction_id));
                (timer.success(), Some(output_stack))
            }
            Err(outcome) => (timer.finish(outcome), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn prediction_payload() -> serde_json::Value {
        serde_json::json!({ "data": [{ "id": "pred-xyz", "title": "ignored" }] })
    }

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, StartPredictionRunner) {
        crate::test_support::runner_with(vec![response], StartPredictionRunner::new)
    }

    fn full_cfg() -> SubActionConfig {
        BTreeMap::from([
            (
                "title".to_owned(),
                Variant::String("Will I win?".to_owned()),
            ),
            ("outcomes".to_owned(), Variant::String("Yes\nNo".to_owned())),
            ("prediction_window_seconds".to_owned(), Variant::Int(120)),
        ])
    }

    fn with(edits: &[(&str, Variant)]) -> SubActionConfig {
        let mut config = full_cfg();
        for (key, value) in edits {
            config.insert((*key).to_owned(), value.clone());
        }
        config
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    async fn body_with_args(config: SubActionConfig, stack: ArgStack) -> serde_json::Value {
        let (transport, runner) = runner_with(Ok(prediction_payload()));
        let (telemetry, _) = runner.execute(&config, &make_ctx(&stack)).await;
        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        transport.request(0).body.unwrap()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_prediction_for_self_broadcaster() {
            let (transport, runner) = runner_with(Ok(prediction_payload()));

            runner
                .execute(&full_cfg(), &make_ctx(&ArgStack::new()))
                .await;

            let request = transport.request(0);
            assert_eq!(
                (
                    request.method,
                    request.path,
                    request.query,
                    request.body.unwrap().get("broadcaster_id").cloned()
                ),
                (
                    HelixMethod::Post,
                    "/helix/predictions",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    None
                )
            );
        }

        #[tokio::test]
        async fn pushes_prediction_id() {
            let (_transport, runner) = runner_with(Ok(prediction_payload()));

            let (_, output) = runner
                .execute(&full_cfg(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                output.unwrap().get("prediction.id"),
                Some(&text("pred-xyz"))
            );
        }

        #[tokio::test]
        async fn interpolates_title_with_outcomes() {
            let stack = ArgStack::new()
                .set("q".to_owned(), text("Clutch?"))
                .set("a".to_owned(), text("Win"));

            let body = body_with_args(
                with(&[("title", text("%q%")), ("outcomes", text("%a%\nLose"))]),
                stack,
            )
            .await;

            assert_eq!(
                (body.get("title"), body.get("outcomes")),
                (
                    Some(&serde_json::json!("Clutch?")),
                    Some(&serde_json::json!([{ "title": "Win" }, { "title": "Lose" }]))
                )
            );
        }
    }

    mod body {
        use super::*;

        #[tokio::test]
        async fn wraps_outcomes_as_title_objects() {
            let body = body_with_args(full_cfg(), ArgStack::new()).await;

            assert_eq!(
                body.get("outcomes"),
                Some(&serde_json::json!([{ "title": "Yes" }, { "title": "No" }]))
            );
        }

        #[tokio::test]
        async fn sends_window_as_integer_seconds() {
            let body = body_with_args(
                with(&[("prediction_window_seconds", Variant::Int(300))]),
                ArgStack::new(),
            )
            .await;

            assert_eq!(
                (
                    body.get("prediction_window"),
                    body.get("prediction_window_seconds")
                ),
                (Some(&serde_json::json!(300)), None)
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::full_config(full_cfg(), true)]
        #[case::empty_title(with(&[("title", text(""))]), false)]
        #[case::title_at_limit(with(&[("title", Variant::String("x".repeat(MAX_TITLE_CHARS as usize)))]), true)]
        #[case::title_over_limit(with(&[("title", Variant::String("x".repeat(MAX_TITLE_CHARS as usize + 1)))]), false)]
        #[case::too_few_outcomes(with(&[("outcomes", text("Only"))]), false)]
        #[case::too_many_outcomes(with(&[("outcomes", text("a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk"))]), false)]
        #[case::outcome_over_limit(
            with(&[("outcomes", Variant::String(format!("{}\nNo", "y".repeat(MAX_OUTCOME_TITLE_CHARS as usize + 1))))]),
            false
        )]
        #[case::window_below_minimum(with(&[("prediction_window_seconds", Variant::Int(MIN_WINDOW_SECS - 1))]), false)]
        #[case::window_at_minimum(with(&[("prediction_window_seconds", Variant::Int(MIN_WINDOW_SECS))]), true)]
        #[case::window_at_maximum(with(&[("prediction_window_seconds", Variant::Int(MAX_WINDOW_SECS))]), true)]
        #[case::window_above_maximum(with(&[("prediction_window_seconds", Variant::Int(MAX_WINDOW_SECS + 1))]), false)]
        fn accepts_config(#[case] stored: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&stored).is_ok(), accepted);
        }
    }
}
