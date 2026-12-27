use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    BoundedTextField, ConfigProblem, ConfigSpec, DurationBounds, DurationField, IntegerEditor,
    IntegerField, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextEditor, ToggleField, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};

use super::fields::HexColorField;
use crate::account::identity::SelfIdentity;
use crate::custom_rewards::{
    MAX_PROMPT_CHARS, MAX_TITLE_CHARS, MIN_COST, RewardBody, create_request,
};
use crate::helix::HelixTransport;
use crate::helix_envelope::first_row;
use crate::step_failure;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const UNLIMITED: i64 = 0;

const TITLE: BoundedTextField = BoundedTextField {
    key: config_keys::TITLE,
    label: "Title",
    editor: TextEditor::Line {
        placeholder: "My Reward",
    },
    default: "",
    required: true,
    length: ValueBounds {
        min: None,
        max: Some(MAX_TITLE_CHARS as i64),
    },
};

const COST: IntegerField = IntegerField {
    key: config_keys::COST,
    label: "Cost (points)",
    editor: IntegerEditor::Number,
    default: MIN_COST,
    bounds: ValueBounds {
        min: Some(MIN_COST),
        max: None,
    },
};

const PROMPT: BoundedTextField = BoundedTextField {
    key: config_keys::PROMPT,
    label: "Prompt (optional)",
    editor: TextEditor::Line {
        placeholder: "Enter your message",
    },
    default: "",
    required: false,
    length: ValueBounds {
        min: None,
        max: Some(MAX_PROMPT_CHARS as i64),
    },
};

const IS_ENABLED: ToggleField = ToggleField {
    key: config_keys::IS_ENABLED,
    label: "Enabled",
    default: true,
};

const REQUIRES_USER_INPUT: ToggleField = ToggleField {
    key: config_keys::REQUIRES_USER_INPUT,
    label: "Require User Input",
    default: false,
};

const SKIP_REQUEST_QUEUE: ToggleField = ToggleField {
    key: config_keys::SKIP_REQUEST_QUEUE,
    label: "Skip Redemption Queue",
    default: false,
};

const MAX_PER_STREAM: IntegerField = IntegerField {
    key: config_keys::MAX_PER_STREAM,
    label: "Max Per Stream (0 = unlimited)",
    editor: IntegerEditor::Number,
    default: UNLIMITED,
    bounds: ValueBounds {
        min: Some(UNLIMITED),
        max: None,
    },
};

const MAX_PER_USER_PER_STREAM: IntegerField = IntegerField {
    key: config_keys::MAX_PER_USER_PER_STREAM,
    label: "Max Per User Per Stream (0 = unlimited)",
    ..MAX_PER_STREAM
};

const GLOBAL_COOLDOWN: DurationField = DurationField {
    key: config_keys::GLOBAL_COOLDOWN_SECONDS,
    label: "Global Cooldown (0 = disabled)",
    default: UNLIMITED,
    bounds: DurationBounds::in_seconds(UNLIMITED, i64::MAX),
};

const BACKGROUND_COLOR: HexColorField = HexColorField {
    key: config_keys::BACKGROUND_COLOR_HEX,
    label: "Background Color (#RRGGBB or empty)",
    placeholder: "#9147FF",
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &TITLE,
    &COST,
    &PROMPT,
    &IS_ENABLED,
    &REQUIRES_USER_INPUT,
    &SKIP_REQUEST_QUEUE,
    &MAX_PER_STREAM,
    &MAX_PER_USER_PER_STREAM,
    &GLOBAL_COOLDOWN,
    &BACKGROUND_COLOR,
]);

struct ResolvedConfig {
    title: String,
    cost: i64,
    prompt: String,
    is_enabled: bool,
    is_user_input_required: bool,
    should_redemptions_skip_request_queue: bool,
    max_per_stream: i64,
    max_per_user_per_stream: i64,
    global_cooldown_seconds: u64,
    background_color_hex: String,
}

impl ResolvedConfig {
    fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        Ok(Self {
            title: TITLE.read(config, args)?,
            cost: COST.read(config, args)?,
            prompt: PROMPT.read(config, args)?,
            is_enabled: IS_ENABLED.read(config, args)?,
            is_user_input_required: REQUIRES_USER_INPUT.read(config, args)?,
            should_redemptions_skip_request_queue: SKIP_REQUEST_QUEUE.read(config, args)?,
            max_per_stream: MAX_PER_STREAM.read(config, args)?,
            max_per_user_per_stream: MAX_PER_USER_PER_STREAM.read(config, args)?,
            global_cooldown_seconds: GLOBAL_COOLDOWN.read(config, args)?.as_secs(),
            background_color_hex: BACKGROUND_COLOR.read(config, args)?,
        })
    }

    fn body(&self) -> RewardBody {
        let mut body = RewardBody::new()
            .title(self.title.clone())
            .cost(self.cost)
            .enabled(self.is_enabled)
            .user_input_required(self.is_user_input_required)
            .skip_request_queue(self.should_redemptions_skip_request_queue);
        if !self.prompt.is_empty() {
            body = body.prompt(self.prompt.clone());
        }
        if !self.background_color_hex.is_empty() {
            body = body.background_color(self.background_color_hex.clone());
        }
        body.max_per_stream(self.max_per_stream)
            .max_per_user_per_stream(self.max_per_user_per_stream)
            .global_cooldown_seconds(self.global_cooldown_seconds.cast_signed())
    }
}

