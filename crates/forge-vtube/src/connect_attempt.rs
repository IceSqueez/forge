use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{oneshot, watch};

use forge_events::{Event, EventPublisher, TypedEvent};
use forge_storage::CredentialsRepo;
use forge_types::MessageRef;

use crate::client::{VTubeClient, VTubeConfig};
use crate::supervisor::{HANDSHAKE_REPLY_TIMEOUT, TOKEN_APPROVAL_TIMEOUT};
use crate::vocabulary::messages;
use crate::vocabulary::{VTubeConnectionChanged, VTubeDisconnectReason};

const DIAL_ALLOWANCE: Duration = Duration::from_secs(10);
const ATTEMPT_DEADLINE: Duration = DIAL_ALLOWANCE
    .saturating_add(TOKEN_APPROVAL_TIMEOUT)
    .saturating_add(HANDSHAKE_REPLY_TIMEOUT)
    .saturating_add(HANDSHAKE_REPLY_TIMEOUT);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VTubeAttemptPhase {
    Connecting,
    AwaitingApproval,
    Connected,
    Failed(VTubeDisconnectReason),
    TimedOut,
}

impl VTubeAttemptPhase {
    pub(crate) fn failure_message(self) -> Option<MessageRef> {
        match self {
            Self::Failed(reason) => messages::for_disconnect_reason(reason),
            Self::TimedOut => Some(messages::attempt_timed_out()),
            Self::Connecting | Self::AwaitingApproval | Self::Connected => None,
        }
    }

    fn is_settled(self) -> bool {
        !matches!(self, Self::Connecting | Self::AwaitingApproval)
    }

    fn of(change: &VTubeConnectionChanged) -> Option<Self> {
        if change.is_connected {
            return Some(Self::Connected);
        }
        change.reason.map(|reason| match reason {
            VTubeDisconnectReason::AwaitingApproval => Self::AwaitingApproval,
            reason => Self::Failed(reason),
        })
    }
}

struct AttemptPhaseFeed {
    downstream: Arc<dyn EventPublisher>,
    phases: watch::Sender<VTubeAttemptPhase>,
}

impl EventPublisher for AttemptPhaseFeed {
    fn publish(&self, event: Event) {
        if let Some(next) = VTubeConnectionChanged::from_event(&event)
            .as_ref()
            .and_then(VTubeAttemptPhase::of)
        {
            self.phases.send_if_modified(|phase| {
                let accepted = *phase != VTubeAttemptPhase::TimedOut;
                if accepted {
                    *phase = next;
                }
                accepted
            });
        }
        self.downstream.publish(event);
    }
}

pub(crate) struct VTubeConnectAttempt {
    client: Arc<VTubeClient>,
    phases: watch::Receiver<VTubeAttemptPhase>,
    claim: oneshot::Sender<()>,
}

impl VTubeConnectAttempt {
    pub(crate) fn begin(
        cfg: VTubeConfig,
        publisher: Arc<dyn EventPublisher>,
        creds: Arc<dyn CredentialsRepo>,
    ) -> Self {
        let (phase_tx, mut phases) = watch::channel(VTubeAttemptPhase::Connecting);
        phases.mark_changed();
        let expiry = phase_tx.clone();
        let feed = AttemptPhaseFeed {
            downstream: publisher,
            phases: phase_tx,
        };
        let cfg = VTubeConfig {
            auto_reconnect: false,
            ..cfg
        };
        let client = Arc::new(VTubeClient::connect(cfg, Arc::new(feed), creds));
        let (claim, claimed) = oneshot::channel();
        tokio::spawn(guard_attempt(Arc::clone(&client), expiry, claimed));
        Self {
            client,
            phases,
            claim,
        }
    }

    pub(crate) async fn next_phase(&mut self) -> VTubeAttemptPhase {
        match self.phases.changed().await {
            Ok(()) => *self.phases.borrow_and_update(),
            Err(_) => VTubeAttemptPhase::Failed(VTubeDisconnectReason::SocketClosed),
        }
    }

    pub(crate) fn into_client(self) -> Arc<VTubeClient> {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the guard ends on its own once the attempt has expired"
        )]
        let _ = self.claim.send(());
        self.client
    }
}

