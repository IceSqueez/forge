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

const MAX_DESCRIPTION_CHARS: i64 = 140;

const DESCRIPTION: BoundedTextField = BoundedTextField {
    key: config_keys::DESCRIPTION,
    label: "Description (optional)",
    editor: TextEditor::Area,
    default: "",
    required: false,
    length: ValueBounds {
        min: None,
        max: Some(MAX_DESCRIPTION_CHARS),
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&DESCRIPTION]);

struct Marker {
    id: String,
    position_seconds: i64,
    created_at: Option<Variant>,
}

pub(crate) struct CreateMarkerRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl CreateMarkerRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn create(&self, description: &str) -> Result<Marker, SubActionOutcome> {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => {
                return Err(step_failure::failed(&e));
            }
        };
        let mut body = serde_json::Map::new();
        if !description.is_empty() {
            body.insert("description".to_owned(), description.into());
        }
        let request = HelixRequest::new(HelixMethod::Post, "/helix/streams/markers")
            .query("broadcaster_id", user_id)
            .body(serde_json::Value::Object(body));
        let resp = self
            .transport
            .execute(request)
            .await
            .map_err(|e| step_failure::failed(&e))?;
        let marker = resp["data"]
            .as_array()
            .and_then(|arr| arr.first())
            .ok_or_else(|| SubActionOutcome::Failed(messages::empty_response().into()))?;
        let id = marker["id"]
            .as_str()
            .ok_or_else(|| SubActionOutcome::Failed(messages::response_field_missing("id").into()))?
            .to_owned();
        let position_seconds = marker["position_seconds"].as_i64().ok_or_else(|| {
            SubActionOutcome::Failed(messages::response_field_missing("position_seconds").into())
        })?;
        let created_at = marker["created_at"]
            .as_str()
            .and_then(crate::timestamp::variant);
        Ok(Marker {
            id,
            position_seconds,
            created_at,
        })
    }
}

impl StepCatalogEntry for CreateMarkerRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Create Stream Marker"
    }
    fn summary(&self) -> &str {
        "Places a bookmark at the current live stream position."
    }
    fn search_text(&self) -> &str {
        "twitch stream marker bookmark position highlight timestamp"
    }
    fn icon_name(&self) -> &str {
        "flag"
    }
}

#[async_trait]
impl SubActionRunner for CreateMarkerRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_CREATE_MARKER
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
        match self.create(&description).await {
            Ok(marker) => {
                let output_stack = ctx
                    .arg_stack
                    .clone()
                    .set("marker.id".to_owned(), Variant::String(marker.id))
                    .set(
                        "marker.position_seconds".to_owned(),
                        Variant::Int(marker.position_seconds),
                    );
                let output_stack =
                    crate::timestamp::set(output_stack, "marker.created_at", marker.created_at);
                (timer.success(), Some(output_stack))
            }
            Err(outcome) => (timer.finish(outcome), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use crate::timestamp::tests::instant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn marker_payload() -> serde_json::Value {
        serde_json::json!({
            "data": [{
                "id": "123",
                "position_seconds": 244,
                "created_at": "2026-06-13T12:00:00Z",
                "description": "ignored"
            }]
        })
    }

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, CreateMarkerRunner) {
        crate::test_support::runner_with(vec![response], CreateMarkerRunner::new)
    }

    fn cfg(description: &str) -> SubActionConfig {
        BTreeMap::from([(
            "description".to_owned(),
            Variant::String(description.to_owned()),
        )])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_description_for_self_broadcaster() {
            let (transport, runner) = runner_with(Ok(marker_payload()));

            let (telemetry, _) = runner
                .execute(&cfg("clutch moment"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query, request.body),
                (
                    HelixMethod::Post,
                    "/helix/streams/markers",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    Some(serde_json::json!({ "description": "clutch moment" }))
                )
            );
        }

        #[tokio::test]
        async fn pushes_marker_outputs() {
            let (_transport, runner) = runner_with(Ok(marker_payload()));

            let (_, output) = runner
                .execute(&cfg("clutch moment"), &make_ctx(&ArgStack::new()))
                .await;

            let out = output.unwrap();
            assert_eq!(
                (
                    out.get("marker.id"),
                    out.get("marker.position_seconds"),
                    out.get("marker.created_at")
                ),
                (
                    Some(&Variant::String("123".to_owned())),
                    Some(&Variant::Int(244)),
                    Some(&instant("2026-06-13T12:00:00Z"))
                )
            );
        }

        #[rstest]
        #[case::absent(None)]
        #[case::null(Some(serde_json::Value::Null))]
        #[case::empty(Some(serde_json::json!("")))]
        #[case::malformed(Some(serde_json::json!("yesterday")))]
        #[tokio::test]
        async fn omits_unreadable_creation_moment(#[case] created_at: Option<serde_json::Value>) {
            let mut payload = marker_payload();
            match created_at {
                Some(value) => payload["data"][0]["created_at"] = value,
                None => {
                    payload["data"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("created_at");
                }
            }
            let (_transport, runner) = runner_with(Ok(payload));

            let (telemetry, output) = runner.execute(&cfg("x"), &make_ctx(&ArgStack::new())).await;

            let out = output.unwrap();
            assert_eq!(
                (
                    telemetry.outcome,
                    out.get("marker.created_at"),
                    out.get("marker.id")
                ),
                (
                    SubActionOutcome::Success,
                    None,
                    Some(&Variant::String("123".to_owned()))
                )
            );
        }

        #[tokio::test]
        async fn omits_empty_description() {
            let (transport, runner) = runner_with(Ok(marker_payload()));

            let (telemetry, _) = runner.execute(&cfg(""), &make_ctx(&ArgStack::new())).await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert_eq!(transport.request(0).body.unwrap(), serde_json::json!({}));
        }

        #[tokio::test]
        async fn fails_without_request_when_description_over_limit() {
            let (transport, runner) = runner_with(Ok(marker_payload()));
            let description = "d".repeat(MAX_DESCRIPTION_CHARS as usize + 1);

            let (telemetry, _) = runner
                .execute(&cfg(&description), &make_ctx(&ArgStack::new()))
                .await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert_eq!(transport.call_count(), 0);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::absent(BTreeMap::new(), true)]
        #[case::empty(cfg(""), true)]
        #[case::at_limit(cfg(&"x".repeat(MAX_DESCRIPTION_CHARS as usize)), true)]
        #[case::over_limit(cfg(&"x".repeat(MAX_DESCRIPTION_CHARS as usize + 1)), false)]
        fn accepts_description(#[case] config: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&config).is_ok(), accepted);
        }
    }
}
