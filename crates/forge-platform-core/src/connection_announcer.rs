use forge_types::{RecoverMutex, RecoverRwLock};
use std::sync::{Arc, Mutex, RwLock};

use forge_events::{ConnectionState, EventPublisher};

use crate::chat::{ConnectionTransition, connection_state_changed_event};

pub(crate) struct ConnectionAnnouncer {
    platform_id: String,
    publisher: RwLock<Option<Arc<dyn EventPublisher>>>,
    announced: Mutex<ConnectionState>,
}

impl ConnectionAnnouncer {
    pub(crate) fn new(platform_id: impl Into<String>) -> Self {
        Self {
            platform_id: platform_id.into(),
            publisher: RwLock::new(None),
            announced: Mutex::new(ConnectionState::Disconnected),
        }
    }

    pub(crate) fn attach(&self, publisher: Arc<dyn EventPublisher>) {
        *self.publisher.write_recover() = Some(publisher);
    }

    pub(crate) fn announce(&self, state: ConnectionState, transition: ConnectionTransition) {
        let changed = {
            let mut announced = self.announced.lock_recover();
            if *announced == state {
                false
            } else {
                *announced = state;
                true
            }
        };
        let publisher = self.publisher.read_recover().clone();
        if changed && let Some(publisher) = publisher {
            publisher.publish(connection_state_changed_event(
                &self.platform_id,
                state,
                transition,
            ));
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    use forge_events::test_support::CapturingPublisher;

    const PLATFORM: &str = "donatello";

    fn attached() -> (ConnectionAnnouncer, Arc<CapturingPublisher>) {
        let recorder = Arc::new(CapturingPublisher::default());
        let announcer = ConnectionAnnouncer::new(PLATFORM);
        announcer.attach(Arc::clone(&recorder) as Arc<dyn EventPublisher>);
        (announcer, recorder)
    }

    fn announcements(recorder: &CapturingPublisher) -> Vec<(String, ConnectionState, bool)> {
        recorder
            .events()
            .iter()
            .map(|event| {
                (
                    event.payload["platform_id"].as_str().unwrap().to_owned(),
                    serde_json::from_value(event.payload["state"].clone()).unwrap(),
                    event.payload["expected"].as_bool().unwrap(),
                )
            })
            .collect()
    }

    mod announce {
        use super::*;

        #[test]
        fn state_change_publishes_platform_state_with_its_transition() {
            let (announcer, recorder) = attached();

            announcer.announce(ConnectionState::Connected, ConnectionTransition::Expected);
            announcer.announce(
                ConnectionState::Reconnecting,
                ConnectionTransition::Unexpected,
            );

            assert_eq!(
                announcements(&recorder),
                [
                    (PLATFORM.to_owned(), ConnectionState::Connected, true),
                    (PLATFORM.to_owned(), ConnectionState::Reconnecting, false),
                ]
            );
        }

        #[test]
        fn repeating_announced_state_publishes_nothing() {
            let (announcer, recorder) = attached();

            announcer.announce(ConnectionState::Connected, ConnectionTransition::Expected);
            announcer.announce(ConnectionState::Connected, ConnectionTransition::Unexpected);

            assert_eq!(announcements(&recorder).len(), 1);
        }

        #[test]
        fn disconnected_from_initial_state_publishes_nothing() {
            let (announcer, recorder) = attached();

            announcer.announce(
                ConnectionState::Disconnected,
                ConnectionTransition::Unexpected,
            );

            assert!(announcements(&recorder).is_empty());
        }
    }

    mod attach {
        use super::*;

        #[test]
        fn state_announced_before_attach_is_tracked_without_publishing() {
            let recorder = Arc::new(CapturingPublisher::default());
            let announcer = ConnectionAnnouncer::new(PLATFORM);
            announcer.announce(ConnectionState::Connected, ConnectionTransition::Expected);
            announcer.attach(Arc::clone(&recorder) as Arc<dyn EventPublisher>);

            announcer.announce(ConnectionState::Connected, ConnectionTransition::Expected);
            announcer.announce(
                ConnectionState::Disconnected,
                ConnectionTransition::Expected,
            );

            assert_eq!(
                announcements(&recorder),
                [(PLATFORM.to_owned(), ConnectionState::Disconnected, true)]
            );
        }

        #[test]
        fn later_attach_stops_publishing_to_retired_publisher() {
            let (announcer, retired) = attached();
            announcer.announce(ConnectionState::Connected, ConnectionTransition::Expected);

            announcer.attach(Arc::new(CapturingPublisher::default()) as Arc<dyn EventPublisher>);
            announcer.announce(
                ConnectionState::Reconnecting,
                ConnectionTransition::Unexpected,
            );

            assert_eq!(announcements(&retired).len(), 1);
        }

        #[test]
        fn later_attach_publishes_following_announcements_to_new_publisher() {
            let (announcer, _retired) = attached();
            announcer.announce(ConnectionState::Connected, ConnectionTransition::Expected);
            let current = Arc::new(CapturingPublisher::default());

            announcer.attach(Arc::clone(&current) as Arc<dyn EventPublisher>);
            announcer.announce(
                ConnectionState::Reconnecting,
                ConnectionTransition::Unexpected,
            );

            assert_eq!(
                announcements(&current),
                [(PLATFORM.to_owned(), ConnectionState::Reconnecting, false)]
            );
        }
    }
}