async fn guard_attempt(
    client: Arc<VTubeClient>,
    phases: watch::Sender<VTubeAttemptPhase>,
    mut claimed: oneshot::Receiver<()>,
) {
    tokio::select! {
        claim = &mut claimed => {
            if claim.is_ok() {
                return;
            }
        }
        () = tokio::time::sleep(ATTEMPT_DEADLINE) => {
            let expired = phases.send_if_modified(|phase| {
                let unsettled = !phase.is_settled();
                if unsettled {
                    *phase = VTubeAttemptPhase::TimedOut;
                }
                unsettled
            });
            if !expired && claimed.await.is_ok() {
                return;
            }
        }
    }
    client.shutdown().await;
}

#[cfg(test)]
mod tests {
    use forge_events::{ConnectionState, EventSource};
    use tokio::task::JoinHandle;

    use super::*;
    use crate::client::tests::{
        CapturingPublisher, FakeVts, MemoryCredentials, POLL_STEP, REFUSED_ENDPOINT,
        stored_token_creds, supervisor_running, wait_for,
    };

    const HANG_GUARD: Duration = Duration::from_secs(30);

    fn change(is_connected: bool, reason: Option<VTubeDisconnectReason>) -> Event {
        VTubeConnectionChanged {
            is_connected,
            endpoint: "ws://localhost:8001".to_owned(),
            reason,
            detail: None,
        }
        .into_event(EventSource::VTube, None)
    }

    fn feed_at(
        phase: VTubeAttemptPhase,
    ) -> (
        AttemptPhaseFeed,
        watch::Receiver<VTubeAttemptPhase>,
        Arc<CapturingPublisher>,
    ) {
        let (phases, receiver) = watch::channel(phase);
        let bus = CapturingPublisher::shared();
        let feed = AttemptPhaseFeed {
            downstream: bus.clone(),
            phases,
        };
        (feed, receiver, bus)
    }

    fn supervised_client() -> Arc<VTubeClient> {
        Arc::new(VTubeClient::connect(
            VTubeConfig {
                endpoint: REFUSED_ENDPOINT.to_owned(),
                auto_reconnect: false,
                ..VTubeConfig::default()
            },
            CapturingPublisher::shared(),
            Arc::new(MemoryCredentials::default()),
        ))
    }

    async fn is_torn_down(client: &VTubeClient) -> bool {
        !supervisor_running(client).await
    }

    fn guarded(
        client: &Arc<VTubeClient>,
        phase: VTubeAttemptPhase,
    ) -> (
        JoinHandle<()>,
        watch::Receiver<VTubeAttemptPhase>,
        oneshot::Sender<()>,
    ) {
        let (phases, receiver) = watch::channel(phase);
        let (claim, claimed) = oneshot::channel();
        let guard = tokio::spawn(guard_attempt(Arc::clone(client), phases, claimed));
        (guard, receiver, claim)
    }

    fn begin(endpoint: &str, creds: &Arc<MemoryCredentials>) -> VTubeConnectAttempt {
        VTubeConnectAttempt::begin(
            VTubeConfig {
                endpoint: endpoint.to_owned(),
                ..VTubeConfig::default()
            },
            CapturingPublisher::shared(),
            creds.clone(),
        )
    }

    async fn settled(attempt: &mut VTubeConnectAttempt) -> VTubeAttemptPhase {
        let settle = async {
            loop {
                let phase = attempt.next_phase().await;
                if phase.is_settled() {
                    return phase;
                }
            }
        };
        tokio::time::timeout(HANG_GUARD, settle)
            .await
            .expect("the attempt never settled")
    }

    async fn reach_phase(attempt: &mut VTubeConnectAttempt, wanted: VTubeAttemptPhase) {
        let reach = async { while attempt.next_phase().await != wanted {} };
        tokio::time::timeout(HANG_GUARD, reach)
            .await
            .expect("the attempt never reached the phase");
    }

