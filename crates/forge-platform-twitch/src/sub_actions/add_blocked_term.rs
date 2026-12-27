use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    BoundedTextField, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const MIN_TERM_CHARS: i64 = 2;
const MAX_TERM_CHARS: i64 = 500;

const TEXT: BoundedTextField = BoundedTextField {
    key: config_keys::TEXT,
    label: "Term to block",
    editor: TextEditor::Line {
        placeholder: "word or phrase (2-500 characters)",
    },
    default: "",
    required: true,
    length: ValueBounds {
        min: Some(MIN_TERM_CHARS),
        max: Some(MAX_TERM_CHARS),
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TEXT]);

pub(crate) struct AddBlockedTermRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl AddBlockedTermRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }
}

impl StepCatalogEntry for AddBlockedTermRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Add Blocked Term"
    }
    fn summary(&self) -> &str {
        "Adds a word or phrase to the AutoMod blocked terms list."
    }
    fn search_text(&self) -> &str {
        "twitch automod blocked term add ban word phrase moderation"
    }
    fn icon_name(&self) -> &str {
        "slash"
    }
}

#[async_trait]
impl SubActionRunner for AddBlockedTermRunner {
    fn id(&self) -> &str {
        sub_action_ids::AUTOMOD_ADD_BLOCKED_TERM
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
        let text = match TEXT.read(config, ctx.arg_stack) {
            Ok(text) => text,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        match post_blocked_term(&self.transport, &self.identity, &text).await {
            Ok(term_id) => {
                let output_stack = ctx
                    .arg_stack
                    .clone()
                    .set("blocked_term.id".to_owned(), Variant::String(term_id));
                (timer.success(), Some(output_stack))
            }
            Err(outcome) => (timer.finish(outcome), None),
        }
    }
}

async fn post_blocked_term(
    transport: &Arc<dyn HelixTransport>,
    identity: &Arc<SelfIdentity>,
    text: &str,
) -> Result<String, SubActionOutcome> {
    let user_id = identity
        .user_id()
        .await
        .map_err(|e| step_failure::failed(&e))?;
    let request = HelixRequest::new(HelixMethod::Post, "/helix/moderation/blocked_terms")
        .query("broadcaster_id", user_id.clone())
        .query("moderator_id", user_id)
        .body(serde_json::json!({ "text": text }));
    let resp = transport
        .execute(request)
        .await
        .map_err(|e| step_failure::failed(&e))?;
    resp["data"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|r| r["id"].as_str())
        .map(|s| s.to_owned())
        .ok_or_else(|| SubActionOutcome::Failed(messages::empty_response().into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn term_payload(id: &str) -> serde_json::Value {
        serde_json::json!({ "data": [{ "id": id, "text": "ignored" }] })
    }

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, AddBlockedTermRunner) {
        crate::test_support::runner_with(vec![response], AddBlockedTermRunner::new)
    }

    fn cfg(text: &str) -> SubActionConfig {
        BTreeMap::from([("text".to_owned(), Variant::String(text.to_owned()))])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_term_as_self_moderator() {
            let (transport, runner) = runner_with(Ok(term_payload("bt42")));

            let (telemetry, _) = runner
                .execute(&cfg("badword"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.request(0);
            let mut query = request.query.clone();
            query.sort();
            assert_eq!(
                (request.method, request.path, query, request.body),
                (
                    HelixMethod::Post,
                    "/helix/moderation/blocked_terms",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ],
                    Some(serde_json::json!({ "text": "badword" }))
                )
            );
        }

        #[tokio::test]
        async fn pushes_blocked_term_id() {
            let (_transport, runner) = runner_with(Ok(term_payload("bt42")));

            let (_, output) = runner
                .execute(&cfg("badword"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                output.unwrap().get("blocked_term.id"),
                Some(&Variant::String("bt42".to_owned()))
            );
        }

        #[tokio::test]
        async fn interpolates_text() {
            let (transport, runner) = runner_with(Ok(term_payload("bt1")));
            let stack = ArgStack::new().set(
                "user.name".to_owned(),
                Variant::String("spammer".to_owned()),
            );

            runner.execute(&cfg("%user.name%"), &make_ctx(&stack)).await;

            assert_eq!(
                transport.request(0).body,
                Some(serde_json::json!({ "text": "spammer" }))
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::under_minimum("a".repeat(MIN_TERM_CHARS as usize - 1), false)]
        #[case::at_minimum("a".repeat(MIN_TERM_CHARS as usize), true)]
        #[case::at_maximum("a".repeat(MAX_TERM_CHARS as usize), true)]
        #[case::over_maximum("a".repeat(MAX_TERM_CHARS as usize + 1), false)]
        #[case::multibyte_at_maximum("я".repeat(MAX_TERM_CHARS as usize), true)]
        #[case::multibyte_over_maximum("я".repeat(MAX_TERM_CHARS as usize + 1), false)]
        fn accepts_text_length(#[case] text: String, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&cfg(&text)).is_ok(), accepted);
        }
    }
}
