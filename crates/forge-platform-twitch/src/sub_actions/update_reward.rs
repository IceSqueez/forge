use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    BoundedTextField, ChoiceField, ConfigProblem, ConfigSpec, DurationBounds, DurationField,
    IntegerEditor, IntegerField, OptionalField, OptionalSwitch, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TextEditor, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::{HexColorField, ModeToggle, mode_toggle};
use super::reward_toggle::REWARD_ID;
use crate::account::identity::SelfIdentity;
use crate::custom_rewards::{
    MAX_PROMPT_CHARS, MAX_TITLE_CHARS, MIN_COST, RewardBody, update_request,
};
use crate::helix::HelixTransport;
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const MIN_TITLE_CHARS: i64 = 1;
const UNLIMITED: i64 = 0;

const TITLE: OptionalField<BoundedTextField> = OptionalField::shared(BoundedTextField {
    key: config_keys::TITLE,
    label: "Title",
    editor: TextEditor::Line {
        placeholder: "My Reward",
    },
    default: "",
    required: true,
    length: ValueBounds {
        min: Some(MIN_TITLE_CHARS),
        max: Some(MAX_TITLE_CHARS as i64),
    },
});

const COST: OptionalField<IntegerField> = OptionalField::shared(IntegerField {
    key: config_keys::COST,
    label: "Cost (points)",
    editor: IntegerEditor::Number,
    default: MIN_COST,
    bounds: ValueBounds {
        min: Some(MIN_COST),
        max: None,
    },
});

const PROMPT: OptionalField<BoundedTextField> = OptionalField::shared(BoundedTextField {
    key: config_keys::PROMPT,
    label: "Prompt",
    editor: TextEditor::Line {
        placeholder: "Enter your message",
    },
    default: "",
    required: false,
    length: ValueBounds {
        min: None,
        max: Some(MAX_PROMPT_CHARS as i64),
    },
});

const BACKGROUND_COLOR: OptionalField<HexColorField> = OptionalField {
    field: HexColorField {
        key: config_keys::BACKGROUND_COLOR_HEX,
        label: "Background Color (#RRGGBB)",
        placeholder: "#9147FF",
    },
    switch: OptionalSwitch::SharedKey {
        label: Some("Background Color"),
    },
};

const UNLIMITED_COUNT: IntegerField = IntegerField {
    key: config_keys::MAX_PER_STREAM,
    label: "Max Per Stream (0 = unlimited)",
    editor: IntegerEditor::Number,
    default: UNLIMITED,
    bounds: ValueBounds {
        min: Some(UNLIMITED),
        max: None,
    },
};

const MAX_PER_STREAM: OptionalField<IntegerField> = OptionalField {
    field: UNLIMITED_COUNT,
    switch: OptionalSwitch::SharedKey {
        label: Some("Max Per Stream"),
    },
};

const MAX_PER_USER_PER_STREAM: OptionalField<IntegerField> = OptionalField {
    field: IntegerField {
        key: config_keys::MAX_PER_USER_PER_STREAM,
        label: "Max Per User Per Stream (0 = unlimited)",
        ..UNLIMITED_COUNT
    },
    switch: OptionalSwitch::SharedKey {
        label: Some("Max Per User Per Stream"),
    },
};

const GLOBAL_COOLDOWN: OptionalField<DurationField> = OptionalField {
    field: DurationField {
        key: config_keys::GLOBAL_COOLDOWN_SECONDS,
        label: "Global Cooldown (0 = disabled)",
        default: UNLIMITED,
        bounds: DurationBounds::in_seconds(UNLIMITED, i64::MAX),
    },
    switch: OptionalSwitch::SharedKey {
        label: Some("Global Cooldown Seconds"),
    },
};

