use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::PlatformError;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, DurationBounds, DurationField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};
use futures::future::BoxFuture;

use super::ban_reason::REASON;
use super::fields::USER_ID;
use super::step_failure;
use crate::api::moderation::{BanNote, BanSubject, KickModeration};
use crate::viewer_step::KICK_TIMEOUT_RANGE;
use crate::vocabulary::{config_keys, sub_action_ids};
use forge_registry::interpolated_text;

const MIN_TIMEOUT_MINUTES: i64 = 1;
const MAX_TIMEOUT_MINUTES: i64 =
    KICK_TIMEOUT_RANGE.max_seconds() / KICK_TIMEOUT_RANGE.granularity_seconds();
const DEFAULT_TIMEOUT_MINUTES: i64 = 10;
const SECONDS_PER_MINUTE: u64 = 60;

const DURATION_MINUTES: DurationField = DurationField {
    key: config_keys::DURATION_MINUTES,
    label: "Duration",
    default: DEFAULT_TIMEOUT_MINUTES,
    bounds: DurationBounds::in_minutes(MIN_TIMEOUT_MINUTES, MAX_TIMEOUT_MINUTES),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&USER_ID, &DURATION_MINUTES, &REASON]);

struct TimeoutRequest {
    target_id: u64,
    minutes: u32,
    reason: Option<String>,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<TimeoutRequest, ConfigProblem> {
    let minutes =
        u32::try_from(DURATION_MINUTES.read(config, args)?.as_secs() / SECONDS_PER_MINUTE)
            .map_err(|_| {
                ConfigProblem::field(
                    config_keys::DURATION_MINUTES,
                    ConfigReason::OutOfRange(ValueBounds::between(
                        MIN_TIMEOUT_MINUTES,
                        MAX_TIMEOUT_MINUTES,
                    )),
                )
            })?;
    Ok(TimeoutRequest {
        target_id: USER_ID.read(config, args)?,
        minutes,
        reason: REASON.read(config, args)?,
    })
}

pub(crate) struct TimeoutUserRunner {
    client: Arc<KickModeration>,
    token_source: Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
    broadcaster_id_source:
        Arc<dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync>,
    summary: String,
}

impl TimeoutUserRunner {
    pub(crate) fn new(
        client: Arc<KickModeration>,
        token_source: Arc<
            dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync,
        >,
        broadcaster_id_source: Arc<
            dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync,
        >,
    ) -> Self {
        Self {
            client,
            token_source,
            broadcaster_id_source,
            summary: format!(
                "Temporarily bans a user from the Kick channel. Duration {MIN_TIMEOUT_MINUTES}-{MAX_TIMEOUT_MINUTES} minutes. Requires moderation:ban scope."
            ),
        }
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
        &self.summary
    }
    fn search_text(&self) -> &str {
        "kick timeout user moderation temporary ban"
    }
    fn icon_name(&self) -> &str {
        "timeout"
    }
}

#[async_trait]
impl SubActionRunner for TimeoutUserRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODERATION_TIMEOUT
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
        let request = match read_config(config, ctx.arg_stack) {
            Ok(request) => request,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let display_name = interpolated_text(config, config_keys::DISPLAY_NAME, ctx);

        let outcome = match (self.token_source)().await {
            Err(e) => SubActionOutcome::Failed(step_failure::token_failed(&e)),
            Ok(token) => match (self.broadcaster_id_source)().await {
                Err(e) => SubActionOutcome::Failed(step_failure::broadcaster_failed(&e)),
                Ok(broadcaster_user_id) => step_failure::outcome(
                    &self
                        .client
                        .timeout(
                            BanSubject {
                                target_user_id: request.target_id,
                                broadcaster_user_id,
                            },
                            request.minutes,
                            BanNote {
                                display_name: display_name.as_deref(),
                                reason: request.reason.as_deref(),
                            },
                            &token,
                        )
                        .await,
                ),
            },
        };
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::MemoryBanLedger;
    use crate::test_support::{broadcaster_id_source, make_ctx, token_source};

    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn runner_on(server: &MockServer) -> TimeoutUserRunner {
        let client = KickModeration::new(
            crate::test_support::api_at(&server.uri()),
            crate::test_support::MemoryBanLedger::shared(),
        );
        TimeoutUserRunner::new(Arc::new(client), token_source(), broadcaster_id_source(42))
    }

    fn runner_offline() -> TimeoutUserRunner {
        TimeoutUserRunner::new(
            Arc::new(KickModeration::new(
                crate::test_support::unreachable_api(),
                MemoryBanLedger::shared(),
            )),
            token_source(),
            broadcaster_id_source(42),
        )
    }

    fn config(user_id: &str, duration_minutes: i64) -> SubActionConfig {
        BTreeMap::from([
            ("user_id".to_owned(), Variant::String(user_id.to_owned())),
            (
                "duration_minutes".to_owned(),
                Variant::Int(duration_minutes),
            ),
        ])
    }

    fn with_duration(mut config: SubActionConfig, duration: Variant) -> SubActionConfig {
        config.insert("duration_minutes".to_owned(), duration);
        config
    }

    fn with_reason(mut config: SubActionConfig, reason: &str) -> SubActionConfig {
        config.insert("reason".to_owned(), Variant::String(reason.to_owned()));
        config
    }

    fn with_display_name(mut config: SubActionConfig, name: &str) -> SubActionConfig {
        config.insert("display_name".to_owned(), Variant::String(name.to_owned()));
        config
    }

    async fn timing_out_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/moderation/bans"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
            .mount(&server)
            .await;
        server
    }

