mod action_failures;
mod connection_loss;
mod intent;
pub(crate) mod notification_settings;
mod preferences;

use forge_types::{ActionId, RecoverMutex};
use std::sync::{Arc, Mutex};

use forge_events::{
    ActionDone, ConnectionState, Event, PlatformConnectionChanged, RunOutcome, TypedEvent,
};
use forge_net::TaskOwner;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tracing::warn;

use forge_bus::EventBus;
use forge_events::{Delivery, EventSubscription};

pub use intent::{ActionFailureNotice, NotificationIntent, NotificationIntents};
pub use preferences::NotificationPreferences;

use action_failures::ActionFailureGate;
use connection_loss::ConnectionLossGate;

const NOTIFICATION_POLICY: &str = "notification_policy";

const NOTIFICATION_INTENT_CAPACITY: usize = 32;

#[derive(Clone)]
pub struct NotificationPolicyHandle {
    preferences: Arc<watch::Sender<NotificationPreferences>>,
    intents: Arc<Mutex<Option<NotificationIntents>>>,
}

impl NotificationPolicyHandle {
    pub fn set_preferences(&self, preferences: NotificationPreferences) {
        self.preferences.send_replace(preferences);
    }

    pub fn preferences(&self) -> NotificationPreferences {
        *self.preferences.borrow()
    }

    pub fn take_intents(&self) -> Option<NotificationIntents> {
        self.intents.lock_recover().take()
    }
}

pub fn spawn_notification_policy(
    bus: &EventBus,
    initial: NotificationPreferences,
    tasks: &TaskOwner,
) -> NotificationPolicyHandle {
    let (preferences_tx, preferences) = watch::channel(initial);
    let (intents_tx, intents_rx) = mpsc::channel(NOTIFICATION_INTENT_CAPACITY);
    let policy = NotificationPolicy {
        failures: ActionFailureGate::default(),
        links: ConnectionLossGate::default(),
        preferences,
        intents: intents_tx,
    };
    tasks.spawn_until_stopped(policy.run(bus.subscribe_observer(NOTIFICATION_POLICY)));
    NotificationPolicyHandle {
        preferences: Arc::new(preferences_tx),
        intents: Arc::new(Mutex::new(Some(NotificationIntents::new(intents_rx)))),
    }
}

enum PolicySignal {
    ActionSucceeded(ActionId),
    ActionFailed(ActionFailureNotice),
    LinkUp(String),
    LinkDown { platform_id: String, expected: bool },
}

struct NotificationPolicy {
    failures: ActionFailureGate,
    links: ConnectionLossGate,
    preferences: watch::Receiver<NotificationPreferences>,
    intents: mpsc::Sender<NotificationIntent>,
}

impl NotificationPolicy {
    async fn run(mut self, mut events: EventSubscription) {
        let mut due = Vec::new();
        loop {
            let deadline = [self.failures.deadline(), self.links.deadline()]
                .into_iter()
                .flatten()
                .min();
            tokio::select! {
                delivery = events.next() => match delivery {
                    Delivery::Event(event) => self.observe(&event, Instant::now(), &mut due),
                    Delivery::Skipped(_) => {}
                    Delivery::Closed => return,
                },
                () = sleep_until_due(deadline) => {
                    let now = Instant::now();
                    self.failures.flush_due(now, &mut due);
                    if self.preferences.borrow().connection_loss_cue {
                        self.links.flush_due(now, &mut due);
                    } else {
                        self.links.discard_due(now);
                    }
                }
            }
            self.deliver(&mut due);
        }
    }

    fn observe(&mut self, event: &Event, now: Instant, due: &mut Vec<NotificationIntent>) {
        let Some(signal) = classify(event) else {
            return;
        };
        match signal {
            PolicySignal::ActionSucceeded(action_id) => self.failures.succeeded(&action_id),
            PolicySignal::ActionFailed(notice) => {
                if self.preferences.borrow().action_failure_notice {
                    self.failures.failed(notice, now, due);
                }
            }
            PolicySignal::LinkUp(platform_id) => self.links.connected(platform_id, now),
            PolicySignal::LinkDown {
                platform_id,
                expected,
            } => self.links.disconnected(&platform_id, expected, now),
        }
    }

