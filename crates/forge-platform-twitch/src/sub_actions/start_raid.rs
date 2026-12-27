use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::TARGET_LOGIN;
use crate::account::identity::{SelfIdentity, resolve_user_id};
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::lifecycle::TwitchLifecycle;
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const TO_BROADCASTER_LOGIN: TextField = TextField {
    key: config_keys::TO_BROADCASTER_LOGIN,
    label: "Target Channel",
    ..TARGET_LOGIN
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TO_BROADCASTER_LOGIN]);

pub(crate) struct StartRaidRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
    lifecycle: TwitchLifecycle,
}

impl StartRaidRunner {
    pub(crate) fn new(
        transport: Arc<dyn HelixTransport>,
        identity: Arc<SelfIdentity>,
        lifecycle: TwitchLifecycle,
    ) -> Self {
        Self {
            transport,
            identity,
            lifecycle,
        }
    }

    async fn start_raid(&self, to_broadcaster_login: &str) -> SubActionOutcome {
        let self_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let to_broadcaster_id =
            match resolve_user_id(self.transport.as_ref(), to_broadcaster_login).await {
                Ok(id) => id,
                Err(e) => return step_failure::failed(&e),
            };
        let request = HelixRequest::new(HelixMethod::Post, "/helix/raids")
            .query("from_broadcaster_id", self_id)
            .query("to_broadcaster_id", to_broadcaster_id);
        let outcome = step_failure::outcome(&self.transport.execute(request).await);
        if outcome == SubActionOutcome::Success {
            self.lifecycle.raid_started();
        }
        outcome
    }
}

impl StepCatalogEntry for StartRaidRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Start Raid"
    }
    fn summary(&self) -> &str {
        "Starts a raid to another broadcaster's channel."
    }
    fn search_text(&self) -> &str {
        "twitch raid start send viewers channel"
    }
    fn icon_name(&self) -> &str {
        "raid"
    }
}

#[async_trait]
impl SubActionRunner for StartRaidRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_START_RAID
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
        let to_broadcaster_login = match TO_BROADCASTER_LOGIN.read(config, ctx.arg_stack) {
            Ok(login) => login,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (
            timer.finish(self.start_raid(&to_broadcaster_login).await),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx, users_fixture};
    use forge_platform_core::QuickActionLiveness;
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_tracking(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
        lifecycle: TwitchLifecycle,
    ) -> (Arc<MockTransport>, StartRaidRunner) {
        let transport = Arc::new(MockTransport::returning_sequence(responses));
        let runner = StartRaidRunner::new(
            Arc::clone(&transport) as Arc<dyn HelixTransport>,
            crate::test_support::self_identity(),
            lifecycle,
        );
        (transport, runner)
    }

    fn config(login: &str) -> SubActionConfig {
        BTreeMap::from([(
            "to_broadcaster_login".to_owned(),
            Variant::String(login.to_owned()),
        )])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_raid_to_resolved_broadcaster() {
            let (transport, runner) = runner_tracking(
                vec![users_fixture("555"), Ok(serde_json::Value::Null)],
                TwitchLifecycle::new(),
            );
            let stack = ArgStack::new().set(
                "user_login".to_owned(),
                Variant::String("target".to_owned()),
            );

            let (telemetry, _) = runner
                .execute(&config("%user_login%"), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let act = transport.last_request();
            let mut query = act.query.clone();
            query.sort();
            assert_eq!(
                (act.method, act.path, query, act.body),
                (
                    HelixMethod::Post,
                    "/helix/raids",
                    vec![
                        ("from_broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("to_broadcaster_id".to_owned(), "555".to_owned()),
                    ],
                    None
                )
            );
        }
    }

    mod pending_raid {
        use super::*;

        #[rstest]
        #[case::recorded_by_accepted_raid(Ok(serde_json::Value::Null), QuickActionLiveness::Live)]
        #[case::absent_after_rejected_raid(
            Err(TwitchError::Http { status: 409, body: "raid already pending".to_owned() }),
            QuickActionLiveness::Unknown
        )]
        #[tokio::test]
        async fn follows_raid_outcome(
            #[case] response: Result<serde_json::Value, TwitchError>,
            #[case] expected: QuickActionLiveness,
        ) {
            let lifecycle = TwitchLifecycle::new();
            let (_, runner) =
                runner_tracking(vec![users_fixture("555"), response], lifecycle.clone());

            runner
                .execute(&config("target"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(lifecycle.snapshot().raid_in_flight(), expected);
        }
    }
}