const IS_ENABLED: ChoiceField<ModeToggle> = mode_toggle(config_keys::IS_ENABLED, "Enabled");
const REQUIRES_USER_INPUT: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::REQUIRES_USER_INPUT, "Require User Input");
const SKIP_REQUEST_QUEUE: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::SKIP_REQUEST_QUEUE, "Skip Redemption Queue");
const IS_PAUSED: ChoiceField<ModeToggle> = mode_toggle(config_keys::IS_PAUSED, "Paused");

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &REWARD_ID,
    &TITLE,
    &COST,
    &PROMPT,
    &BACKGROUND_COLOR,
    &MAX_PER_STREAM,
    &MAX_PER_USER_PER_STREAM,
    &GLOBAL_COOLDOWN,
    &IS_ENABLED,
    &REQUIRES_USER_INPUT,
    &SKIP_REQUEST_QUEUE,
    &IS_PAUSED,
]);

struct RewardUpdate {
    reward_id: String,
    title: Option<String>,
    cost: Option<i64>,
    prompt: Option<String>,
    background_color_hex: Option<String>,
    max_per_stream: Option<i64>,
    max_per_user_per_stream: Option<i64>,
    global_cooldown_seconds: Option<u64>,
    is_enabled: ModeToggle,
    requires_user_input: ModeToggle,
    skip_request_queue: ModeToggle,
    is_paused: ModeToggle,
}

impl RewardUpdate {
    fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        Ok(Self {
            reward_id: REWARD_ID.read(config, args)?,
            title: TITLE.read(config, args)?,
            cost: COST.read(config, args)?,
            prompt: PROMPT.read(config, args)?,
            background_color_hex: BACKGROUND_COLOR.read(config, args)?,
            max_per_stream: MAX_PER_STREAM.read(config, args)?,
            max_per_user_per_stream: MAX_PER_USER_PER_STREAM.read(config, args)?,
            global_cooldown_seconds: GLOBAL_COOLDOWN
                .read(config, args)?
                .map(|cooldown| cooldown.as_secs()),
            is_enabled: IS_ENABLED.read(config, args)?,
            requires_user_input: REQUIRES_USER_INPUT.read(config, args)?,
            skip_request_queue: SKIP_REQUEST_QUEUE.read(config, args)?,
            is_paused: IS_PAUSED.read(config, args)?,
        })
    }

    fn body(self) -> RewardBody {
        let mut body = RewardBody::new();
        if let Some(title) = self.title {
            body = body.title(title);
        }
        if let Some(cost) = self.cost {
            body = body.cost(cost);
        }
        if let Some(prompt) = self.prompt {
            body = body.prompt(prompt);
        }
        if let Some(hex) = self.background_color_hex {
            body = body.background_color(hex);
        }
        if let Some(value) = self.max_per_stream {
            body = body.max_per_stream(value);
        }
        if let Some(value) = self.max_per_user_per_stream {
            body = body.max_per_user_per_stream(value);
        }
        if let Some(value) = self.global_cooldown_seconds {
            body = body.global_cooldown_seconds(value.cast_signed());
        }
        if let Some(on) = self.is_enabled.applied() {
            body = body.enabled(on);
        }
        if let Some(on) = self.requires_user_input.applied() {
            body = body.user_input_required(on);
        }
        if let Some(on) = self.skip_request_queue.applied() {
            body = body.skip_request_queue(on);
        }
        if let Some(on) = self.is_paused.applied() {
            body = body.paused(on);
        }
        body
    }
}

pub(crate) struct UpdateRewardRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl UpdateRewardRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn apply(&self, update: RewardUpdate) -> SubActionOutcome {
        let reward_id = update.reward_id.clone();
        let body = update.body();
        if body.is_empty() {
            return SubActionOutcome::Success;
        }
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = update_request(user_id, &reward_id, body);
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for UpdateRewardRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::ChannelPoints
    }
    fn label(&self) -> &str {
        "Update Channel Point Reward"
    }
    fn summary(&self) -> &str {
        "Updates selected fields of an existing custom channel point reward."
    }
    fn search_text(&self) -> &str {
        "twitch channel points custom reward update edit redemption pause cost"
    }
    fn icon_name(&self) -> &str {
        "star"
    }
}