pub(crate) struct CreateRewardRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl CreateRewardRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn create(&self, cfg: &ResolvedConfig) -> Result<String, SubActionOutcome> {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => {
                return Err(step_failure::failed(&e));
            }
        };
        let request = create_request(user_id, cfg.body());
        let resp = self
            .transport
            .execute(request)
            .await
            .map_err(|e| step_failure::failed(&e))?;
        first_row(&resp)
            .and_then(|r| r["id"].as_str())
            .map(|s| s.to_owned())
            .ok_or_else(|| SubActionOutcome::Failed(messages::empty_response().into()))
    }
}

impl StepCatalogEntry for CreateRewardRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Create Channel Point Reward"
    }
    fn summary(&self) -> &str {
        "Creates a new custom channel point reward on the broadcaster's channel."
    }
    fn search_text(&self) -> &str {
        "twitch channel points custom reward create redemption"
    }
    fn icon_name(&self) -> &str {
        "star"
    }
}

#[async_trait]
impl SubActionRunner for CreateRewardRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_POINTS_CREATE_REWARD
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
        match self.create(&resolved).await {
            Ok(reward_id) => {
                let output_stack = ctx
                    .arg_stack
                    .clone()
                    .set("reward.id".to_owned(), Variant::String(reward_id));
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
    use crate::helix::HelixMethod;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn reward_payload() -> serde_json::Value {
        serde_json::json!({
            "data": [{ "id": "reward-abc", "title": "ignored" }]
        })
    }

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, CreateRewardRunner) {
        crate::test_support::runner_with(vec![response], CreateRewardRunner::new)
    }

    fn full_cfg() -> SubActionConfig {
        BTreeMap::from([
            ("title".to_owned(), Variant::String("My Reward".to_owned())),
            ("cost".to_owned(), Variant::Int(500)),
            ("prompt".to_owned(), Variant::String(String::new())),
            ("is_enabled".to_owned(), Variant::Bool(true)),
            ("requires_user_input".to_owned(), Variant::Bool(false)),
            (
                "should_redemptions_skip_request_queue".to_owned(),
                Variant::Bool(false),
            ),
            ("max_per_stream".to_owned(), Variant::Int(0)),
            ("max_per_user_per_stream".to_owned(), Variant::Int(0)),
            ("global_cooldown_seconds".to_owned(), Variant::Int(0)),
            (
                "background_color_hex".to_owned(),
                Variant::String(String::new()),
            ),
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
        let (transport, runner) = runner_with(Ok(reward_payload()));
        let (telemetry, _) = runner.execute(&config, &make_ctx(&ArgStack::new())).await;
        assert_eq!(telemetry.outcome, SubActionOutcome::Success);
        transport.request(0).body.unwrap()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_reward_for_self_broadcaster() {
            let (transport, runner) = runner_with(Ok(reward_payload()));

            runner
                .execute(&full_cfg(), &make_ctx(&ArgStack::new()))
                .await;

            let request = transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query),
                (
                    HelixMethod::Post,
                    "/helix/channel_points/custom_rewards",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())]
                )
            );
        }

        #[tokio::test]
        async fn pushes_reward_id() {
            let (_transport, runner) = runner_with(Ok(reward_payload()));

            let (_, output) = runner
                .execute(&full_cfg(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(output.unwrap().get("reward.id"), Some(&text("reward-abc")));
        }

        #[tokio::test]
        async fn reads_cost_template_as_number() {
            let (transport, runner) = runner_with(Ok(reward_payload()));
            let stack = ArgStack::new().set("pts".to_owned(), text("750"));

            let (telemetry, _) = runner
                .execute(&with(&[("cost", text("%pts%"))]), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert_eq!(
                transport.request(0).body.unwrap()["cost"],
                serde_json::json!(750)
            );
        }

        #[tokio::test]
        async fn fails_without_request_when_interpolated_title_over_limit() {
            let (transport, runner) = runner_with(Ok(reward_payload()));
            let stack = ArgStack::new().set("name".to_owned(), Variant::String("n".repeat(40)));

            let (telemetry, _) = runner
                .execute(&with(&[("title", text("Prize %name%"))]), &make_ctx(&stack))
                .await;

            assert!(
                matches!(&telemetry.outcome, SubActionOutcome::Failed(msg) if crate::test_support::rejected_field(msg) == Some("title")),
                "{:?}",
                telemetry.outcome
            );
            assert_eq!(transport.call_count(), 0);
        }
    }

    mod body {
        use super::*;

        #[tokio::test]
        async fn omits_is_paused() {
            let body = body_for(full_cfg()).await;

            assert!(body.get("is_paused").is_none(), "{body}");
        }

        #[tokio::test]
        async fn uses_wire_key_names() {
            let body = body_for(with(&[
                ("requires_user_input", Variant::Bool(true)),
                ("prompt", text("ask")),
                ("background_color_hex", text("#9147FF")),
            ]))
            .await;

            assert_eq!(
                (
                    body.get("is_user_input_required").is_some(),
                    body.get("requires_user_input").is_some(),
                    body.get("background_color").is_some(),
                    body.get("background_color_hex").is_some()
                ),
                (true, false, true, false)
            );
        }

        #[tokio::test]
        async fn carries_configured_title_cost_with_skip_queue_flag() {
            let body = body_for(with(&[(
                "should_redemptions_skip_request_queue",
                Variant::Bool(true),
            )]))
            .await;

            assert_eq!(
                (
                    body.get("title"),
                    body.get("cost"),
                    body.get("should_redemptions_skip_request_queue")
                ),
                (
                    Some(&serde_json::json!("My Reward")),
                    Some(&serde_json::json!(500)),
                    Some(&serde_json::json!(true))
                )
            );
        }

        #[rstest]
        #[case::required_with_text(true, "answer me", Some("answer me"))]
        #[case::required_without_text(true, "", None)]
        #[case::optional_with_text(false, "answer me", Some("answer me"))]
        #[case::optional_without_text(false, "", None)]
        #[tokio::test]
        async fn sends_prompt_only_when_non_empty(
            #[case] requires_input: bool,
            #[case] prompt: &str,
            #[case] expected: Option<&str>,
        ) {
            let body = body_for(with(&[
                ("requires_user_input", Variant::Bool(requires_input)),
                ("prompt", text(prompt)),
            ]))
            .await;

            assert_eq!(
                body.get("prompt"),
                expected.map(|p| serde_json::json!(p)).as_ref()
            );
        }

        #[rstest]
        #[case::set("#9147FF", Some("#9147FF"))]
        #[case::empty("", None)]
        #[tokio::test]
        async fn sends_background_color_only_when_non_empty(
            #[case] hex: &str,
            #[case] expected: Option<&str>,
        ) {
            let body = body_for(with(&[("background_color_hex", text(hex))])).await;

            assert_eq!(
                body.get("background_color"),
                expected.map(|c| serde_json::json!(c)).as_ref()
            );
        }

        #[rstest]
        #[case::max_per_stream("max_per_stream", "is_max_per_stream_enabled")]
        #[case::max_per_user("max_per_user_per_stream", "is_max_per_user_per_stream_enabled")]
        #[case::cooldown("global_cooldown_seconds", "is_global_cooldown_enabled")]
        #[tokio::test]
        async fn sends_configured_limit_with_its_switch(
            #[case] key: &str,
            #[case] switch_key: &str,
        ) {
            let body = body_for(with(&[(key, Variant::Int(7))])).await;

            assert_eq!(
                (body.get(switch_key), body.get(key)),
                (Some(&serde_json::json!(true)), Some(&serde_json::json!(7)))
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::full_config(full_cfg(), true)]
        #[case::empty_title(with(&[("title", text(""))]), false)]
        #[case::title_at_limit(with(&[("title", Variant::String("t".repeat(MAX_TITLE_CHARS)))]), true)]
        #[case::title_over_limit(with(&[("title", Variant::String("t".repeat(MAX_TITLE_CHARS + 1)))]), false)]
        #[case::cost_below_minimum(with(&[("cost", Variant::Int(MIN_COST - 1))]), false)]
        #[case::cost_at_minimum(with(&[("cost", Variant::Int(MIN_COST))]), true)]
        #[case::max_per_stream_unlimited(with(&[("max_per_stream", Variant::Int(0))]), true)]
        #[case::negative_max_per_stream(with(&[("max_per_stream", Variant::Int(-1))]), false)]
        #[case::negative_max_per_user(with(&[("max_per_user_per_stream", Variant::Int(-1))]), false)]
        #[case::negative_cooldown(with(&[("global_cooldown_seconds", Variant::Int(-1))]), false)]
        #[case::prompt_at_limit(with(&[("prompt", Variant::String("p".repeat(MAX_PROMPT_CHARS)))]), true)]
        #[case::prompt_over_limit(with(&[("prompt", Variant::String("p".repeat(MAX_PROMPT_CHARS + 1)))]), false)]
        #[case::empty_color(with(&[("background_color_hex", text(""))]), true)]
        #[case::malformed_color(with(&[("background_color_hex", text("#9147FZ"))]), false)]
        fn accepts_config(#[case] config: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&config).is_ok(), accepted);
        }
    }
}