    fn deliver(&self, due: &mut Vec<NotificationIntent>) {
        let preferences = *self.preferences.borrow();
        for intent in due.drain(..) {
            if !preferences.allows(&intent) {
                continue;
            }
            if let Err(e) = self.intents.try_send(intent) {
                warn!(error = %e, "notification intent dropped");
            }
        }
    }
}

fn classify(event: &Event) -> Option<PolicySignal> {
    if event.replay {
        return None;
    }
    if let Some(done) = ActionDone::from_event(event) {
        return classify_action_done(done);
    }
    PlatformConnectionChanged::from_event(event).map(classify_connection_change)
}

fn classify_action_done(done: ActionDone) -> Option<PolicySignal> {
    match done.outcome {
        RunOutcome::Success => Some(PolicySignal::ActionSucceeded(done.action_id)),
        RunOutcome::Failed if !done.manual_test => {
            Some(PolicySignal::ActionFailed(ActionFailureNotice {
                action_id: done.action_id,
                action_name: done.action_name,
                reason: done.reason_text,
            }))
        }
        RunOutcome::Failed | RunOutcome::Skipped => None,
    }
}

fn classify_connection_change(change: PlatformConnectionChanged) -> PolicySignal {
    let platform_id = change.platform_id;
    match change.state {
        ConnectionState::Connected => PolicySignal::LinkUp(platform_id),
        ConnectionState::Disconnected
        | ConnectionState::Connecting
        | ConnectionState::Reconnecting => PolicySignal::LinkDown {
            platform_id,
            expected: change.expected,
        },
    }
}

