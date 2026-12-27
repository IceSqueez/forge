use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::PlatformError;
use forge_registry::{RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant};
use futures::future::BoxFuture;

use super::step_failure;
use crate::api::channel::KickChannel;
use crate::vocabulary::sub_action_ids;
use crate::vocabulary::variables;

pub(crate) struct LookupStreamStatsRunner {
    client: Arc<KickChannel>,
    token_source: Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
}

impl LookupStreamStatsRunner {
    pub(crate) fn new(
        client: Arc<KickChannel>,
        token_source: Arc<
            dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync,
        >,
    ) -> Self {
        Self {
            client,
            token_source,
        }
    }
}

impl StepCatalogEntry for LookupStreamStatsRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Stream Stats"
    }
    fn summary(&self) -> &str {
        "Fetches live stream details for your own Kick channel."
    }
    fn search_text(&self) -> &str {
        "kick stream stats viewer count started category live"
    }
    fn icon_name(&self) -> &str {
        "chart-line"
    }
}

#[async_trait]
impl SubActionRunner for LookupStreamStatsRunner {
    fn id(&self) -> &str {
        sub_action_ids::LOOKUP_STREAM_STATS
    }

    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let token = match (self.token_source)().await {
            Ok(token) => token,
            Err(e) => {
                return (timer.failed(step_failure::token_failed(&e)), None);
            }
        };
        match self.client.get_channel(&token).await {
            Ok(snapshot) => {
                let mut stack = ctx
                    .arg_stack
                    .clone()
                    .set(
                        variables::stream_stats::IS_LIVE.to_owned(),
                        Variant::Bool(snapshot.is_live),
                    )
                    .set(
                        variables::stream_stats::VIEWER_COUNT.to_owned(),
                        Variant::Int(i64::try_from(snapshot.viewer_count).unwrap_or(i64::MAX)),
                    );
                if let Some(started) = forge_platform_core::timestamp_variant(snapshot.started_at) {
                    stack = stack.set(variables::stream_stats::STARTED_AT.to_owned(), started);
                }
                if let Some(category_id) = snapshot.category_id {
                    stack = stack.set(
                        variables::stream_stats::CATEGORY_ID.to_owned(),
                        Variant::Int(i64::try_from(category_id).unwrap_or(i64::MAX)),
                    );
                }
                let stack = stack
                    .set(
                        variables::stream_stats::CATEGORY_NAME.to_owned(),
                        Variant::String(snapshot.category_name),
                    )
                    .set(
                        variables::stream_stats::STREAM_TITLE.to_owned(),
                        Variant::String(snapshot.stream_title),
                    );
                (timer.success(), Some(stack))
            }
            Err(e) => (timer.failed(step_failure::failed(&e)), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{make_ctx, token_source};
    use forge_types::SubActionOutcome;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn runner_on(server: &MockServer) -> LookupStreamStatsRunner {
        let channel = KickChannel::new(crate::test_support::api_at(&server.uri()));
        LookupStreamStatsRunner::new(Arc::new(channel), token_source())
    }

    async fn lookup(response: ResponseTemplate) -> (SubActionOutcome, Option<ArgStack>) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/channels"))
            .respond_with(response)
            .mount(&server)
            .await;

        let stack = ArgStack::new();
        let (telemetry, produced) = runner_on(&server)
            .execute(&BTreeMap::new(), &make_ctx(&stack))
            .await;
        (telemetry.outcome, produced)
    }

    async fn lookup_row(row: serde_json::Value) -> ArgStack {
        let (outcome, produced) = lookup(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(serde_json::json!({ "data": [row] })),
        )
        .await;
        assert_eq!(outcome, SubActionOutcome::Success);
        produced.unwrap()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn publishes_channel_stats() {
            let produced = lookup_row(serde_json::json!({
                "broadcaster_user_id": 1,
                "stream_title": "Marathon",
                "category": {"id": 9, "name": "Retro"},
                "stream": {
                    "is_live": true,
                    "viewer_count": 1200,
                    "start_time": "2026-07-25T09:00:00Z"
                }
            }))
            .await;

            assert_eq!(
                [
                    produced.get("kick.stream.is_live"),
                    produced.get("kick.stream.viewer_count"),
                    produced.get("kick.stream.started_at"),
                    produced.get("kick.stream.category_id"),
                ],
                [
                    Some(&Variant::Bool(true)),
                    Some(&Variant::Int(1200)),
                    Some(&Variant::Datetime(forge_test_support::instant(
                        "2026-07-25T09:00:00Z"
                    ))),
                    Some(&Variant::Int(9)),
                ]
            );
        }

        #[tokio::test]
        async fn publishes_false_live_flag_when_offline() {
            let produced = lookup_row(
                serde_json::json!({ "broadcaster_user_id": 1, "stream_title": "Offline" }),
            )
            .await;

            assert_eq!(
                produced.get("kick.stream.is_live"),
                Some(&Variant::Bool(false))
            );
        }

        #[rstest]
        #[case::null(serde_json::json!({ "is_live": true, "viewer_count": 5, "start_time": null }))]
        #[case::offline_blank(serde_json::json!({ "is_live": false, "viewer_count": 0, "start_time": "" }))]
        #[case::absent(serde_json::json!({ "is_live": true, "viewer_count": 5 }))]
        #[case::unreadable(serde_json::json!({ "is_live": true, "viewer_count": 5, "start_time": "soon" }))]
        #[tokio::test]
        async fn omits_only_started_at_when_start_time_is_unusable(
            #[case] stream: serde_json::Value,
        ) {
            let produced = lookup_row(serde_json::json!({
                "broadcaster_user_id": 1,
                "stream_title": "t",
                "category": {"id": 9, "name": "Retro"},
                "stream": stream
            }))
            .await;

            assert_eq!(
                (
                    produced.get("kick.stream.started_at"),
                    produced.get("kick.stream.category_id")
                ),
                (None, Some(&Variant::Int(9)))
            );
        }

        #[rstest]
        #[case::missing(serde_json::json!({"name": "Retro"}))]
        #[case::null(serde_json::json!({"id": null, "name": "Retro"}))]
        #[tokio::test]
        async fn omits_only_category_id_when_id_is_absent(#[case] category: serde_json::Value) {
            let produced =
                lookup_row(serde_json::json!({ "broadcaster_user_id": 1, "category": category }))
                    .await;

            assert_eq!(
                (
                    produced.get("kick.stream.category_id"),
                    produced.get("kick.stream.category_name")
                ),
                (None, Some(&Variant::String("Retro".to_owned())))
            );
        }

        #[tokio::test]
        async fn fails_without_arg_stack_on_upstream_error() {
            let (outcome, produced) = lookup(
                ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                    .set_body_string("boom"),
            )
            .await;

            assert!(matches!(outcome, SubActionOutcome::Failed(_)));
            assert!(produced.is_none());
        }
    }
}
