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