#[async_trait]
impl SubActionRunner for UpdateRewardRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_POINTS_UPDATE_REWARD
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
        let update = match RewardUpdate::read(config, ctx.arg_stack) {
            Ok(update) => update,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(update).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::helix::HelixMethod;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, UpdateRewardRunner) {
        crate::test_support::runner_with(vec![response], UpdateRewardRunner::new)
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn cfg_with(edits: &[(&str, Variant)]) -> SubActionConfig {
        let mut c = BTreeMap::from([
            ("reward_id".to_owned(), text("abc")),
            ("title".to_owned(), text("Hi")),
        ]);
        for (k, v) in edits {
            c.insert((*k).to_owned(), v.clone());
        }
        c
    }

    async fn body_for(config: SubActionConfig) -> serde_json::Value {
        body_with_args(config, ArgStack::new()).await
    }

    async fn body_with_args(config: SubActionConfig, stack: ArgStack) -> serde_json::Value {
        let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
        let (telemetry, out) = runner.execute(&config, &make_ctx(&stack)).await;
        assert_eq!(
            (telemetry.outcome, out.is_none()),
            (SubActionOutcome::Success, true)
        );
        transport.request(0).body.unwrap()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_only_opted_title_of_interpolated_reward() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
            let stack = ArgStack::new().set("reward.id".to_owned(), text("xyz"));
            let stored = BTreeMap::from([
                ("reward_id".to_owned(), text("%reward.id%")),
                ("title".to_owned(), text("New Title")),
            ]);

            runner.execute(&stored, &make_ctx(&stack)).await;

            let request = transport.request(0);
            let mut query = request.query.clone();
            query.sort();
            assert_eq!(
                (request.method, request.path, query, request.body),
                (
                    HelixMethod::Patch,
                    "/helix/channel_points/custom_rewards",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("id".to_owned(), "xyz".to_owned()),
                    ],
                    Some(serde_json::json!({ "title": "New Title" }))
                )
            );
        }

        #[tokio::test]
        async fn succeeds_without_request_when_nothing_opted() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
            let stored = BTreeMap::from([
                ("reward_id".to_owned(), text("abc")),
                ("is_enabled".to_owned(), text("unchanged")),
                ("requires_user_input".to_owned(), text("unchanged")),
                ("is_paused".to_owned(), text("unchanged")),
            ]);

            let (telemetry, out) = runner.execute(&stored, &make_ctx(&ArgStack::new())).await;

            assert_eq!(
                (telemetry.outcome, out.is_none(), transport.call_count()),
                (SubActionOutcome::Success, true, 0)
            );
        }

        #[tokio::test]
        async fn interpolates_title_with_prompt() {
            let stack = ArgStack::new()
                .set("who".to_owned(), text("Nova"))
                .set("pts".to_owned(), text("guess"));

            let body = body_with_args(
                cfg_with(&[
                    ("title", text("Hi %who%")),
                    ("prompt", text("Please %pts%")),
                ]),
                stack,
            )
            .await;

            assert_eq!(
                body,
                serde_json::json!({ "title": "Hi Nova", "prompt": "Please guess" })
            );
        }

        #[tokio::test]
        async fn fails_without_request_on_malformed_background_color() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, _) = runner
                .execute(
                    &cfg_with(&[("background_color_hex", text("#9147FZ"))]),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert!(
                matches!(&telemetry.outcome, SubActionOutcome::Failed(msg) if crate::test_support::rejected_field(msg) == Some("background_color_hex")),
                "{:?}",
                telemetry.outcome
            );
            assert_eq!(transport.call_count(), 0);
        }
    }

    mod body {
        use super::*;

        #[tokio::test]
        async fn omits_blank_optional_fields() {
            let body = body_for(cfg_with(&[
                ("title", text("")),
                ("prompt", text("  ")),
                ("background_color_hex", text("")),
                ("max_per_stream", text("")),
                ("cost", Variant::Int(200)),
            ]))
            .await;

            assert_eq!(body, serde_json::json!({ "cost": 200 }));
        }

        #[rstest]
        #[case::enabled_on("is_enabled", "is_enabled", "on", Some(true))]
        #[case::enabled_off("is_enabled", "is_enabled", "off", Some(false))]
        #[case::enabled_unchanged("is_enabled", "is_enabled", "unchanged", None)]
        #[case::user_input_on("requires_user_input", "is_user_input_required", "on", Some(true))]
        #[case::user_input_off("requires_user_input", "is_user_input_required", "off", Some(false))]
        #[case::user_input_unchanged(
            "requires_user_input",
            "is_user_input_required",
            "unchanged",
            None
        )]
        #[case::skip_queue_on(
            "should_redemptions_skip_request_queue",
            "should_redemptions_skip_request_queue",
            "on",
            Some(true)
        )]
        #[case::skip_queue_off(
            "should_redemptions_skip_request_queue",
            "should_redemptions_skip_request_queue",
            "off",
            Some(false)
        )]
        #[case::skip_queue_unchanged(
            "should_redemptions_skip_request_queue",
            "should_redemptions_skip_request_queue",
            "unchanged",
            None
        )]
        #[case::paused_on("is_paused", "is_paused", "on", Some(true))]
        #[case::paused_off("is_paused", "is_paused", "off", Some(false))]
        #[case::paused_unchanged("is_paused", "is_paused", "unchanged", None)]
        #[tokio::test]
        async fn maps_toggle_to_wire_flag(
            #[case] key: &str,
            #[case] wire_key: &str,
            #[case] choice: &str,
            #[case] expected: Option<bool>,
        ) {
            let body = body_for(cfg_with(&[(key, text(choice))])).await;

            let mut wanted = serde_json::json!({ "title": "Hi" });
            if let Some(on) = expected {
                wanted[wire_key] = serde_json::json!(on);
            }
            assert_eq!(body, wanted);
        }

        #[tokio::test]
        async fn sends_opted_limits() {
            let body = body_for(cfg_with(&[
                ("max_per_stream", Variant::Int(5)),
                ("max_per_user_per_stream", Variant::Int(5)),
                ("global_cooldown_seconds", Variant::Int(5)),
            ]))
            .await;

            assert_eq!(
                (
                    body.get("max_per_stream"),
                    body.get("max_per_user_per_stream"),
                    body.get("global_cooldown_seconds")
                ),
                (
                    Some(&serde_json::json!(5)),
                    Some(&serde_json::json!(5)),
                    Some(&serde_json::json!(5))
                )
            );
        }

        #[rstest]
        #[case::valid("#9147FF", Some("#9147FF"))]
        #[case::blank("", None)]
        #[tokio::test]
        async fn sends_background_color_only_when_set(
            #[case] hex: &str,
            #[case] expected: Option<&str>,
        ) {
            let body = body_for(cfg_with(&[("background_color_hex", text(hex))])).await;

            assert_eq!(
                (
                    body.get("background_color").cloned(),
                    body.get("background_color_hex")
                ),
                (expected.map(|c| serde_json::json!(c)), None)
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::minimal(cfg_with(&[]), true)]
        #[case::blank_title_left_unchanged(cfg_with(&[("title", text(""))]), true)]
        #[case::title_at_minimum(cfg_with(&[("title", Variant::String("t".repeat(MIN_TITLE_CHARS as usize)))]), true)]
        #[case::title_at_limit(cfg_with(&[("title", Variant::String("t".repeat(MAX_TITLE_CHARS)))]), true)]
        #[case::title_over_limit(cfg_with(&[("title", Variant::String("t".repeat(MAX_TITLE_CHARS + 1)))]), false)]
        #[case::cost_below_minimum(cfg_with(&[("cost", Variant::Int(MIN_COST - 1))]), false)]
        #[case::cost_at_minimum(cfg_with(&[("cost", Variant::Int(MIN_COST))]), true)]
        #[case::negative_max_per_stream(cfg_with(&[("max_per_stream", Variant::Int(-1))]), false)]
        #[case::prompt_at_limit(cfg_with(&[("prompt", Variant::String("p".repeat(MAX_PROMPT_CHARS)))]), true)]
        #[case::prompt_over_limit(cfg_with(&[("prompt", Variant::String("p".repeat(MAX_PROMPT_CHARS + 1)))]), false)]
        #[case::malformed_color(cfg_with(&[("background_color_hex", text("#zzz"))]), false)]
        #[case::blank_color(cfg_with(&[("background_color_hex", text(""))]), true)]
        #[case::toggle_outside_choices(cfg_with(&[("is_enabled", text("maybe"))]), false)]
        fn accepts_config(#[case] stored: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&stored).is_ok(), accepted);
        }
    }
}