async fn sleep_until_due(deadline: Option<Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_events::EventSource;
    use forge_platform_core::{ConnectionTransition, connection_state_changed_event};
    use serde_json::json;

    use super::action_failures::ACTION_NOTICE_WINDOW;
    use super::connection_loss::{CONNECTION_LOSS_GRACE, MIN_CUE_SPACING};
    use super::*;
    use forge_bus::NullEventLogRepo;
    use rstest::rstest;

    const TWITCH: &str = "twitch";
    const RUNTIME_IDLE_TICK: Duration = Duration::from_millis(1);
    const SECOND: Duration = Duration::from_secs(1);
    const ALL_ON: NotificationPreferences = NotificationPreferences {
        action_failure_notice: true,
        connection_loss_cue: true,
    };
    const ALL_OFF: NotificationPreferences = NotificationPreferences {
        action_failure_notice: false,
        connection_loss_cue: false,
    };

    struct Rig {
        bus: Arc<EventBus>,
        policy: NotificationPolicyHandle,
        intents: NotificationIntents,
    }

    async fn settle() {
        tokio::time::sleep(RUNTIME_IDLE_TICK).await;
    }

    async fn rig(preferences: NotificationPreferences) -> Rig {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let policy = spawn_notification_policy(&bus, preferences, &TaskOwner::new());
        let intents = policy.take_intents().unwrap();
        settle().await;
        Rig {
            bus,
            policy,
            intents,
        }
    }

    fn action_done(action_id: ActionId, outcome: RunOutcome, manual_test: bool) -> Event {
        ActionDone {
            action_id,
            action_name: "Shoutout".to_owned(),
            outcome,
            total_ms: 0,
            manual_test,
            reason: Some("step 2 failed".to_owned()),
            reason_text: Some(forge_types::VerbatimText::new("step 2 failed").into()),
        }
        .into_event(EventSource::Core, None)
    }

    fn failed(action_id: ActionId) -> Event {
        action_done(action_id, RunOutcome::Failed, false)
    }

    fn link(state: ConnectionState, transition: ConnectionTransition) -> Event {
        connection_state_changed_event(TWITCH, state, transition)
    }

    impl Rig {
        async fn publish(&mut self, event: Event) -> Vec<NotificationIntent> {
            self.bus.publish(event);
            self.drain().await
        }

        async fn elapse(&mut self, by: Duration) -> Vec<NotificationIntent> {
            tokio::time::advance(by).await;
            self.drain().await
        }

        async fn drain(&mut self) -> Vec<NotificationIntent> {
            settle().await;
            std::iter::from_fn(|| self.intents.try_next()).collect()
        }

        async fn lose_twitch(&mut self) {
            self.publish(link(
                ConnectionState::Connected,
                ConnectionTransition::Unexpected,
            ))
            .await;
            self.publish(link(
                ConnectionState::Disconnected,
                ConnectionTransition::Unexpected,
            ))
            .await;
        }
    }

    const KICK: &str = "kick";
    const YOUTUBE: &str = "youtube";
    const MILLI: Duration = Duration::from_millis(1);
    const HELD_DROP_AFTER_CUE: Duration = Duration::from_secs(15);

    fn link_of(
        platform_id: &str,
        state: ConnectionState,
        transition: ConnectionTransition,
    ) -> Event {
        connection_state_changed_event(platform_id, state, transition)
    }

    fn loss_cue(platform_ids: &[&str]) -> Vec<NotificationIntent> {
        vec![NotificationIntent::ConnectionLossCue {
            platform_ids: platform_ids.iter().map(|id| (*id).to_owned()).collect(),
        }]
    }

    async fn rig_after_twitch_cue(others: &[&str]) -> Rig {
        let mut rig = rig(ALL_ON).await;
        for platform in others {
            rig.publish(link_of(
                platform,
                ConnectionState::Connected,
                ConnectionTransition::Unexpected,
            ))
            .await;
        }
        rig.lose_twitch().await;
        assert_eq!(rig.elapse(CONNECTION_LOSS_GRACE).await, loss_cue(&[TWITCH]));
        rig
    }

    async fn drop_link(rig: &mut Rig, platform_id: &str, transition: ConnectionTransition) {
        rig.publish(link_of(
            platform_id,
            ConnectionState::Disconnected,
            transition,
        ))
        .await;
    }

    const UNTIL_SPACING_ENDS: Duration = MIN_CUE_SPACING.saturating_sub(HELD_DROP_AFTER_CUE);
    const RIG_IDLE_TICKS_BEFORE_THE_CHECK: u32 = 3;
    const LAST_QUIET_MOMENT: Duration = UNTIL_SPACING_ENDS
        .saturating_sub(RUNTIME_IDLE_TICK.saturating_mul(RIG_IDLE_TICKS_BEFORE_THE_CHECK))
        .saturating_sub(MILLI);

    fn manual_test_failure(action_id: ActionId) -> Event {
        action_done(action_id, RunOutcome::Failed, true)
    }

    fn replayed_failure(action_id: ActionId) -> Event {
        let mut event = failed(action_id);
        event.replay = true;
        event
    }

    fn skipped_run(action_id: ActionId) -> Event {
        action_done(action_id, RunOutcome::Skipped, false)
    }

    fn cancelled_run(action_id: ActionId) -> Event {
        let mut event = failed(action_id);
        event.payload["outcome"] = json!("cancelled");
        event
    }

    fn malformed_action_id(action_id: ActionId) -> Event {
        let mut event = failed(action_id);
        event.payload["action_id"] = json!("not-an-id");
        event
    }

    mod action_failure {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn failed_run_delivers_named_notice_with_reason() {
            let mut rig = rig(ALL_ON).await;
            let action_id = ActionId::new();
            let intents = rig.publish(failed(action_id)).await;
            assert_eq!(
                intents,
                vec![NotificationIntent::ActionFailed(ActionFailureNotice {
                    action_id,
                    action_name: "Shoutout".to_owned(),
                    reason: Some(forge_types::VerbatimText::new("step 2 failed").into()),
                })]
            );
        }

        #[rstest]
        #[case::manual_test(manual_test_failure)]
        #[case::replayed(replayed_failure)]
        #[case::skipped(skipped_run)]
        #[case::cancelled(cancelled_run)]
        #[case::malformed_action_id(malformed_action_id)]
        #[tokio::test(start_paused = true)]
        async fn delivers_nothing_for_non_notifying_run(#[case] event: fn(ActionId) -> Event) {
            let mut rig = rig(ALL_ON).await;
            assert!(rig.publish(event(ActionId::new())).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn success_event_rearms_notice() {
            let mut rig = rig(ALL_ON).await;
            let action_id = ActionId::new();
            rig.publish(failed(action_id)).await;
            rig.publish(action_done(action_id, RunOutcome::Success, false))
                .await;
            assert_eq!(rig.publish(failed(action_id)).await.len(), 1);
        }

        #[tokio::test(start_paused = true)]
        async fn folded_summary_is_quiet_before_window_closes() {
            let mut rig = rig(ALL_ON).await;
            for _ in 0..4 {
                rig.publish(failed(ActionId::new())).await;
            }
            assert!(rig.elapse(ACTION_NOTICE_WINDOW - SECOND).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn folded_summary_arrives_when_window_closes() {
            let mut rig = rig(ALL_ON).await;
            for _ in 0..4 {
                rig.publish(failed(ActionId::new())).await;
            }
            assert_eq!(
                rig.elapse(ACTION_NOTICE_WINDOW).await,
                vec![NotificationIntent::ActionFailuresFolded { count: 1 }]
            );
        }
    }

    mod connection_loss {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn no_cue_before_grace_elapses() {
            let mut rig = rig(ALL_ON).await;
            rig.lose_twitch().await;
            assert!(rig.elapse(CONNECTION_LOSS_GRACE - SECOND).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn cue_fires_when_grace_elapses() {
            let mut rig = rig(ALL_ON).await;
            rig.lose_twitch().await;
            assert_eq!(rig.elapse(CONNECTION_LOSS_GRACE).await, loss_cue(&[TWITCH]));
        }

        #[tokio::test(start_paused = true)]
        async fn no_cue_when_reconnect_is_expected() {
            let mut rig = rig(ALL_ON).await;
            rig.publish(link(
                ConnectionState::Connected,
                ConnectionTransition::Unexpected,
            ))
            .await;
            rig.publish(link(
                ConnectionState::Reconnecting,
                ConnectionTransition::Expected,
            ))
            .await;
            assert!(rig.elapse(2 * CONNECTION_LOSS_GRACE).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn no_cue_when_loss_is_replayed() {
            let mut rig = rig(ALL_ON).await;
            rig.publish(link(
                ConnectionState::Connected,
                ConnectionTransition::Unexpected,
            ))
            .await;
            let mut replayed = link(
                ConnectionState::Disconnected,
                ConnectionTransition::Unexpected,
            );
            replayed.replay = true;
            rig.publish(replayed).await;
            assert!(rig.elapse(2 * CONNECTION_LOSS_GRACE).await.is_empty());
        }
    }

    mod preferences {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn off_delivers_no_failure_notice() {
            let mut rig = rig(ALL_OFF).await;
            assert!(rig.publish(failed(ActionId::new())).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn off_delivers_no_loss_cue() {
            let mut rig = rig(ALL_OFF).await;
            rig.lose_twitch().await;
            assert!(rig.elapse(2 * CONNECTION_LOSS_GRACE).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn enabling_failure_notice_applies_to_next_failure() {
            let mut rig = rig(ALL_OFF).await;
            let action_id = ActionId::new();
            rig.publish(failed(action_id)).await;
            rig.policy.set_preferences(ALL_ON);
            assert_eq!(rig.publish(failed(action_id)).await.len(), 1);
        }

        #[tokio::test(start_paused = true)]
        async fn disabling_cue_during_grace_suppresses_pending_cue() {
            let mut rig = rig(ALL_ON).await;
            rig.lose_twitch().await;
            rig.policy.set_preferences(NotificationPreferences {
                connection_loss_cue: false,
                ..ALL_ON
            });
            assert!(rig.elapse(CONNECTION_LOSS_GRACE).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn reenabled_cue_sounds_for_first_loss_after_discarded_one() {
            let cue_off = NotificationPreferences {
                connection_loss_cue: false,
                ..ALL_ON
            };
            let mut rig = rig(cue_off).await;
            rig.lose_twitch().await;
            rig.elapse(CONNECTION_LOSS_GRACE).await;
            rig.policy.set_preferences(ALL_ON);
            rig.lose_twitch().await;
            assert_eq!(rig.elapse(CONNECTION_LOSS_GRACE).await, loss_cue(&[TWITCH]));
        }
    }

    mod cue_spacing {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn held_loss_is_quiet_until_spacing_ends() {
            let mut rig = rig_after_twitch_cue(&[KICK]).await;
            rig.elapse(HELD_DROP_AFTER_CUE).await;
            drop_link(&mut rig, KICK, ConnectionTransition::Unexpected).await;
            assert!(rig.elapse(LAST_QUIET_MOMENT).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn held_loss_cues_when_spacing_ends() {
            let mut rig = rig_after_twitch_cue(&[KICK]).await;
            rig.elapse(HELD_DROP_AFTER_CUE).await;
            drop_link(&mut rig, KICK, ConnectionTransition::Unexpected).await;
            rig.elapse(LAST_QUIET_MOMENT).await;
            assert_eq!(rig.elapse(MILLI).await, loss_cue(&[KICK]));
        }

        #[tokio::test(start_paused = true)]
        async fn held_loss_recovered_before_spacing_end_never_cues() {
            let mut rig = rig_after_twitch_cue(&[KICK]).await;
            rig.elapse(HELD_DROP_AFTER_CUE).await;
            drop_link(&mut rig, KICK, ConnectionTransition::Unexpected).await;
            rig.elapse(LAST_QUIET_MOMENT).await;
            rig.publish(link_of(
                KICK,
                ConnectionState::Connected,
                ConnectionTransition::Unexpected,
            ))
            .await;
            assert!(rig.elapse(MIN_CUE_SPACING).await.is_empty());
        }

        #[tokio::test(start_paused = true)]
        async fn held_losses_fold_into_one_sorted_cue() {
            let mut rig = rig_after_twitch_cue(&[YOUTUBE, KICK]).await;
            rig.elapse(HELD_DROP_AFTER_CUE).await;
            drop_link(&mut rig, YOUTUBE, ConnectionTransition::Unexpected).await;
            rig.elapse(SECOND).await;
            drop_link(&mut rig, KICK, ConnectionTransition::Unexpected).await;
            assert_eq!(
                rig.elapse(UNTIL_SPACING_ENDS - SECOND).await,
                loss_cue(&[KICK, YOUTUBE])
            );
        }

        #[tokio::test(start_paused = true)]
        async fn expected_drop_while_held_is_excluded() {
            let mut rig = rig_after_twitch_cue(&[KICK]).await;
            rig.elapse(HELD_DROP_AFTER_CUE).await;
            drop_link(&mut rig, KICK, ConnectionTransition::Unexpected).await;
            rig.elapse(UNTIL_SPACING_ENDS - SECOND).await;
            drop_link(&mut rig, KICK, ConnectionTransition::Expected).await;
            assert!(rig.elapse(MIN_CUE_SPACING).await.is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn take_intents_returns_none_on_second_call() {
        let rig = rig(ALL_ON).await;
        assert!(rig.policy.take_intents().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_drains_while_bus_stays_open() {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let tasks = TaskOwner::new();
        let _policy = spawn_notification_policy(&bus, ALL_ON, &tasks);
        settle().await;

        let stopped = tasks.shutdown(SECOND).await;

        assert_eq!(stopped, forge_net::TaskShutdown::Drained);
    }
}
