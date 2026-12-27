use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigProblem, ConfigSpec, DurationBounds, DurationField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::{ModeToggle, mode_toggle};
use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const SECONDS_PER_MINUTE: u64 = 60;
const FOLLOWER_MODE_MIN_MINUTES: i64 = 0;
const FOLLOWER_MODE_MAX_MINUTES: i64 = 129_600;
const SLOW_MODE_MIN_WAIT_SECONDS: i64 = 3;
const SLOW_MODE_MAX_WAIT_SECONDS: i64 = 120;

pub(crate) const EMOTE_ONLY: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::EMOTE_ONLY, "Emote-Only Mode");
const FOLLOWER_MODE: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::FOLLOWER_MODE, "Follower-Only Mode");
pub(crate) const FOLLOWER_MODE_MIN_AGE: DurationField = DurationField {
    key: config_keys::FOLLOWER_MODE_MIN_MINUTES,
    label: "Follower Min. Duration",
    default: FOLLOWER_MODE_MIN_MINUTES,
    bounds: DurationBounds::in_minutes(FOLLOWER_MODE_MIN_MINUTES, FOLLOWER_MODE_MAX_MINUTES),
};
const SLOW_MODE: ChoiceField<ModeToggle> = mode_toggle(config_keys::SLOW_MODE, "Slow Mode");
pub(crate) const SLOW_MODE_WAIT: DurationField = DurationField {
    key: config_keys::SLOW_MODE_WAIT_SECONDS,
    label: "Slow Mode Wait",
    default: SLOW_MODE_MIN_WAIT_SECONDS,
    bounds: DurationBounds::in_seconds(SLOW_MODE_MIN_WAIT_SECONDS, SLOW_MODE_MAX_WAIT_SECONDS),
};
const SUBSCRIBER_MODE: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::SUBSCRIBER_MODE, "Subscriber-Only Mode");
const UNIQUE_CHAT_MODE: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::UNIQUE_CHAT_MODE, "Unique Chat Mode");

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &EMOTE_ONLY,
    &FOLLOWER_MODE,
    &FOLLOWER_MODE_MIN_AGE,
    &SLOW_MODE,
    &SLOW_MODE_WAIT,
    &SUBSCRIBER_MODE,
    &UNIQUE_CHAT_MODE,
]);

struct ChatModes {
    emote_only: ModeToggle,
    follower_mode: ModeToggle,
    follower_mode_min_minutes: u64,
    slow_mode: ModeToggle,
    slow_mode_wait_seconds: u64,
    subscriber_mode: ModeToggle,
    unique_chat_mode: ModeToggle,
}

impl ChatModes {
    fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        Ok(Self {
            emote_only: EMOTE_ONLY.read(config, args)?,
            follower_mode: FOLLOWER_MODE.read(config, args)?,
            follower_mode_min_minutes: FOLLOWER_MODE_MIN_AGE.read(config, args)?.as_secs()
                / SECONDS_PER_MINUTE,
            slow_mode: SLOW_MODE.read(config, args)?,
            slow_mode_wait_seconds: SLOW_MODE_WAIT.read(config, args)?.as_secs(),
            subscriber_mode: SUBSCRIBER_MODE.read(config, args)?,
            unique_chat_mode: UNIQUE_CHAT_MODE.read(config, args)?,
        })
    }

    fn body(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut body = serde_json::Map::new();
        if let Some(on) = self.emote_only.applied() {
            body.insert("emote_mode".to_owned(), on.into());
        }
        if let Some(on) = self.follower_mode.applied() {
            body.insert("follower_mode".to_owned(), on.into());
            if on {
                body.insert(
                    "follower_mode_duration".to_owned(),
                    self.follower_mode_min_minutes.into(),
                );
            }
        }
        if let Some(on) = self.slow_mode.applied() {
            body.insert("slow_mode".to_owned(), on.into());
            if on {
                body.insert(
                    "slow_mode_wait_time".to_owned(),
                    self.slow_mode_wait_seconds.into(),
                );
            }
        }
        if let Some(on) = self.subscriber_mode.applied() {
            body.insert("subscriber_mode".to_owned(), on.into());
        }
        if let Some(on) = self.unique_chat_mode.applied() {
            body.insert("unique_chat_mode".to_owned(), on.into());
        }
        body
    }
}

pub(crate) struct SetModeRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl SetModeRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn apply(&self, modes: &ChatModes) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let body = modes.body();
        if body.is_empty() {
            return SubActionOutcome::Success;
        }
        let request = HelixRequest::new(HelixMethod::Patch, "/helix/chat/settings")
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id)
            .body(serde_json::Value::Object(body));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for SetModeRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Set Chat Mode"
    }
    fn summary(&self) -> &str {
        "Configures emote-only, follower, slow, subscriber, or unique-chat mode."
    }
    fn search_text(&self) -> &str {
        "twitch chat mode emote follower slow subscriber unique moderation settings"
    }
    fn icon_name(&self) -> &str {
        "adjustments"
    }
}

