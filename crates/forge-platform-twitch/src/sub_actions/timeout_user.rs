use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, DurationBounds, DurationField, Interpolation, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::{MODERATION_TARGET, OPTIONAL_REASON};
use crate::account::identity::SelfIdentity;
use crate::account::user_target::{InterpolatedTarget, UserTarget};
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::viewer_step::TWITCH_TIMEOUT_RANGE;
use crate::vocabulary::{config_keys, sub_action_ids};

const DEFAULT_DURATION_SECONDS: i64 = 600;
const MIN_DURATION_SECONDS: i64 = 1;
const MAX_DURATION_SECONDS: i64 = TWITCH_TIMEOUT_RANGE.max_seconds();

pub(crate) const TIMEOUT_DURATION: DurationField = DurationField {
    key: config_keys::DURATION_SECONDS,
    label: "Duration",
    default: DEFAULT_DURATION_SECONDS,
    bounds: DurationBounds::in_seconds(MIN_DURATION_SECONDS, MAX_DURATION_SECONDS),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &MODERATION_TARGET.login,
    &OPTIONAL_REASON,
    &TIMEOUT_DURATION,
]);

struct TimeoutConfig {
    target: InterpolatedTarget,
    reason: String,
    duration: u64,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<TimeoutConfig, ConfigProblem> {
    Ok(TimeoutConfig {
        target: MODERATION_TARGET.read(config, args)?,
        reason: OPTIONAL_REASON.read(config, args)?,
        duration: TIMEOUT_DURATION.read(config, args)?.as_secs(),
    })
}

pub(crate) struct TimeoutUserRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl TimeoutUserRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn timeout(
        &self,
        target: Option<UserTarget<'_>>,
        reason: &str,
        duration: u64,
    ) -> SubActionOutcome {
        let Some(target) = target else {
            return SubActionOutcome::Failed(MODERATION_TARGET.empty_after_interpolation().into());
        };
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let target_user_id = match target.user_id(self.transport.as_ref()).await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let mut data = serde_json::json!({ "user_id": target_user_id, "duration": duration });
        if !reason.is_empty() {
            data["reason"] = serde_json::Value::String(reason.to_owned());
        }
        let request = HelixRequest::new(HelixMethod::Post, "/helix/moderation/bans")
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id)
            .body(serde_json::json!({ "data": data }));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for TimeoutUserRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Timeout User"
    }
    fn summary(&self) -> &str {
        "Temporarily times out a user from the channel chat."
    }
    fn search_text(&self) -> &str {
        "twitch moderation timeout mute silence user temporary"
    }
    fn icon_name(&self) -> &str {
        "clock-off"
    }
}

#[async_trait]
impl SubActionRunner for TimeoutUserRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODERATION_TIMEOUT_USER
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        MODERATION_TARGET.check(config, interpolation)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let read = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = self
            .timeout(read.target.target(), &read.reason, read.duration)
            .await;
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::sub_actions::fields::MAX_REASON_CHARS;
    use crate::test_support::{MockTransport, make_ctx, signed_out_identity, users_fixture};
    use forge_registry::{ConfigProblem, ConfigReason, RegistryError, ValueBounds};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
    ) -> (Arc<MockTransport>, TimeoutUserRunner) {
        crate::test_support::runner_with(responses, TimeoutUserRunner::new)
    }

    fn offline_runner() -> TimeoutUserRunner {
        TimeoutUserRunner::new(
            Arc::new(MockTransport::returning(Ok(serde_json::Value::Null)))
                as Arc<dyn HelixTransport>,
            signed_out_identity(),
        )
    }

    fn config(target: &str, reason: &str, duration: i64) -> SubActionConfig {
        BTreeMap::from([
            (
                "target_user_login".to_owned(),
                Variant::String(target.to_owned()),
            ),
            ("reason".to_owned(), Variant::String(reason.to_owned())),
            ("duration_seconds".to_owned(), Variant::Int(duration)),
        ])
    }

    fn duration_problem() -> Option<ConfigProblem> {
        Some(ConfigProblem::field(
            "duration_seconds",
            ConfigReason::OutOfRange(ValueBounds::between(
                MIN_DURATION_SECONDS,
                MAX_DURATION_SECONDS,
            )),
        ))
    }

    fn reason_problem() -> Option<ConfigProblem> {
        Some(ConfigProblem::field(
            "reason",
            ConfigReason::LengthOutOfRange(ValueBounds::at_most(MAX_REASON_CHARS)),
        ))
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_timeout_of_resolved_user_with_duration() {
            let (transport, runner) =
                runner_with(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);

            let (telemetry, _) = runner
                .execute(
                    &config("target", "calm down", 60),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.last_request();
            assert_eq!(
                (request.method, request.path, request.body),
                (
                    HelixMethod::Post,
                    "/helix/moderation/bans",
                    Some(serde_json::json!({
                        "data": { "user_id": "555", "duration": 60, "reason": "calm down" }
                    }))
                )
            );
        }

        #[tokio::test]
        async fn fails_without_request_on_out_of_range_duration() {
            let (transport, runner) =
                runner_with(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);

            let (telemetry, _) = runner
                .execute(
                    &config("target", "", MAX_DURATION_SECONDS + 1),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert_eq!(transport.call_count(), 0);
        }

        #[tokio::test]
        async fn interpolates_duration() {
            let (transport, runner) =
                runner_with(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set("secs".to_owned(), Variant::Int(90));
            let mut templated = config("target", "", 0);
            templated.insert(
                "duration_seconds".to_owned(),
                Variant::String("%secs%".to_owned()),
            );

            runner.execute(&templated, &make_ctx(&stack)).await;

            assert_eq!(
                transport.last_request().body.unwrap()["data"]["duration"],
                serde_json::json!(90)
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::duration_at_minimum(MIN_DURATION_SECONDS, 0, None)]
        #[case::duration_below_minimum(MIN_DURATION_SECONDS - 1, 0, duration_problem())]
        #[case::duration_at_maximum(MAX_DURATION_SECONDS, 0, None)]
        #[case::duration_above_maximum(MAX_DURATION_SECONDS + 1, 0, duration_problem())]
        #[case::reason_at_limit(DEFAULT_DURATION_SECONDS, MAX_REASON_CHARS, None)]
        #[case::reason_over_limit(DEFAULT_DURATION_SECONDS, MAX_REASON_CHARS + 1, reason_problem())]
        fn reports_problem_on_its_field(
            #[case] duration: i64,
            #[case] reason_chars: i64,
            #[case] expected: Option<ConfigProblem>,
        ) {
            let reason = "ї".repeat(usize::try_from(reason_chars).unwrap());

            let problem = offline_runner()
                .validate_config(&config("target", &reason, duration))
                .err()
                .map(RegistryError::into_config_problem);

            assert_eq!(problem, expected);
        }

        #[test]
        fn accepts_longest_viewer_timeout_step() {
            let step = crate::viewer_step::viewer_step(
                forge_platform_core::ViewerRef {
                    name: "Alice",
                    viewer_id: Some("555"),
                },
                &forge_platform_core::ViewerAction::Timeout {
                    seconds: MAX_DURATION_SECONDS,
                },
            )
            .unwrap();

            assert_eq!(
                offline_runner().validate_config(&step.config).ok(),
                Some(())
            );
        }
    }
}
