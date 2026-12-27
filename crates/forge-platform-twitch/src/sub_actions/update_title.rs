use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    BoundedTextField, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const MAX_TITLE_CHARS: i64 = 140;

const TITLE: BoundedTextField = BoundedTextField {
    key: config_keys::TITLE,
    label: "Title",
    editor: TextEditor::Area,
    default: "",
    required: true,
    length: ValueBounds {
        min: None,
        max: Some(MAX_TITLE_CHARS),
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TITLE]);

pub(crate) struct UpdateTitleRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl UpdateTitleRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn apply(&self, title: &str) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = HelixRequest::new(HelixMethod::Patch, "/helix/channels")
            .query("broadcaster_id", user_id)
            .body(serde_json::json!({ "title": title }));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for UpdateTitleRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Update Stream Title"
    }
    fn summary(&self) -> &str {
        "Updates the broadcaster's stream title."
    }
    fn search_text(&self) -> &str {
        "twitch channel title stream update broadcast"
    }
    fn icon_name(&self) -> &str {
        "pencil"
    }
}

#[async_trait]
impl SubActionRunner for UpdateTitleRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_UPDATE_TITLE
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
        let title = match TITLE.read(config, ctx.arg_stack) {
            Ok(title) => title,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(&title).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, UpdateTitleRunner) {
        crate::test_support::runner_with(vec![response], UpdateTitleRunner::new)
    }

    fn cfg(title: &str) -> SubActionConfig {
        BTreeMap::from([("title".to_owned(), Variant::String(title.to_owned()))])
    }

    fn title_of(chars: i64) -> String {
        "a".repeat(usize::try_from(chars).unwrap())
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_interpolated_title_for_self_broadcaster() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
            let stack = ArgStack::new().set("game".to_owned(), Variant::String("chess".to_owned()));

            let (telemetry, output) = runner
                .execute(&cfg("Playing %game%"), &make_ctx(&stack))
                .await;

            assert_eq!(
                (telemetry.outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query, request.body),
                (
                    HelixMethod::Patch,
                    "/helix/channels",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    Some(serde_json::json!({ "title": "Playing chess" }))
                )
            );
        }

        #[rstest]
        #[case::at_limit(MAX_TITLE_CHARS, true)]
        #[case::over_limit(MAX_TITLE_CHARS + 1, false)]
        #[tokio::test]
        async fn sends_only_within_limit(#[case] chars: i64, #[case] sent: bool) {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, _) = runner
                .execute(&cfg(&title_of(chars)), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                (
                    telemetry.outcome == SubActionOutcome::Success,
                    transport.call_count()
                ),
                (sent, usize::from(sent))
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::at_limit(cfg(&title_of(MAX_TITLE_CHARS)), true)]
        #[case::over_limit(cfg(&title_of(MAX_TITLE_CHARS + 1)), false)]
        #[case::missing(BTreeMap::new(), false)]
        fn accepts_config(#[case] stored: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&stored).is_ok(), accepted);
        }
    }
}
