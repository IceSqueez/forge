use crate::vocabulary::labels;
use forge_types::{MessageCode, SubActionConfig};
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigChoice, ConfigReason, ConfigSpec, FieldLiteral, FormField, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionTelemetry, Variant};

use super::step_failure;
use crate::broadcast::stream_metadata::YouTubeStreamMetadata;
use crate::vocabulary::{config_keys, sub_action_ids};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrivacyStatus {
    Public,
    Unlisted,
    Private,
}

impl PrivacyStatus {
    pub(crate) fn label(self) -> MessageCode {
        match self {
            Self::Public => labels::PUBLIC,
            Self::Unlisted => labels::UNLISTED,
            Self::Private => labels::PRIVATE,
        }
    }
}

impl ConfigChoice for PrivacyStatus {
    const ALL: &'static [Self] = &[Self::Public, Self::Unlisted, Self::Private];
    const WIRE_NAMES: &'static [&'static str] = &["public", "unlisted", "private"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Unlisted => "unlisted",
            Self::Private => "private",
        }
    }
}

struct PrivacyStatusField;

const PRIVACY_STATUS: PrivacyStatusField = PrivacyStatusField;

fn unknown_privacy() -> ConfigReason {
    ConfigReason::choices(PrivacyStatus::WIRE_NAMES.iter().copied())
}

impl TypedField for PrivacyStatusField {
    type Value = PrivacyStatus;

    fn key(&self) -> &'static str {
        config_keys::PRIVACY_STATUS
    }

    fn form_field(&self) -> FormField {
        FormField::Select {
            key: config_keys::PRIVACY_STATUS,
            label: "Privacy",
            options: PrivacyStatus::WIRE_NAMES,
        }
    }

    fn default_value(&self) -> Variant {
        Variant::String(PrivacyStatus::Public.wire_name().to_owned())
    }

    fn literal<'a>(
        &self,
        value: &'a Variant,
    ) -> Result<FieldLiteral<'a, PrivacyStatus>, ConfigReason> {
        let Variant::String(text) = value else {
            return Err(unknown_privacy());
        };
        match FieldLiteral::of_text(text) {
            Some(template) => Ok(template),
            None => self.parse_text(text).map(FieldLiteral::Value),
        }
    }

    fn parse_text(&self, text: &str) -> Result<PrivacyStatus, ConfigReason> {
        PrivacyStatus::parse(text).ok_or_else(unknown_privacy)
    }
}

const CONFIG: ConfigSpec = ConfigSpec::new(&[&PRIVACY_STATUS]);

pub(crate) struct UpdatePrivacyRunner {
    metadata: Arc<YouTubeStreamMetadata>,
}

impl UpdatePrivacyRunner {
    pub(crate) fn new(metadata: Arc<YouTubeStreamMetadata>) -> Self {
        Self { metadata }
    }
}

impl StepCatalogEntry for UpdatePrivacyRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Update Stream Privacy"
    }
    fn summary(&self) -> &str {
        "Sets the privacy status of the active YouTube broadcast."
    }
    fn search_text(&self) -> &str {
        "youtube stream broadcast privacy public unlisted private visibility metadata"
    }
    fn icon_name(&self) -> &str {
        "eye"
    }
}

#[async_trait]
impl SubActionRunner for UpdatePrivacyRunner {
    fn id(&self) -> &str {
        sub_action_ids::STREAM_UPDATE_PRIVACY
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
        let privacy_status = match PRIVACY_STATUS.read(config, ctx.arg_stack) {
            Ok(privacy_status) => privacy_status,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome =
            step_failure::outcome(&self.metadata.set_privacy(privacy_status.wire_name()).await);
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
    use forge_registry::RegistryError;
    use forge_types::SubActionOutcome;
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

    fn runner_on(server: &MockServer) -> UpdatePrivacyRunner {
        let handle = ActiveBroadcastIdHandle::new();
        handle.set(Some("vid-1".to_owned()));
        let meta = YouTubeStreamMetadata::new(
            crate::endpoints_test_support::data_api_at(&server.uri()),
            token_source(),
            handle,
        );
        UpdatePrivacyRunner::new(Arc::new(meta))
    }

    fn config(value: &str) -> SubActionConfig {
        BTreeMap::from([(
            "privacy_status".to_owned(),
            Variant::String(value.to_owned()),
        )])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn puts_interpolated_privacy_status() {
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
            let stack =
                ArgStack::new().set("vis".to_owned(), Variant::String("unlisted".to_owned()));

            let (telemetry, _) = runner.execute(&config("%vis%"), &make_ctx(&stack)).await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let reqs = server.received_requests().await.unwrap();
            let put = reqs.iter().find(|r| r.method.as_str() == "PUT").unwrap();
            let body: serde_json::Value = serde_json::from_slice(&put.body).unwrap();
            assert_eq!(body["status"]["privacyStatus"], "unlisted");
        }

        #[tokio::test]
        async fn sets_public_when_privacy_status_is_missing() {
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

            let (telemetry, _) = runner_on(&server)
                .execute(&BTreeMap::new(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let reqs = server.received_requests().await.unwrap();
            let put = reqs.iter().find(|r| r.method.as_str() == "PUT").unwrap();
            let body: serde_json::Value = serde_json::from_slice(&put.body).unwrap();
            assert_eq!(body["status"]["privacyStatus"], "public");
        }

        #[tokio::test]
        async fn fails_without_request_when_privacy_interpolates_to_empty() {
            let server = MockServer::start().await;
            let runner = runner_on(&server);
            let stack = ArgStack::new().set("x".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner.execute(&config("%x%"), &make_ctx(&stack)).await;

            assert_eq!(
                telemetry.outcome,
                crate::sub_actions::rejected_config(
                    &telemetry.kind,
                    forge_registry::ConfigProblem::field(
                        crate::vocabulary::config_keys::PRIVACY_STATUS,
                        unknown_privacy()
                    )
                )
            );
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "empty privacy status must not reach the transport"
            );
        }
    }

    mod validate_config {
        use super::*;

        fn validating_runner() -> UpdatePrivacyRunner {
            let meta = YouTubeStreamMetadata::new(
                crate::endpoints_test_support::data_api_at("http://127.0.0.1:0"),
                token_source(),
                ActiveBroadcastIdHandle::new(),
            );
            UpdatePrivacyRunner::new(Arc::new(meta))
        }

        #[rstest]
        #[case::public(config("public"))]
        #[case::unlisted(config("unlisted"))]
        #[case::private(config("private"))]
        #[case::missing_defaults_public(BTreeMap::new())]
        fn accepts_offered_privacy_value(#[case] cfg: SubActionConfig) {
            assert!(validating_runner().validate_config(&cfg).is_ok());
        }

        #[rstest]
        #[case::off_enum(config("hidden"))]
        #[case::empty(config(""))]
        #[case::non_string(BTreeMap::from([("privacy_status".to_owned(), Variant::Int(1))]))]
        fn lists_offered_choices_when_value_is_invalid(#[case] cfg: SubActionConfig) {
            assert_eq!(
                validating_runner()
                    .validate_config(&cfg)
                    .err()
                    .map(RegistryError::into_config_problem),
                Some(forge_registry::ConfigProblem::field(
                    "privacy_status",
                    ConfigReason::choices(["public", "unlisted", "private"]),
                ))
            );
        }
    }
}
