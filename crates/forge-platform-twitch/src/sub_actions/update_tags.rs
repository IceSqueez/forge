use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, SeparatedListField, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const MAX_TAGS: i64 = 10;
const MAX_TAG_CHARS: i64 = 25;

const TAGS: SeparatedListField = SeparatedListField {
    key: config_keys::TAGS,
    label: "Tags (one per line or comma-separated)",
    default: "",
    count: ValueBounds {
        min: None,
        max: Some(MAX_TAGS),
    },
    item_length: ValueBounds {
        min: None,
        max: Some(MAX_TAG_CHARS),
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TAGS]);

pub(crate) struct UpdateTagsRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl UpdateTagsRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn apply(&self, tags: Vec<String>) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = HelixRequest::new(HelixMethod::Patch, "/helix/channels")
            .query("broadcaster_id", user_id)
            .body(serde_json::json!({ "tags": tags }));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for UpdateTagsRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Update Stream Tags"
    }
    fn summary(&self) -> &str {
        "Replaces the broadcaster's stream tags (max 10, each ≤25 chars). Empty clears all tags."
    }
    fn search_text(&self) -> &str {
        "twitch channel tags update broadcast stream"
    }
    fn icon_name(&self) -> &str {
        "tag"
    }
}

#[async_trait]
impl SubActionRunner for UpdateTagsRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_UPDATE_TAGS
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
        let tags = match TAGS.read(config, ctx.arg_stack) {
            Ok(tags) => tags,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(tags).await), None)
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
    ) -> (Arc<MockTransport>, UpdateTagsRunner) {
        crate::test_support::runner_with(vec![response], UpdateTagsRunner::new)
    }

    fn cfg(tags: &str) -> SubActionConfig {
        BTreeMap::from([("tags".to_owned(), Variant::String(tags.to_owned()))])
    }

    fn numbered_tags(count: i64) -> String {
        (1..=count)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    async fn run(tags: &str) -> (Arc<MockTransport>, SubActionOutcome) {
        let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
        let (telemetry, _) = runner
            .execute(&cfg(tags), &make_ctx(&ArgStack::new()))
            .await;
        (transport, telemetry.outcome)
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_parsed_tags_for_self_broadcaster() {
            let (transport, outcome) = run("Speedrun\nEnglish, Chill").await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let request = transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query, request.body),
                (
                    HelixMethod::Patch,
                    "/helix/channels",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    Some(serde_json::json!({ "tags": ["Speedrun", "English", "Chill"] }))
                )
            );
        }

        #[tokio::test]
        async fn clears_tags_on_empty_input() {
            let (transport, _) = run("").await;

            assert_eq!(
                transport.request(0).body,
                Some(serde_json::json!({ "tags": [] }))
            );
        }

        #[rstest]
        #[case::tag_at_limit("a".repeat(MAX_TAG_CHARS as usize), true)]
        #[case::tag_over_limit("a".repeat(MAX_TAG_CHARS as usize + 1), false)]
        #[case::tags_at_limit(numbered_tags(MAX_TAGS), true)]
        #[case::tags_over_limit(numbered_tags(MAX_TAGS + 1), false)]
        #[tokio::test]
        async fn sends_only_within_limits(#[case] raw: String, #[case] sent: bool) {
            let (transport, outcome) = run(&raw).await;

            assert_eq!(
                (outcome == SubActionOutcome::Success, transport.call_count()),
                (sent, usize::from(sent))
            );
        }
    }
}