    async fn first_body(server: &MockServer) -> serde_json::Value {
        let reqs = server.received_requests().await.unwrap();
        serde_json::from_slice(&reqs[0].body).unwrap()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_duration_for_interpolated_numeric_user_id() {
            let server = timing_out_server().await;
            let stack = ArgStack::new().set("uid".to_owned(), Variant::String("777".to_owned()));

            let (telemetry, _) = runner_on(&server)
                .execute(&config("%uid%", 5), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert_eq!(first_body(&server).await["duration"], 5);
        }

        #[rstest]
        #[case::zero("%zero%")]
        #[case::one_over_week("%week_plus%")]
        #[tokio::test]
        async fn fails_without_request_when_duration_resolves_out_of_range(#[case] template: &str) {
            let stack = ArgStack::new()
                .set("zero".to_owned(), Variant::String("0".to_owned()))
                .set("week_plus".to_owned(), Variant::String("10081".to_owned()));
            let server = MockServer::start().await;
            let step_config = with_duration(config("777", 5), Variant::String(template.to_owned()));

            let (telemetry, _) = runner_on(&server)
                .execute(&step_config, &make_ctx(&stack))
                .await;

            assert_eq!(
                telemetry.outcome,
                SubActionOutcome::Failed(crate::test_support::step_problem(
                    "kick.moderation.timeout",
                    &forge_registry::ConfigProblem::field(
                        "duration_minutes",
                        forge_registry::ConfigReason::OutOfRange(
                            forge_registry::ValueBounds::between(1, 10080)
                        ),
                    )
                ))
            );
            assert!(server.received_requests().await.unwrap().is_empty());
        }

        #[rstest]
        #[case::declared_default(None, 10)]
        #[case::numeric_text(Some("15"), 15)]
        #[case::template_at_upper_bound(Some("%mins%"), 10080)]
        #[tokio::test]
        async fn sends_duration(#[case] stored: Option<&str>, #[case] expected: i64) {
            let stack =
                ArgStack::new().set("mins".to_owned(), Variant::String(" 10080 ".to_owned()));
            let mut step_config = config("777", 5);
            match stored {
                Some(text) => {
                    step_config = with_duration(step_config, Variant::String(text.to_owned()))
                }
                None => {
                    step_config.remove("duration_minutes");
                }
            }
            let server = timing_out_server().await;

            let (telemetry, _) = runner_on(&server)
                .execute(&step_config, &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert_eq!(first_body(&server).await["duration"], expected);
        }

        #[rstest]
        #[case::resolved("%why%", Some("spam links"))]
        #[case::blank_omitted("  ", None)]
        #[tokio::test]
        async fn posts_reason_only_when_not_blank(
            #[case] template: &str,
            #[case] expected: Option<&str>,
        ) {
            let server = timing_out_server().await;
            let stack =
                ArgStack::new().set("why".to_owned(), Variant::String("spam links".to_owned()));

            let (telemetry, _) = runner_on(&server)
                .execute(&with_reason(config("777", 5), template), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert_eq!(
                first_body(&server)
                    .await
                    .get("reason")
                    .and_then(serde_json::Value::as_str),
                expected
            );
        }

        #[tokio::test]
        async fn records_display_name_in_ban_ledger() {
            let server = timing_out_server().await;
            let ledger = Arc::new(MemoryBanLedger::default());
            let client = KickModeration::new(
                crate::test_support::api_at(&server.uri()),
                Arc::clone(&ledger) as Arc<dyn forge_storage::BanLedgerRepo>,
            );
            let runner =
                TimeoutUserRunner::new(Arc::new(client), token_source(), broadcaster_id_source(42));
            let stack = ArgStack::new()
                .set("uid".to_owned(), Variant::String("777".to_owned()))
                .set("user_name".to_owned(), Variant::String("Alice".to_owned()));

            let (telemetry, _) = runner
                .execute(
                    &with_display_name(config("%uid%", 5), "%user_name%"),
                    &make_ctx(&stack),
                )
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let key = forge_storage::BanLedgerKey {
                platform: forge_types::PlatformId::Kick,
                channel_id: "42".to_owned(),
                viewer_id: "777".to_owned(),
            };
            assert_eq!(
                ledger.stored(&key).map(|entry| entry.viewer_name),
                Some("Alice".to_owned())
            );
        }
    }

    mod validate_config {
        use super::*;

        #[test]
        fn accepts_hidden_display_name() {
            assert!(
                runner_offline()
                    .validate_config(&with_display_name(config("777", 5), "Alice"))
                    .is_ok()
            );
        }

        #[test]
        fn accepts_longest_viewer_timeout_step() {
            let step = crate::viewer_step::viewer_step(
                forge_platform_core::ViewerRef {
                    name: "Alice",
                    viewer_id: Some("777"),
                },
                &forge_platform_core::ViewerAction::Timeout { seconds: 604_800 },
            )
            .unwrap();

            assert_eq!(
                runner_offline().validate_config(&step.config).ok(),
                Some(())
            );
        }
    }

    mod summary {
        use super::*;

        #[test]
        fn states_minute_range_config_check_enforces() {
            let runner = runner_offline();

            let (shortest, longest) = runner
                .summary()
                .split_once("Duration ")
                .and_then(|(_, rest)| rest.split_once(" minutes"))
                .and_then(|(range, _)| range.split_once('-'))
                .map(|(low, high)| (low.parse::<i64>().unwrap(), high.parse::<i64>().unwrap()))
                .expect("the summary states a minute range");

            assert_eq!(
                [shortest - 1, shortest, longest, longest + 1]
                    .map(|minutes| runner.validate_config(&config("777", minutes)).is_ok()),
                [false, true, true, false],
                "{shortest}-{longest}"
            );
        }
    }
}
