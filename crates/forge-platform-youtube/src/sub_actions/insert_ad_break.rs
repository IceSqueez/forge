use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, DurationBounds, DurationField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::step_failure;
use crate::broadcast::ad_break::YouTubeAdBreak;
use crate::vocabulary::{config_keys, sub_action_ids};

const MIN_DURATION_SECS: i64 = 1;
const MAX_DURATION_SECS: i64 = 3_600;
const DEFAULT_DURATION_SECS: i64 = 30;

const DURATION: DurationField = DurationField {
    key: config_keys::DURATION_SECONDS,
    label: "Duration",
    default: DEFAULT_DURATION_SECS,
    bounds: DurationBounds::in_seconds(MIN_DURATION_SECS, MAX_DURATION_SECS),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&DURATION]);

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<u32, ConfigProblem> {
    u32::try_from(DURATION.read(config, args)?.as_secs()).map_err(|_| {
        ConfigProblem::field(
            config_keys::DURATION_SECONDS,
            ConfigReason::OutOfRange(ValueBounds::between(MIN_DURATION_SECS, MAX_DURATION_SECS)),
        )
    })
}

pub(crate) struct InsertAdBreakRunner {
    ad_break: Arc<YouTubeAdBreak>,
}

impl InsertAdBreakRunner {
    pub(crate) fn new(ad_break: Arc<YouTubeAdBreak>) -> Self {
        Self { ad_break }
    }
}

impl StepCatalogEntry for InsertAdBreakRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Insert Ad Break"
    }
    fn summary(&self) -> &str {
        "Triggers a mid-roll ad cuepoint on the active YouTube broadcast."
    }
    fn search_text(&self) -> &str {
        "youtube ad break cuepoint mid-roll monetization broadcast live"
    }
    fn icon_name(&self) -> &str {
        "player-skip-forward"
    }
}

#[async_trait]
impl SubActionRunner for InsertAdBreakRunner {
    fn id(&self) -> &str {
        sub_action_ids::STREAM_INSERT_AD_BREAK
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
        let duration_secs = match read_config(config, ctx.arg_stack) {
            Ok(duration_secs) => duration_secs,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = step_failure::outcome(&self.ad_break.insert_cuepoint(duration_secs).await);
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use rstest::rstest;
    use std::sync::Arc;

    use forge_types::EventId;
    use futures::future::BoxFuture;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle;
    use forge_types::Variant;
    use std::collections::BTreeMap;

    fn make_ctx(stack: &ArgStack) -> RunContext<'_> {
        RunContext::leaf(stack, 0, EventId::new(), &NullPublisher)
    }

    fn token_source() -> Arc<
        dyn Fn() -> BoxFuture<'static, Result<String, forge_platform_core::PlatformError>>
            + Send
            + Sync,
    > {
        Arc::new(|| Box::pin(async { Ok("ad-token".to_owned()) }))
    }

    fn runner_on(server: &MockServer) -> InsertAdBreakRunner {
        let handle = ActiveBroadcastIdHandle::new();
        handle.set(Some("bc".to_owned()));
        let ad_break = YouTubeAdBreak::new(
            crate::endpoints_test_support::data_api_at(&server.uri()),
            token_source(),
            handle,
        );
        InsertAdBreakRunner::new(Arc::new(ad_break))
    }

    fn config(duration: i64) -> SubActionConfig {
        BTreeMap::from([("duration_seconds".to_owned(), Variant::Int(duration))])
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::min(config(MIN_DURATION_SECS), true)]
        #[case::max(config(MAX_DURATION_SECS), true)]
        #[case::below_min(config(MIN_DURATION_SECS - 1), false)]
        #[case::above_max(config(MAX_DURATION_SECS + 1), false)]
        #[case::missing_uses_default(BTreeMap::new(), true)]
        fn accepts_duration_within_bounds(#[case] cfg: SubActionConfig, #[case] expect_ok: bool) {
            let ad_break = YouTubeAdBreak::new(
                crate::endpoints_test_support::data_api_at("http://127.0.0.1:0"),
                token_source(),
                ActiveBroadcastIdHandle::new(),
            );
            let runner = InsertAdBreakRunner::new(Arc::new(ad_break));
            assert_eq!(runner.validate_config(&cfg).is_ok(), expect_ok);
        }
    }

    mod execute {
        use super::*;

        #[rstest]
        #[case::integer(config(90), 90)]
        #[case::default_when_missing(BTreeMap::new(), 30)]
        #[case::numeric_text(
            BTreeMap::from([("duration_seconds".to_owned(), Variant::String("60".to_owned()))]),
            60
        )]
        #[case::template(
            BTreeMap::from([("duration_seconds".to_owned(), Variant::String("%len%".to_owned()))]),
            45
        )]
        #[tokio::test]
        async fn sends_duration(#[case] step_config: SubActionConfig, #[case] expected: i64) {
            let stack = ArgStack::new().set("len".to_owned(), Variant::String(" 45 ".to_owned()));
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/liveBroadcasts/cuepoint"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(json!({"kind": "x"})),
                )
                .mount(&server)
                .await;

            runner_on(&server)
                .execute(&step_config, &make_ctx(&stack))
                .await;

            let req = &server.received_requests().await.unwrap()[0];
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["durationSecs"], expected);
        }
    }
}
