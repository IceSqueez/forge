use crate::vocabulary::labels;
use forge_types::{MessageCode, SubActionConfig};
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigSpec, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdLength {
    Seconds30,
    Seconds60,
    Seconds90,
    Seconds120,
    Seconds150,
    Seconds180,
}

impl AdLength {
    fn seconds(self) -> i64 {
        match self {
            Self::Seconds30 => 30,
            Self::Seconds60 => 60,
            Self::Seconds90 => 90,
            Self::Seconds120 => 120,
            Self::Seconds150 => 150,
            Self::Seconds180 => 180,
        }
    }

    pub(crate) fn label(self) -> MessageCode {
        match self {
            Self::Seconds30 => labels::AD_30_SECONDS,
            Self::Seconds60 => labels::AD_60_SECONDS,
            Self::Seconds90 => labels::AD_90_SECONDS,
            Self::Seconds120 => labels::AD_120_SECONDS,
            Self::Seconds150 => labels::AD_150_SECONDS,
            Self::Seconds180 => labels::AD_180_SECONDS,
        }
    }
}

impl ConfigChoice for AdLength {
    const ALL: &'static [Self] = &[
        Self::Seconds30,
        Self::Seconds60,
        Self::Seconds90,
        Self::Seconds120,
        Self::Seconds150,
        Self::Seconds180,
    ];
    const WIRE_NAMES: &'static [&'static str] = &["30", "60", "90", "120", "150", "180"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Seconds30 => "30",
            Self::Seconds60 => "60",
            Self::Seconds90 => "90",
            Self::Seconds120 => "120",
            Self::Seconds150 => "150",
            Self::Seconds180 => "180",
        }
    }
}

pub(crate) const AD_LENGTH: ChoiceField<AdLength> = ChoiceField {
    key: config_keys::DURATION_SECONDS,
    label: "Duration",
    default: AdLength::Seconds60,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&AD_LENGTH]);

pub(crate) struct RunAdRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl RunAdRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn run(&self, length: AdLength) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = HelixRequest::new(HelixMethod::Post, "/helix/channels/commercial")
            .body(serde_json::json!({ "broadcaster_id": user_id, "length": length.seconds() }));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for RunAdRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Run Ad"
    }
    fn summary(&self) -> &str {
        "Starts a commercial break in the broadcaster's channel."
    }
    fn search_text(&self) -> &str {
        "twitch ad commercial break run start channel"
    }
    fn icon_name(&self) -> &str {
        "player-play"
    }
}

#[async_trait]
impl SubActionRunner for RunAdRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_RUN_AD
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
        let length = match AD_LENGTH.read(config, ctx.arg_stack) {
            Ok(length) => length,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.run(length).await), None)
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
    ) -> (Arc<MockTransport>, RunAdRunner) {
        crate::test_support::runner_with(vec![response], RunAdRunner::new)
    }

    fn cfg(duration: &str) -> SubActionConfig {
        BTreeMap::from([(
            "duration_seconds".to_owned(),
            Variant::String(duration.to_owned()),
        )])
    }

    mod execute {
        use super::*;

        #[rstest]
        #[case::configured_length(cfg("90"), 90)]
        #[case::missing_length(BTreeMap::new(), 60)]
        #[tokio::test]
        async fn posts_integer_length_for_self_broadcaster(
            #[case] stored: SubActionConfig,
            #[case] length: i64,
        ) {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, output) = runner.execute(&stored, &make_ctx(&ArgStack::new())).await;

            assert_eq!(
                (telemetry.outcome, output.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = transport.request(0);
            assert_eq!(
                (request.method, request.path, request.query, request.body),
                (
                    HelixMethod::Post,
                    "/helix/channels/commercial",
                    Vec::new(),
                    Some(serde_json::json!({ "broadcaster_id": SELF_USER_ID, "length": length }))
                )
            );
        }

        #[tokio::test]
        async fn fails_without_request_on_unlisted_length() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, _) = runner
                .execute(&cfg("45"), &make_ctx(&ArgStack::new()))
                .await;

            assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
            assert_eq!(transport.call_count(), 0);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::thirty("30", true)]
        #[case::sixty("60", true)]
        #[case::ninety("90", true)]
        #[case::two_minutes("120", true)]
        #[case::two_and_half_minutes("150", true)]
        #[case::three_minutes("180", true)]
        #[case::unlisted("45", false)]
        fn accepts_length(#[case] duration: &str, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&cfg(duration)).is_ok(), accepted);
        }
    }
}
