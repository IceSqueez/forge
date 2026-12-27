use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::PlatformError;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, Interpolation, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};
use futures::future::BoxFuture;

use super::field_kinds::{Blankable, CommaListField, WholeNumberField, non_empty, stores_blank};
use super::step_failure;
use crate::api::channel::KickChannel;
use crate::vocabulary::messages;
use crate::vocabulary::{config_keys, sub_action_ids};

const MAX_TAGS: usize = 10;
const KEEP_CURRENT_HINT: &str = "Leave empty to keep current";

const TITLE: TextField = TextField {
    key: config_keys::TITLE,
    label: "Stream Title",
    editor: TextEditor::Line {
        placeholder: KEEP_CURRENT_HINT,
    },
    default: "",
    required: false,
};

const CATEGORY_ID: Blankable<WholeNumberField> = Blankable(WholeNumberField {
    key: config_keys::CATEGORY_ID,
    label: "Category ID",
    placeholder: KEEP_CURRENT_HINT,
    bounds: ValueBounds::UNBOUNDED,
});

const TAGS: CommaListField = CommaListField {
    key: config_keys::TAGS,
    label: "Tags (comma-separated, max 10)",
    placeholder: KEEP_CURRENT_HINT,
    default: "",
    max_items: MAX_TAGS,
    required: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TITLE, &CATEGORY_ID, &TAGS]);

struct ChannelUpdate {
    title: Option<String>,
    category_id: Option<u64>,
    tags: Option<Vec<String>>,
}

impl ChannelUpdate {
    fn is_empty(&self) -> bool {
        self.title.is_none() && self.category_id.is_none() && self.tags.is_none()
    }
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<ChannelUpdate, ConfigProblem> {
    let tags = TAGS.read(config, args)?;
    Ok(ChannelUpdate {
        title: non_empty(TITLE.read(config, args)?),
        category_id: CATEGORY_ID.read(config, args)?,
        tags: (!tags.is_empty()).then_some(tags),
    })
}

pub(crate) struct UpdateInfoRunner {
    client: Arc<KickChannel>,
    token_source: Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
}

impl UpdateInfoRunner {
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

impl StepCatalogEntry for UpdateInfoRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Update Channel Info"
    }
    fn summary(&self) -> &str {
        "Updates stream title, category, or tags on the Kick channel. Requires channel:write scope."
    }
    fn search_text(&self) -> &str {
        "kick channel update title category tags stream info"
    }
    fn icon_name(&self) -> &str {
        "edit"
    }
}

#[async_trait]
impl SubActionRunner for UpdateInfoRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_UPDATE_INFO
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        _interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        let updatable = [
            config_keys::TITLE,
            config_keys::CATEGORY_ID,
            config_keys::TAGS,
        ];
        if updatable.iter().all(|key| stores_blank(config, key)) {
            Err(ConfigProblem::whole(ConfigReason::any_of(updatable)))
        } else {
            Ok(())
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let update = match read_config(config, ctx.arg_stack) {
            Ok(update) => update,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        if update.is_empty() {
            return (timer.failed(messages::nothing_to_update().into()), None);
        }

        let outcome = match (self.token_source)().await {
            Err(e) => SubActionOutcome::Failed(step_failure::token_failed(&e)),
            Ok(token) => step_failure::outcome(
                &self
                    .client
                    .update_info(&token, update.title, update.category_id, update.tags)
                    .await,
            ),
        };
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{make_ctx, token_source};

    use forge_registry::RegistryError;
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn runner_on(server: &MockServer) -> UpdateInfoRunner {
        let client = KickChannel::new(crate::test_support::api_at(&server.uri()));
        UpdateInfoRunner::new(Arc::new(client), token_source())
    }

    fn runner_offline() -> UpdateInfoRunner {
        let client = KickChannel::new(crate::test_support::unreachable_api());
        UpdateInfoRunner::new(Arc::new(client), token_source())
    }

    fn config(title: &str, category: &str, tags: &str) -> SubActionConfig {
        BTreeMap::from([
            ("title".to_owned(), Variant::String(title.to_owned())),
            (
                "category_id".to_owned(),
                Variant::String(category.to_owned()),
            ),
            ("tags".to_owned(), Variant::String(tags.to_owned())),
        ])
    }

    fn tags(count: usize) -> String {
        (1..=count)
            .map(|n| format!("t{n}"))
            .collect::<Vec<_>>()
            .join(",")
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_interpolated_title_only() {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .and(path("/channels"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .expect(1)
                .mount(&server)
                .await;

            let runner = runner_on(&server);
            let stack = ArgStack::new().set("g".to_owned(), Variant::String("Rust".to_owned()));

            let (telemetry, _) = runner
                .execute(&config("Live %g%", "", ""), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let requests = server.received_requests().await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
            assert_eq!(body["stream_title"], "Live Rust");
        }

        #[tokio::test]
        async fn fails_without_request_for_non_numeric_category() {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;

            let runner = runner_on(&server);
            let stack = ArgStack::new();

            let (telemetry, _) = runner
                .execute(&config("", "not-a-number", ""), &make_ctx(&stack))
                .await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "a non-numeric category id must fail before any HTTP call"
            );
        }

        #[tokio::test]
        async fn fails_without_request_when_tags_exceed_cap() {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;

            let runner = runner_on(&server);
            let stack = ArgStack::new();
            let eleven = tags(11);

            let (telemetry, _) = runner
                .execute(&config("", "", &eleven), &make_ctx(&stack))
                .await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "the runtime tag-overflow guard must short-circuit before any HTTP call"
            );
        }

        #[tokio::test]
        async fn fails_with_nothing_to_update_when_all_fields_resolve_empty() {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;

            let runner = runner_on(&server);
            let stack = ArgStack::new().set("x".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner
                .execute(&config("%x%", "%x%", "%x%"), &make_ctx(&stack))
                .await;

            assert!(
                matches!(&telemetry.outcome, SubActionOutcome::Failed(reason)
                if reason.code_or_text() == "kick.nothing_to_update")
            );
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "an all-empty resolved config must not reach the transport"
            );
        }
    }

    mod validate_config {
        use super::*;

        #[test]
        fn asks_for_any_field_when_all_are_empty() {
            assert_eq!(
                runner_offline()
                    .validate_config(&config("", "", ""))
                    .err()
                    .map(RegistryError::into_config_problem),
                Some(forge_registry::ConfigProblem::whole(ConfigReason::any_of(
                    ["title", "category_id", "tags",]
                )))
            );
        }

        #[rstest]
        #[case::only_title(config("t", "", ""))]
        #[case::only_category(config("", "1", ""))]
        #[case::only_tags(config("", "", "a,b"))]
        fn accepts_single_field(#[case] cfg: SubActionConfig) {
            assert!(runner_offline().validate_config(&cfg).is_ok());
        }

        #[rstest]
        #[case::at_limit(10, None)]
        #[case::one_over_limit(
            11,
            Some(forge_registry::ConfigProblem::field(
                "tags",
                ConfigReason::CountOutOfRange(ValueBounds::at_most(10)),
            ))
        )]
        fn caps_tags_at_limit(
            #[case] count: usize,
            #[case] expected: Option<forge_registry::ConfigProblem>,
        ) {
            assert_eq!(
                runner_offline()
                    .validate_config(&config("", "", &tags(count)))
                    .err()
                    .map(RegistryError::into_config_problem),
                expected
            );
        }
    }
}
