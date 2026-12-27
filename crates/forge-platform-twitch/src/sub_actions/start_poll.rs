use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    BoundedTextField, ConfigProblem, ConfigSpec, DurationBounds, DurationField, IntegerEditor,
    IntegerField, RunContext, SeparatedListField, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, ToggleField, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const MAX_TITLE_CHARS: i64 = 60;
const MIN_CHOICES: i64 = 2;
const MAX_CHOICES: i64 = 5;
const MAX_CHOICE_CHARS: i64 = 25;
const DEFAULT_DURATION_SECS: i64 = 60;
const MIN_DURATION_SECS: i64 = 15;
const MAX_DURATION_SECS: i64 = 1800;
const DEFAULT_POINTS_PER_VOTE: i64 = 0;
const MAX_POINTS_PER_VOTE: i64 = 1_000_000;

const TITLE: BoundedTextField = BoundedTextField {
    key: config_keys::TITLE,
    label: "Question",
    editor: TextEditor::Line {
        placeholder: "What should we play next?",
    },
    default: "",
    required: true,
    length: ValueBounds {
        min: None,
        max: Some(MAX_TITLE_CHARS),
    },
};

const CHOICES: SeparatedListField = SeparatedListField {
    key: config_keys::CHOICES,
    label: "Choices (one per line or comma-separated, 2-5)",
    default: "",
    count: ValueBounds {
        min: Some(MIN_CHOICES),
        max: Some(MAX_CHOICES),
    },
    item_length: ValueBounds {
        min: None,
        max: Some(MAX_CHOICE_CHARS),
    },
};

pub(crate) const POLL_DURATION: DurationField = DurationField {
    key: config_keys::DURATION_SECONDS,
    label: "Duration",
    default: DEFAULT_DURATION_SECS,
    bounds: DurationBounds::in_seconds(MIN_DURATION_SECS, MAX_DURATION_SECS),
};

const CHANNEL_POINTS_VOTING: ToggleField = ToggleField {
    key: config_keys::CHANNEL_POINTS_VOTING_ENABLED,
    label: "Enable Channel Points Voting",
    default: false,
};

const CHANNEL_POINTS_PER_VOTE: IntegerField = IntegerField {
    key: config_keys::CHANNEL_POINTS_PER_VOTE,
    label: "Channel Points Per Vote (0 = default; active only when voting enabled)",
    editor: IntegerEditor::Number,
    default: DEFAULT_POINTS_PER_VOTE,
    bounds: ValueBounds {
        min: Some(DEFAULT_POINTS_PER_VOTE),
        max: Some(MAX_POINTS_PER_VOTE),
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &TITLE,
    &CHOICES,
    &POLL_DURATION,
    &CHANNEL_POINTS_VOTING,
    &CHANNEL_POINTS_PER_VOTE,
]);

struct ResolvedConfig {
    title: String,
    choices: Vec<String>,
    duration_seconds: u64,
    channel_points_voting_enabled: bool,
    channel_points_per_vote: i64,
}

impl ResolvedConfig {
    fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        Ok(Self {
            title: TITLE.read(config, args)?,
            choices: CHOICES.read(config, args)?,
            duration_seconds: POLL_DURATION.read(config, args)?.as_secs(),
            channel_points_voting_enabled: CHANNEL_POINTS_VOTING.read(config, args)?,
            channel_points_per_vote: CHANNEL_POINTS_PER_VOTE.read(config, args)?,
        })
    }
}

pub(crate) struct StartPollRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl StartPollRunner {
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
        let choices: Vec<serde_json::Value> = cfg
            .choices
            .iter()
            .map(|c| serde_json::json!({ "title": c }))
            .collect();
        let mut body = serde_json::Map::new();
        body.insert("title".to_owned(), cfg.title.clone().into());
        body.insert("choices".to_owned(), choices.into());
        body.insert("duration".to_owned(), cfg.duration_seconds.into());
        if cfg.channel_points_voting_enabled {
            body.insert("channel_points_voting_enabled".to_owned(), true.into());
            if cfg.channel_points_per_vote > DEFAULT_POINTS_PER_VOTE {
                body.insert(
                    "channel_points_per_vote".to_owned(),
                    cfg.channel_points_per_vote.into(),
                );
            }
        }
        let request = HelixRequest::new(HelixMethod::Post, "/helix/polls")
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

impl StepCatalogEntry for StartPollRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::PollsPredictions
    }
    fn label(&self) -> &str {
        "Start Poll"
    }
    fn summary(&self) -> &str {
        "Creates a new Twitch poll. Outputs poll.id for chaining with End Poll."
    }
    fn search_text(&self) -> &str {
        "twitch poll vote create start channel points"
    }
    fn icon_name(&self) -> &str {
        "chart-bar"
    }
}

