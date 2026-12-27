use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::step_failure;
use crate::broadcast::stream_metadata::YouTubeStreamMetadata;
use crate::vocabulary::{config_keys, sub_action_ids};

const DESCRIPTION: TextField = TextField {
    key: config_keys::DESCRIPTION,
    label: "Description",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&DESCRIPTION]);

pub(crate) struct UpdateDescriptionRunner {
    metadata: Arc<YouTubeStreamMetadata>,
}

impl UpdateDescriptionRunner {
    pub(crate) fn new(metadata: Arc<YouTubeStreamMetadata>) -> Self {
        Self { metadata }
    }
}

impl StepCatalogEntry for UpdateDescriptionRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Update Stream Description"
    }
    fn summary(&self) -> &str {
        "Sets the description of the active YouTube broadcast."
    }
    fn search_text(&self) -> &str {
        "youtube stream broadcast description metadata"
    }
    fn icon_name(&self) -> &str {
        "edit"
    }
}

#[async_trait]
impl SubActionRunner for UpdateDescriptionRunner {
    fn id(&self) -> &str {
        sub_action_ids::STREAM_UPDATE_DESCRIPTION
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
        let description = match DESCRIPTION.read(config, ctx.arg_stack) {
            Ok(description) => description,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let outcome = step_failure::outcome(&self.metadata.set_description(&description).await);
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
    use forge_types::SubActionOutcome;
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
        Arc::new(|| Box::pin(async { Ok("test-token".to_owned()) }))
    }

    fn runner_on(server: &MockServer) -> UpdateDescriptionRunner {
        let handle = ActiveBroadcastIdHandle::new();
        handle.set(Some("vid-1".to_owned()));
        let meta = YouTubeStreamMetadata::new(
            crate::endpoints_test_support::data_api_at(&server.uri()),
            token_source(),
            handle,
        );
        UpdateDescriptionRunner::new(Arc::new(meta))
    }

    fn config(value: &str) -> SubActionConfig {
        BTreeMap::from([("description".to_owned(), Variant::String(value.to_owned()))])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn puts_interpolated_description() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/videos"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                        "items": [{ "id": "vid-1", "snippet": {}, "status": {} }]
                    })),
                )
                .mount(&server)
                .await;
            Mock::given(method("PUT"))
                .and(path("/videos"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(json!({"kind": "x"})),
                )
                .mount(&server)
                .await;

            let runner = runner_on(&server);
            let stack = ArgStack::new().set("tag".to_owned(), Variant::String("#live".to_owned()));

            let (telemetry, _) = runner
                .execute(&config("Today %tag%"), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let reqs = server.received_requests().await.unwrap();
            let put = reqs.iter().find(|r| r.method.as_str() == "PUT").unwrap();
            let body: serde_json::Value = serde_json::from_slice(&put.body).unwrap();
            assert_eq!(body["snippet"]["description"], "Today #live");
        }

        #[tokio::test]
        async fn fails_without_request_when_description_interpolates_to_empty() {
            let server = MockServer::start().await;
            let runner = runner_on(&server);
            let stack = ArgStack::new().set("x".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner.execute(&config("%x%"), &make_ctx(&stack)).await;

            assert_eq!(
                telemetry.outcome,
                crate::sub_actions::rejected_config(
                    &telemetry.kind,
                    forge_registry::ConfigProblem::field(
                        crate::vocabulary::config_keys::DESCRIPTION,
                        forge_registry::ConfigReason::Required
                    )
                )
            );
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "empty description must not reach the transport"
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::valid(config("A description"), true)]
        #[case::empty(config(""), false)]
        #[case::missing(BTreeMap::new(), false)]
        fn requires_non_empty_description(#[case] cfg: SubActionConfig, #[case] expect_ok: bool) {
            let meta = YouTubeStreamMetadata::new(
                crate::endpoints_test_support::data_api_at("http://127.0.0.1:0"),
                token_source(),
                ActiveBroadcastIdHandle::new(),
            );
            let runner = UpdateDescriptionRunner::new(Arc::new(meta));
            assert_eq!(runner.validate_config(&cfg).is_ok(), expect_ok);
        }
    }
}
