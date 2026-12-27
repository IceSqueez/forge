use crate::step_failure;
use crate::vocabulary::sub_action_ids;
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::lifecycle::TwitchLifecycle;

pub(crate) struct CancelRaidRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
    lifecycle: TwitchLifecycle,
}

impl CancelRaidRunner {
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

    async fn cancel_raid(&self) -> SubActionOutcome {
        let self_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request =
            HelixRequest::new(HelixMethod::Delete, "/helix/raids").query("broadcaster_id", self_id);
        let outcome = step_failure::outcome(&self.transport.execute(request).await);
        if outcome == SubActionOutcome::Success {
            self.lifecycle.raid_canceled();
        }
        outcome
    }
}

impl StepCatalogEntry for CancelRaidRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Cancel Raid"
    }
    fn summary(&self) -> &str {
        "Cancels a pending raid initiated from this channel."
    }
    fn search_text(&self) -> &str {
        "twitch raid cancel abort stop"
    }
    fn icon_name(&self) -> &str {
        "raid-cancel"
    }
}

#[async_trait]
impl SubActionRunner for CancelRaidRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_CANCEL_RAID
    }

    async fn execute(
        &self,
        _config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());

        let outcome = self.cancel_raid().await;

        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use forge_platform_core::QuickActionLiveness;
    use forge_types::ArgStack;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_tracking(
        response: Result<serde_json::Value, TwitchError>,
        lifecycle: TwitchLifecycle,
    ) -> (Arc<MockTransport>, CancelRaidRunner) {
        let transport = Arc::new(MockTransport::returning(response));
        let runner = CancelRaidRunner::new(
            Arc::clone(&transport) as Arc<dyn HelixTransport>,
            crate::test_support::self_identity(),
            lifecycle,
        );
        (transport, runner)
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn deletes_own_raid_without_body() {
            let (transport, runner) =
                runner_tracking(Ok(serde_json::Value::Null), TwitchLifecycle::new());

            let (telemetry, _) = runner
                .execute(&BTreeMap::new(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let act = transport.last_request();
            assert_eq!(
                (
                    transport.call_count(),
                    act.method,
                    act.path,
                    act.query,
                    act.body
                ),
                (
                    1,
                    HelixMethod::Delete,
                    "/helix/raids",
                    vec![("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())],
                    None
                )
            );
        }
    }

    mod pending_raid {
        use super::*;

        #[rstest]
        #[case::cleared_by_accepted_cancel(
            Ok(serde_json::Value::Null),
            QuickActionLiveness::Unknown
        )]
        #[case::kept_by_rejected_cancel(
            Err(TwitchError::Http { status: 404, body: "no raid in progress".to_owned() }),
            QuickActionLiveness::Live
        )]
        #[tokio::test]
        async fn follows_cancel_outcome(
            #[case] response: Result<serde_json::Value, TwitchError>,
            #[case] expected: QuickActionLiveness,
        ) {
            let lifecycle = TwitchLifecycle::new();
            lifecycle.raid_started();
            let (_, runner) = runner_tracking(response, lifecycle.clone());

            runner
                .execute(&BTreeMap::new(), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(lifecycle.snapshot().raid_in_flight(), expected);
        }
    }
}