#[async_trait]
impl SubActionRunner for StartPollRunner {
    fn id(&self) -> &str {
        sub_action_ids::POLL_START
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
            Ok(poll_id) => {
                let output_stack = ctx
                    .arg_stack
                    .clone()
                    .set("poll.id".to_owned(), Variant::String(poll_id));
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

    fn poll_payload() -> serde_json::Value {
        serde_json::json!({ "data": [{ "id": "poll-xyz", "title": "ignored" }] })
    }

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, StartPollRunner) {
        crate::test_support::runner_with(vec![response], StartPollRunner::new)
    }

    fn full_cfg() -> SubActionConfig {
        BTreeMap::from([
            ("title".to_owned(), Variant::String("Best map?".to_owned())),
            (
                "choices".to_owned(),
                Variant::String("Dust\nNuke".to_owned()),
            ),
            ("duration_seconds".to_owned(), Variant::Int(120)),
            (
                "channel_points_voting_enabled".to_owned(),
                Variant::Bool(false),
            ),
            ("channel_points_per_vote".to_owned(), Variant::Int(0)),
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

    async fn body_for(config: SubActionConfig) -> serde_json::Value {
        body_with_args(config, ArgStack::new()).await
    }

    async fn body_with_args(config: SubActionConfig, stack: ArgStack) -> serde_json::Value {
        let (transport, runner) = runner_with(Ok(poll_payload()));
        let (telemetry, _) = runner.execute(&config, &make_ctx(&stack)).await;
        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        transport.request(0).body.unwrap()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_poll_for_self_broadcaster() {
            let (transport, runner) = runner_with(Ok(poll_payload()));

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
                    "/helix/polls",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    None
                )
            );
        }

        #[tokio::test]
        async fn pushes_poll_id() {
            let (_transport, runner) = runner_with(Ok(poll_payload()));

            let (_, output) = runner
                .execute(&full_cfg(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(output.unwrap().get("poll.id"), Some(&text("poll-xyz")));
        }

        #[tokio::test]
        async fn interpolates_title_with_choices() {
            let stack = ArgStack::new()
                .set("q".to_owned(), text("Pick one"))
                .set("a".to_owned(), text("Alpha"));

            let body = body_with_args(
                with(&[("title", text("%q%")), ("choices", text("%a%\nBeta"))]),
                stack,
            )
            .await;

            assert_eq!(
                (body.get("title"), body.get("choices")),
                (
                    Some(&serde_json::json!("Pick one")),
                    Some(&serde_json::json!([{ "title": "Alpha" }, { "title": "Beta" }]))
                )
            );
        }
    }

    mod body {
        use super::*;

        #[tokio::test]
        async fn wraps_choices_as_title_objects() {
            let body = body_for(full_cfg()).await;

            assert_eq!(
                body.get("choices"),
                Some(&serde_json::json!([{ "title": "Dust" }, { "title": "Nuke" }]))
            );
        }

        #[tokio::test]
        async fn omits_bits_voting() {
            let body = body_for(with(&[
                ("channel_points_voting_enabled", Variant::Bool(true)),
                ("channel_points_per_vote", Variant::Int(500)),
            ]))
            .await;

            assert_eq!(
                (body.get("bits_voting_enabled"), body.get("bits_per_vote")),
                (None, None)
            );
        }

        #[tokio::test]
        async fn sends_duration_as_integer_seconds() {
            let body = body_for(with(&[("duration_seconds", Variant::Int(300))])).await;

            assert_eq!(
                (body.get("duration"), body.get("duration_seconds")),
                (Some(&serde_json::json!(300)), None)
            );
        }

        #[rstest]
        #[case::disabled(false, 0, None, None)]
        #[case::enabled_with_points(true, 500, Some(true), Some(500))]
        #[case::enabled_without_points(true, 0, Some(true), None)]
        #[tokio::test]
        async fn sends_channel_points_voting(
            #[case] enabled: bool,
            #[case] points: i64,
            #[case] expected_enabled: Option<bool>,
            #[case] expected_points: Option<i64>,
        ) {
            let body = body_for(with(&[
                ("channel_points_voting_enabled", Variant::Bool(enabled)),
                ("channel_points_per_vote", Variant::Int(points)),
            ]))
            .await;

            let enabled_flag = body
                .get("channel_points_voting_enabled")
                .and_then(serde_json::Value::as_bool)
                .filter(|on| *on);
            assert_eq!(
                (
                    enabled_flag,
                    body.get("channel_points_per_vote")
                        .and_then(serde_json::Value::as_i64)
                ),
                (expected_enabled, expected_points)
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
        #[case::too_few_choices(with(&[("choices", text("Only"))]), false)]
        #[case::too_many_choices(with(&[("choices", text("a\nb\nc\nd\ne\nf"))]), false)]
        #[case::choice_over_limit(
            with(&[("choices", Variant::String(format!("{}\nOk", "y".repeat(MAX_CHOICE_CHARS as usize + 1))))]),
            false
        )]
        #[case::duration_below_minimum(with(&[("duration_seconds", Variant::Int(MIN_DURATION_SECS - 1))]), false)]
        #[case::duration_above_maximum(with(&[("duration_seconds", Variant::Int(MAX_DURATION_SECS + 1))]), false)]
        #[case::no_points_per_vote(with(&[("channel_points_per_vote", Variant::Int(0))]), true)]
        #[case::negative_points_per_vote(with(&[("channel_points_per_vote", Variant::Int(-1))]), false)]
        #[case::points_per_vote_at_maximum(with(&[("channel_points_per_vote", Variant::Int(MAX_POINTS_PER_VOTE))]), true)]
        #[case::points_per_vote_above_maximum(with(&[("channel_points_per_vote", Variant::Int(MAX_POINTS_PER_VOTE + 1))]), false)]
        fn accepts_config(#[case] stored: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&stored).is_ok(), accepted);
        }
    }
}
