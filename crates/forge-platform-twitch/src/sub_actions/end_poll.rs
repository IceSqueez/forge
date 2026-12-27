use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const POLL_ID_TEMPLATE: &str = "%poll.id%";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PollEndStatus {
    Terminated,
    Archived,
}

impl PollEndStatus {
    fn helix_status(self) -> &'static str {
        match self {
            Self::Terminated => "TERMINATED",
            Self::Archived => "ARCHIVED",
        }
    }
}

impl ConfigChoice for PollEndStatus {
    const ALL: &'static [Self] = &[Self::Terminated, Self::Archived];
    const WIRE_NAMES: &'static [&'static str] = &["terminated", "archived"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Terminated => "terminated",
            Self::Archived => "archived",
        }
    }
}

const POLL_ID: TextField = TextField {
    key: config_keys::POLL_ID,
    label: "Poll ID",
    editor: TextEditor::Line {
        placeholder: POLL_ID_TEMPLATE,
    },
    default: POLL_ID_TEMPLATE,
    required: true,
};

const STATUS: ChoiceField<PollEndStatus> = ChoiceField {
    key: config_keys::STATUS,
    label: "End Status",
    default: PollEndStatus::Terminated,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&POLL_ID, &STATUS]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, PollEndStatus), ConfigProblem> {
    Ok((POLL_ID.read(config, args)?, STATUS.read(config, args)?))
}

pub(crate) struct EndPollRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl EndPollRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn end(&self, poll_id: &str, status: PollEndStatus) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = HelixRequest::new(HelixMethod::Patch, "/helix/polls")
            .query("broadcaster_id", user_id)
            .body(serde_json::json!({
                "id": poll_id,
                "status": status.helix_status(),
            }));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for EndPollRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::PollsPredictions
    }
    fn label(&self) -> &str {
        "End Poll"
    }
    fn summary(&self) -> &str {
        "Ends an active poll immediately. Use 'terminated' to stop with results visible or 'archived' to hide it."
    }
    fn search_text(&self) -> &str {
        "twitch poll end stop terminate archive"
    }
    fn icon_name(&self) -> &str {
        "chart-bar"
    }
}

#[async_trait]
impl SubActionRunner for EndPollRunner {
    fn id(&self) -> &str {
        sub_action_ids::POLL_END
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
        let (poll_id, status) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.end(&poll_id, status).await), None)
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
    ) -> (Arc<MockTransport>, EndPollRunner) {
        crate::test_support::runner_with(vec![response], EndPollRunner::new)
    }

    fn cfg(poll_id: &str, status: &str) -> SubActionConfig {
        BTreeMap::from([
            ("poll_id".to_owned(), Variant::String(poll_id.to_owned())),
            ("status".to_owned(), Variant::String(status.to_owned())),
        ])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_poll_by_id_for_self_broadcaster() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, output) = runner
                .execute(&cfg("poll-42", "terminated"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                (telemetry.outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = transport.request(0);
            let body = request.body.unwrap();
            assert_eq!(
                (
                    request.method,
                    request.path,
                    request.query,
                    body.get("id"),
                    body.get("broadcaster_id")
                ),
                (
                    HelixMethod::Patch,
                    "/helix/polls",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    Some(&serde_json::json!("poll-42")),
                    None
                )
            );
        }

        #[rstest]
        #[case::terminated("terminated", "TERMINATED")]
        #[case::archived("archived", "ARCHIVED")]
        #[tokio::test]
        async fn sends_uppercase_status(#[case] status: &str, #[case] expected: &str) {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            runner
                .execute(&cfg("poll-1", status), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                transport.request(0).body.unwrap().get("status"),
                Some(&serde_json::json!(expected))
            );
        }

        #[tokio::test]
        async fn interpolates_poll_id() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
            let stack =
                ArgStack::new().set("poll.id".to_owned(), Variant::String("chained".to_owned()));

            runner
                .execute(&cfg("%poll.id%", "terminated"), &make_ctx(&stack))
                .await;

            assert_eq!(
                transport.request(0).body.unwrap().get("id"),
                Some(&serde_json::json!("chained"))
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::terminated("terminated", true)]
        #[case::archived("archived", true)]
        #[case::unknown("cancelled", false)]
        fn accepts_status(#[case] status: &str, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(
                runner.validate_config(&cfg("poll-1", status)).is_ok(),
                accepted
            );
        }
    }
}