#[async_trait]
impl SubActionRunner for SetModeRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_SET_MODE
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
        let modes = match ChatModes::read(config, ctx.arg_stack) {
            Ok(modes) => modes,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(&modes).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &str = "on";
    const OFF: &str = "off";
    const UNCHANGED: &str = "unchanged";

    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, SetModeRunner) {
        crate::test_support::runner_with(vec![response], SetModeRunner::new)
    }

    fn cfg(pairs: &[(&str, Variant)]) -> SubActionConfig {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    fn toggle(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn succeeds_without_request_when_every_mode_unchanged() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, _) = runner
                .execute(&runner.default_config(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                (telemetry.outcome, transport.call_count()),
                (SubActionOutcome::Success, 0)
            );
        }

        #[tokio::test]
        async fn patches_chat_settings_as_self_moderator() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            runner
                .execute(
                    &cfg(&[("emote_only", toggle(ON))]),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            let request = transport.last_request();
            let mut query = request.query.clone();
            query.sort();
            assert_eq!(
                (request.method, request.path, query),
                (
                    HelixMethod::Patch,
                    "/helix/chat/settings",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ]
                )
            );
        }

        #[rstest]
        #[case::emote_only_on(
            cfg(&[("emote_only", toggle(ON))]),
            serde_json::json!({ "emote_mode": true })
        )]
        #[case::follower_mode_on_with_duration(
            cfg(&[
                ("follower_mode", toggle(ON)),
                ("follower_mode_min_minutes", Variant::Int(10)),
            ]),
            serde_json::json!({ "follower_mode": true, "follower_mode_duration": 10 })
        )]
        #[case::follower_mode_off_without_duration(
            cfg(&[
                ("follower_mode", toggle(OFF)),
                ("follower_mode_min_minutes", Variant::Int(10)),
            ]),
            serde_json::json!({ "follower_mode": false })
        )]
        #[case::slow_mode_on_with_wait(
            cfg(&[
                ("slow_mode", toggle(ON)),
                ("slow_mode_wait_seconds", Variant::Int(30)),
            ]),
            serde_json::json!({ "slow_mode": true, "slow_mode_wait_time": 30 })
        )]
        #[case::mixed_toggles(
            cfg(&[
                ("emote_only", toggle(OFF)),
                ("subscriber_mode", toggle(ON)),
                ("unique_chat_mode", toggle(UNCHANGED)),
                ("slow_mode_wait_seconds", Variant::Int(30)),
            ]),
            serde_json::json!({ "emote_mode": false, "subscriber_mode": true })
        )]
        #[tokio::test]
        async fn sends_only_changed_modes(
            #[case] stored: SubActionConfig,
            #[case] body: serde_json::Value,
        ) {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            runner.execute(&stored, &make_ctx(&ArgStack::new())).await;

            assert_eq!(transport.last_request().body, Some(body));
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::shipped_defaults(SetModeRunner::new(
            Arc::new(MockTransport::returning(Ok(serde_json::Value::Null))),
            crate::test_support::self_identity(),
        )
        .default_config(), true)]
        #[case::empty(BTreeMap::new(), true)]
        #[case::unknown_toggle(cfg(&[("emote_only", toggle("enabled"))]), false)]
        #[case::follower_minutes_below_minimum(
            cfg(&[("follower_mode_min_minutes", Variant::Int(FOLLOWER_MODE_MIN_MINUTES - 1))]),
            false
        )]
        #[case::follower_minutes_at_maximum(
            cfg(&[("follower_mode_min_minutes", Variant::Int(FOLLOWER_MODE_MAX_MINUTES))]),
            true
        )]
        #[case::follower_minutes_above_maximum(
            cfg(&[("follower_mode_min_minutes", Variant::Int(FOLLOWER_MODE_MAX_MINUTES + 1))]),
            false
        )]
        #[case::slow_wait_below_minimum(
            cfg(&[("slow_mode_wait_seconds", Variant::Int(SLOW_MODE_MIN_WAIT_SECONDS - 1))]),
            false
        )]
        #[case::slow_wait_at_minimum(
            cfg(&[("slow_mode_wait_seconds", Variant::Int(SLOW_MODE_MIN_WAIT_SECONDS))]),
            true
        )]
        #[case::slow_wait_at_maximum(
            cfg(&[("slow_mode_wait_seconds", Variant::Int(SLOW_MODE_MAX_WAIT_SECONDS))]),
            true
        )]
        #[case::slow_wait_above_maximum(
            cfg(&[("slow_mode_wait_seconds", Variant::Int(SLOW_MODE_MAX_WAIT_SECONDS + 1))]),
            false
        )]
        fn accepts_config(#[case] stored: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&stored).is_ok(), accepted);
        }
    }
}