    mod attempt_phase {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::auth_denied(
            VTubeAttemptPhase::Failed(VTubeDisconnectReason::AuthDenied),
            Some("access_denied")
        )]
        #[case::timed_out(VTubeAttemptPhase::TimedOut, Some("attempt_timed_out"))]
        #[case::awaiting_approval_failure(
            VTubeAttemptPhase::Failed(VTubeDisconnectReason::AwaitingApproval),
            None
        )]
        #[case::connecting(VTubeAttemptPhase::Connecting, None)]
        #[case::awaiting_approval(VTubeAttemptPhase::AwaitingApproval, None)]
        #[case::connected(VTubeAttemptPhase::Connected, None)]
        fn failure_message_names_only_settled_failure(
            #[case] phase: VTubeAttemptPhase,
            #[case] expected: Option<&str>,
        ) {
            assert_eq!(
                phase
                    .failure_message()
                    .as_ref()
                    .map(|message| message.code().name()),
                expected
            );
        }
    }

    mod phase_feed {
        use rstest::rstest;

        use super::*;

        fn twitch_chat() -> Event {
            Event::new(
                EventSource::Twitch,
                "twitch.chat.message",
                serde_json::json!({}),
            )
        }

        fn model_loaded() -> Event {
            Event::new(
                EventSource::VTube,
                "vtube.model.loaded",
                serde_json::json!({}),
            )
        }

        #[rstest]
        #[case::connected(true, None, VTubeAttemptPhase::Connected)]
        #[case::connected_with_reason(
            true,
            Some(VTubeDisconnectReason::AuthDenied),
            VTubeAttemptPhase::Connected
        )]
        #[case::awaiting_approval(
            false,
            Some(VTubeDisconnectReason::AwaitingApproval),
            VTubeAttemptPhase::AwaitingApproval
        )]
        #[case::auth_denied(
            false,
            Some(VTubeDisconnectReason::AuthDenied),
            VTubeAttemptPhase::Failed(VTubeDisconnectReason::AuthDenied)
        )]
        fn moves_to_named_phase(
            #[case] is_connected: bool,
            #[case] reason: Option<VTubeDisconnectReason>,
            #[case] expected: VTubeAttemptPhase,
        ) {
            let (feed, phases, _bus) = feed_at(VTubeAttemptPhase::Connecting);

            feed.publish(change(is_connected, reason));

            assert_eq!(*phases.borrow(), expected);
        }

        #[rstest]
        #[case::foreign_source(twitch_chat())]
        #[case::other_vtube_kind(model_loaded())]
        #[case::disconnect_without_reason(change(false, None))]
        fn keeps_phase_for_event_naming_no_phase(#[case] event: Event) {
            let (feed, phases, _bus) = feed_at(VTubeAttemptPhase::Connecting);

            feed.publish(event);

            assert!(!phases.has_changed().unwrap());
        }

        #[rstest]
        #[case::foreign_source(twitch_chat())]
        #[case::other_vtube_kind(model_loaded())]
        #[case::disconnect_without_reason(change(false, None))]
        fn forwards_event_naming_no_phase(#[case] event: Event) {
            let (feed, _phases, bus) = feed_at(VTubeAttemptPhase::Connecting);

            feed.publish(event);

            assert_eq!(bus.events().len(), 1);
        }

        #[rstest]
        #[case::connected(change(true, None))]
        #[case::socket_closed(change(false, Some(VTubeDisconnectReason::SocketClosed)))]
        fn keeps_timed_out_phase_on_later_change(#[case] event: Event) {
            let (feed, phases, _bus) = feed_at(VTubeAttemptPhase::TimedOut);

            feed.publish(event);

            assert_eq!(*phases.borrow(), VTubeAttemptPhase::TimedOut);
        }

        #[test]
        fn forwards_change_after_timeout() {
            let (feed, _phases, bus) = feed_at(VTubeAttemptPhase::TimedOut);

            feed.publish(change(true, None));

            assert_eq!(bus.events().len(), 1);
        }
    }

    mod guard_attempt {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::connecting(VTubeAttemptPhase::Connecting)]
        #[case::awaiting_approval(VTubeAttemptPhase::AwaitingApproval)]
        #[tokio::test(start_paused = true)]
        async fn keeps_unsettled_attempt_until_deadline(#[case] phase: VTubeAttemptPhase) {
            let client = supervised_client();
            let (_guard, phases, _claim) = guarded(&client, phase);

            tokio::time::sleep(ATTEMPT_DEADLINE - POLL_STEP).await;

            let torn_down = is_torn_down(&client).await;
            assert_eq!((*phases.borrow(), torn_down), (phase, false));
        }

        #[rstest]
        #[case::connecting(VTubeAttemptPhase::Connecting)]
        #[case::awaiting_approval(VTubeAttemptPhase::AwaitingApproval)]
        #[tokio::test(start_paused = true)]
        async fn times_out_unsettled_attempt_at_deadline(#[case] phase: VTubeAttemptPhase) {
            let client = supervised_client();
            let (guard, phases, _claim) = guarded(&client, phase);

            guard.await.unwrap();

            let torn_down = is_torn_down(&client).await;
            assert_eq!(
                (*phases.borrow(), torn_down),
                (VTubeAttemptPhase::TimedOut, true)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn keeps_connected_attempt_past_deadline() {
            let client = supervised_client();
            let (_guard, phases, _claim) = guarded(&client, VTubeAttemptPhase::Connected);

            tokio::time::sleep(ATTEMPT_DEADLINE + ATTEMPT_DEADLINE).await;

            let torn_down = is_torn_down(&client).await;
            assert_eq!(
                (*phases.borrow(), torn_down),
                (VTubeAttemptPhase::Connected, false)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn keeps_client_after_claim() {
            let client = supervised_client();
            let (guard, _phases, claim) = guarded(&client, VTubeAttemptPhase::Connected);
            tokio::time::sleep(ATTEMPT_DEADLINE + ATTEMPT_DEADLINE).await;

            claim.send(()).unwrap();
            guard.await.unwrap();

            assert!(!is_torn_down(&client).await);
        }

        #[rstest]
        #[case::connected(VTubeAttemptPhase::Connected)]
        #[case::failed(VTubeAttemptPhase::Failed(VTubeDisconnectReason::AuthDenied))]
        #[tokio::test(start_paused = true)]
        async fn tears_down_dropped_settled_attempt_keeping_phase(
            #[case] phase: VTubeAttemptPhase,
        ) {
            let client = supervised_client();
            let (guard, phases, claim) = guarded(&client, phase);
            tokio::time::sleep(ATTEMPT_DEADLINE + ATTEMPT_DEADLINE).await;

            drop(claim);
            guard.await.unwrap();

            let torn_down = is_torn_down(&client).await;
            assert_eq!((*phases.borrow(), torn_down), (phase, true));
        }
    }

    mod attempt {
        use super::*;

        async fn failed_attempt(vts: &mut FakeVts) -> VTubeConnectAttempt {
            let mut attempt = begin(&vts.endpoint, &stored_token_creds());
            let first = vts
                .next_conn(HANG_GUARD)
                .await
                .expect("forge never dialed the fake VTube Studio");
            first.tx.close();
            assert!(matches!(
                settled(&mut attempt).await,
                VTubeAttemptPhase::Failed(_)
            ));
            attempt
        }

        #[tokio::test]
        async fn fails_with_connect_failed_when_refused() {
            let mut attempt = begin(REFUSED_ENDPOINT, &Arc::new(MemoryCredentials::default()));

            assert_eq!(
                settled(&mut attempt).await,
                VTubeAttemptPhase::Failed(VTubeDisconnectReason::ConnectFailed)
            );
        }

        #[tokio::test]
        async fn stays_disconnected_without_auto_reconnect_after_failure() {
            let mut vts = FakeVts::bind().await;

            let attempt = failed_attempt(&mut vts).await;

            assert_eq!(
                (
                    attempt.client.auto_reconnect.is_enabled(),
                    attempt.client.connection_state()
                ),
                (false, ConnectionState::Disconnected)
            );
        }

        #[tokio::test]
        async fn redials_when_auto_reconnect_turned_on_after_failure() {
            let mut vts = FakeVts::bind().await;
            let attempt = failed_attempt(&mut vts).await;

            attempt.client.set_auto_reconnect(true);

            assert!(vts.next_conn(HANG_GUARD).await.is_some());
        }

        #[tokio::test]
        async fn disconnects_client_when_dropped_unclaimed() {
            let vts = FakeVts::bind().await;
            let mut attempt = begin(&vts.endpoint, &Arc::new(MemoryCredentials::default()));
            reach_phase(&mut attempt, VTubeAttemptPhase::AwaitingApproval).await;
            let client = Arc::clone(&attempt.client);

            drop(attempt);

            assert!(
                wait_for(|| client.connection_state() == ConnectionState::Disconnected).await,
                "the abandoned attempt must stop its client"
            );
        }

        #[tokio::test]
        async fn claimed_client_keeps_answering() {
            let mut vts = FakeVts::bind().await;
            let mut attempt = begin(&vts.endpoint, &stored_token_creds());
            let conn = vts.logged_in_conn().await;
            assert_eq!(settled(&mut attempt).await, VTubeAttemptPhase::Connected);
            let (_peer, _ignored) = conn.answer_all_except(|_| false);

            let client = attempt.into_client();

            let reply = client
                .send_json_request("StatisticsRequest", serde_json::json!({}))
                .await;
            assert!(
                reply.is_ok() && client.connection_state() == ConnectionState::Connected,
                "{reply:?}"
            );
        }
    }
}
