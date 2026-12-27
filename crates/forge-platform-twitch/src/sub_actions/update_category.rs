use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, Interpolation, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionConfigExt, SubActionRunner, TextEditor, TextField,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const CATEGORY_ID: TextField = TextField {
    key: config_keys::CATEGORY_ID,
    label: "Category ID",
    editor: TextEditor::Line {
        placeholder: "e.g. 509658",
    },
    default: "",
    required: false,
};

const CATEGORY_NAME: TextField = TextField {
    key: config_keys::CATEGORY_NAME,
    label: "Category Name",
    editor: TextEditor::Line {
        placeholder: "e.g. Just Chatting",
    },
    default: "",
    required: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&CATEGORY_ID, &CATEGORY_NAME]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String), ConfigProblem> {
    Ok((
        CATEGORY_ID.read(config, args)?,
        CATEGORY_NAME.read(config, args)?,
    ))
}

pub(crate) struct UpdateCategoryRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl UpdateCategoryRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn resolve_category_id(&self, category_name: &str) -> Result<String, SubActionOutcome> {
        let request =
            HelixRequest::new(HelixMethod::Get, "/helix/games").query("name", category_name);
        let resp = self
            .transport
            .execute(request)
            .await
            .map_err(|e| step_failure::failed(&e))?;
        resp["data"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|game| game["id"].as_str())
            .map(str::to_owned)
            .ok_or_else(|| {
                SubActionOutcome::Failed(messages::category_not_found(category_name).into())
            })
    }

    async fn apply(&self, category_id: &str, category_name: &str) -> SubActionOutcome {
        let category_id = category_id.trim();
        let category_name = category_name.trim();
        if category_id.is_empty() && category_name.is_empty() {
            return SubActionOutcome::Failed(messages::category_empty().into());
        }
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let category_id = if category_id.is_empty() {
            match self.resolve_category_id(category_name).await {
                Ok(id) => id,
                Err(outcome) => return outcome,
            }
        } else {
            category_id.to_owned()
        };
        let request = HelixRequest::new(HelixMethod::Patch, "/helix/channels")
            .query("broadcaster_id", user_id)
            .body(serde_json::json!({ "game_id": category_id }));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for UpdateCategoryRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Update Stream Category"
    }
    fn summary(&self) -> &str {
        "Changes the broadcaster's game/category by its Helix game_id or exact category name."
    }
    fn search_text(&self) -> &str {
        "twitch channel category game update broadcast"
    }
    fn icon_name(&self) -> &str {
        "game-controller"
    }
}

#[async_trait]
impl SubActionRunner for UpdateCategoryRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_UPDATE_CATEGORY
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        _interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        if config.str_nonempty(CATEGORY_ID.key).is_some()
            || config.str_nonempty(CATEGORY_NAME.key).is_some()
        {
            return Ok(());
        }
        Err(ConfigProblem::field(
            CATEGORY_ID.key,
            ConfigReason::Required,
        ))
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (category_id, category_name) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (
            timer.finish(self.apply(&category_id, &category_name).await),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, assert_failed_with_code, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
    ) -> (Arc<MockTransport>, UpdateCategoryRunner) {
        crate::test_support::runner_with(responses, UpdateCategoryRunner::new)
    }

    fn cfg(pairs: &[(&str, &str)]) -> SubActionConfig {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Variant::String((*v).to_owned())))
            .collect()
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_game_id_for_self_broadcaster() {
            let (transport, runner) = runner_with(vec![Ok(serde_json::Value::Null)]);

            let (telemetry, output) = runner
                .execute(
                    &cfg(&[
                        ("category_id", "509658"),
                        ("category_name", "Just Chatting"),
                    ]),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert_eq!(
                (telemetry.outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = transport.request(0);
            assert_eq!(
                (
                    transport.call_count(),
                    request.method,
                    request.path,
                    request.query,
                    request.body
                ),
                (
                    1,
                    HelixMethod::Patch,
                    "/helix/channels",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    Some(serde_json::json!({ "game_id": "509658" }))
                )
            );
        }

        #[tokio::test]
        async fn interpolates_category_id() {
            let (transport, runner) = runner_with(vec![Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set("gid".to_owned(), Variant::String("12345".to_owned()));

            runner
                .execute(&cfg(&[("category_id", "%gid%")]), &make_ctx(&stack))
                .await;

            assert_eq!(
                transport.request(0).body,
                Some(serde_json::json!({ "game_id": "12345" }))
            );
        }

        #[rstest]
        #[case::empty_id(cfg(&[("category_id", "")]))]
        #[case::blank_id_with_blank_name(cfg(&[("category_id", "  "), ("category_name", " ")]))]
        #[tokio::test]
        async fn fails_without_request_when_category_blank(#[case] stored: SubActionConfig) {
            let (transport, runner) = runner_with(vec![Ok(serde_json::Value::Null)]);

            let (telemetry, _) = runner.execute(&stored, &make_ctx(&ArgStack::new())).await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert_eq!(transport.call_count(), 0);
        }

        #[tokio::test]
        async fn looks_up_category_name() {
            let (transport, runner) = runner_with(vec![
                Ok(serde_json::json!({ "data": [{ "id": "509658", "name": "Just Chatting" }] })),
                Ok(serde_json::Value::Null),
            ]);

            runner
                .execute(
                    &cfg(&[("category_name", "Just Chatting")]),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            let lookup = transport.request(0);
            assert_eq!(
                (lookup.method, lookup.path, lookup.query),
                (
                    HelixMethod::Get,
                    "/helix/games",
                    vec![("name".to_owned(), "Just Chatting".to_owned())]
                )
            );
        }

        #[tokio::test]
        async fn patches_looked_up_game_id() {
            let (transport, runner) = runner_with(vec![
                Ok(serde_json::json!({ "data": [{ "id": "509658", "name": "Just Chatting" }] })),
                Ok(serde_json::Value::Null),
            ]);

            let (telemetry, _) = runner
                .execute(
                    &cfg(&[("category_name", "Just Chatting")]),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let patch = transport.request(1);
            assert_eq!(
                (patch.path, patch.body),
                (
                    "/helix/channels",
                    Some(serde_json::json!({ "game_id": "509658" }))
                )
            );
        }

        #[tokio::test]
        async fn fails_without_patch_on_unknown_category_name() {
            let (transport, runner) = runner_with(vec![Ok(serde_json::json!({ "data": [] }))]);

            let (telemetry, _) = runner
                .execute(
                    &cfg(&[("category_name", "No Such Game")]),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert_failed_with_code(&telemetry.outcome, "twitch.category_not_found");
            assert_eq!(transport.call_count(), 1);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::id(cfg(&[("category_id", "509658")]), true)]
        #[case::name_only(cfg(&[("category_id", ""), ("category_name", "Just Chatting")]), true)]
        #[case::empty_id(cfg(&[("category_id", "")]), false)]
        #[case::both_empty(cfg(&[("category_id", ""), ("category_name", "")]), false)]
        #[case::missing(BTreeMap::new(), false)]
        fn requires_category_id_or_name(#[case] stored: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Vec::new());

            assert_eq!(runner.validate_config(&stored).is_ok(), accepted);
        }
    }
}
