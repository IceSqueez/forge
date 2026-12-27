use std::sync::Arc;

use forge_events::{ConnectionState, Event, PlatformConnectionChanged, TypedEvent};
use forge_platform_core::{BuiltinStatus, RevisionWait};
use forge_types::IntegrationId;
use gpui::{App, Entity};

use forge_host::BuiltinRegistry;
use forge_integration_presence::connection_roster;

pub struct PlatformConnectivity {
    connections: Vec<(IntegrationId, bool)>,
    roster_len: usize,
}

impl Default for PlatformConnectivity {
    fn default() -> Self {
        let connections: Vec<(IntegrationId, bool)> = connection_roster()
            .into_iter()
            .map(|id| (id, false))
            .collect();
        Self {
            roster_len: connections.len(),
            connections,
        }
    }
}

impl PlatformConnectivity {
    pub fn apply_event(&mut self, event: &Event) -> bool {
        let Some(change) = PlatformConnectionChanged::from_event(event) else {
            return false;
        };
        let id = IntegrationId::new(change.platform_id.as_str());
        let on_the_roster = self.connections().iter().any(|(entry, _)| *entry == id);
        if on_the_roster {
            self.set_connected(&id, change.state.is_connected());
        }
        on_the_roster
    }

    pub fn connections(&self) -> &[(IntegrationId, bool)] {
        &self.connections[..self.roster_len]
    }

    pub fn is_connected(&self, id: &IntegrationId) -> bool {
        self.connections
            .iter()
            .any(|(entry, connected)| entry == id && *connected)
    }

    pub fn set_connected(&mut self, id: &IntegrationId, connected: bool) -> bool {
        match self.connections.iter_mut().find(|(entry, _)| entry == id) {
            Some(entry) if entry.1 == connected => false,
            Some(entry) => {
                entry.1 = connected;
                true
            }
            None => {
                self.connections.push((id.clone(), connected));
                connected
            }
        }
    }

    pub fn tally_enabled(&self, is_enabled: impl Fn(&IntegrationId) -> bool) -> (usize, usize) {
        self.connections()
            .iter()
            .filter(|(id, _)| is_enabled(id))
            .fold((0, 0), |(connected, total), (_, ok)| {
                (connected + usize::from(*ok), total + 1)
            })
    }

    pub fn seed_from_builtins(&mut self, builtins: &BuiltinRegistry) {
        let roster_len = self.roster_len;
        for (id, connected) in self.connections[..roster_len].iter_mut() {
            *connected = builtins
                .get(id)
                .map(|obj| obj.status.connection() == ConnectionState::Connected)
                .unwrap_or(false);
        }
    }
}

pub(crate) fn apply_connection(
    connectivity: &Entity<PlatformConnectivity>,
    id: &IntegrationId,
    status: &dyn BuiltinStatus,
    cx: &mut App,
) {
    let connected = status.connection() == ConnectionState::Connected;
    connectivity.update(cx, |connectivity, cx| {
        if connectivity.set_connected(id, connected) {
            cx.notify();
        }
    });
}

pub fn mirror_status_connectivity(
    status: Arc<dyn BuiltinStatus>,
    connectivity: &Entity<PlatformConnectivity>,
    cx: &mut App,
) {
    let Some(mut revisions) = status.status_revisions() else {
        return;
    };
    let id = status.id().clone();
    let connectivity = connectivity.clone();
    apply_connection(&connectivity, &id, status.as_ref(), cx);
    cx.spawn(async move |cx| {
        while revisions.changed().await == RevisionWait::Changed {
            cx.update(|cx| apply_connection(&connectivity, &id, status.as_ref(), cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn ids(raw: &[&'static str]) -> Vec<IntegrationId> {
        raw.iter()
            .map(|id| IntegrationId::from_static(id))
            .collect()
    }

    fn off_roster() -> IntegrationId {
        IntegrationId::new("not-on-the-roster")
    }

    const EVERYTHING: &[&str] = &[
        "twitch",
        "youtube",
        "kick",
        "donatello",
        "monobank",
        "obs",
        "vtube",
        "discord",
        "midi",
        "hotkey",
    ];
    const USUAL_SIX: &[&str] = &[
        "twitch",
        "youtube",
        "obs",
        "donatello",
        "monobank",
        "discord",
    ];
    const FIRST_FOUR: &[&str] = &["twitch", "youtube", "obs", "donatello"];

    mod tally_enabled {
        use super::*;

        #[rstest]
        #[case::everything_switched_off(&[], &["twitch", "obs"], (0, 0))]
        #[case::one_of_two_enabled_connected(&["twitch", "kick"], &["twitch", "obs"], (1, 2))]
        #[case::connected_but_switched_off(&["kick"], &["twitch", "obs"], (0, 1))]
        #[case::six_enabled_four_connected(USUAL_SIX, FIRST_FOUR, (4, 6))]
        #[case::donations_and_discord_connected(
            USUAL_SIX,
            &["twitch", "monobank", "discord"],
            (3, 6)
        )]
        #[case::midi_and_hotkeys_off_roster(EVERYTHING, EVERYTHING, (8, 8))]
        #[case::nothing_connected_yet(USUAL_SIX, &[], (0, 6))]
        fn counts_connected_among_enabled(
            #[case] enabled: &[&'static str],
            #[case] connected: &[&'static str],
            #[case] expected: (usize, usize),
        ) {
            let enabled = ids(enabled);
            let mut connectivity = PlatformConnectivity::default();
            for id in ids(connected) {
                connectivity.set_connected(&id, true);
            }

            assert_eq!(
                connectivity.tally_enabled(|id| enabled.contains(id)),
                expected
            );
        }
    }

    mod set_connected {
        use super::*;

        #[rstest]
        #[case::first_sighting_offline(None, false, false)]
        #[case::first_sighting_online(None, true, true)]
        #[case::coming_online(Some(false), true, true)]
        #[case::repeating_online(Some(true), true, false)]
        #[case::dropping_offline(Some(true), false, true)]
        #[case::staying_offline(Some(false), false, false)]
        fn reports_change_only_when_connection_flips(
            #[case] before: Option<bool>,
            #[case] connected: bool,
            #[case] changed: bool,
        ) {
            let mut connectivity = PlatformConnectivity::default();
            if let Some(before) = before {
                connectivity.set_connected(&off_roster(), before);
            }

            assert_eq!(
                connectivity.set_connected(&off_roster(), connected),
                changed
            );
        }

        #[rstest]
        fn reads_back_last_reported_state(#[values(true, false)] connected: bool) {
            let mut connectivity = PlatformConnectivity::default();
            connectivity.set_connected(&off_roster(), !connected);

            connectivity.set_connected(&off_roster(), connected);

            assert_eq!(connectivity.is_connected(&off_roster()), connected);
        }

        #[test]
        fn unreported_service_counts_as_offline() {
            let mut connectivity = PlatformConnectivity::default();
            connectivity.set_connected(&IntegrationId::new("also-not-on-the-roster"), true);

            assert!(!connectivity.is_connected(&off_roster()));
        }

        #[test]
        fn service_outside_roster_stays_off_connection_strip() {
            let mut connectivity = PlatformConnectivity::default();
            let roster: Vec<IntegrationId> = connectivity
                .connections()
                .iter()
                .map(|(id, _)| id.clone())
                .collect();

            connectivity.set_connected(&off_roster(), true);

            let shown: Vec<IntegrationId> = connectivity
                .connections()
                .iter()
                .map(|(id, _)| id.clone())
                .collect();
            assert_eq!(shown, roster);
        }
    }

    mod apply_event {
        use super::*;

        fn connection_event(platform_id: &str, state: ConnectionState) -> Event {
            PlatformConnectionChanged {
                platform_id: platform_id.to_owned(),
                state,
                expected: false,
            }
            .into_event(forge_events::EventSource::Core, None)
        }

        #[rstest]
        #[case::unchanged_offline(None, ConnectionState::Disconnected)]
        #[case::offline_to_retrying(None, ConnectionState::Reconnecting)]
        #[case::coming_online(None, ConnectionState::Connected)]
        #[case::unchanged_online(Some(ConnectionState::Connected), ConnectionState::Connected)]
        fn roster_event_always_reports_change(
            #[case] before: Option<ConnectionState>,
            #[case] state: ConnectionState,
        ) {
            let mut connectivity = PlatformConnectivity::default();
            if let Some(before) = before {
                connectivity.apply_event(&connection_event("obs", before));
            }

            assert!(connectivity.apply_event(&connection_event("obs", state)));
        }

        #[rstest]
        #[case::disconnected(ConnectionState::Disconnected, false)]
        #[case::reconnecting(ConnectionState::Reconnecting, false)]
        #[case::connected(ConnectionState::Connected, true)]
        fn roster_event_sets_connected_only_when_connected(
            #[case] state: ConnectionState,
            #[case] connected: bool,
        ) {
            let mut connectivity = PlatformConnectivity::default();

            connectivity.apply_event(&connection_event("obs", state));

            assert_eq!(
                connectivity.is_connected(&IntegrationId::from_static("obs")),
                connected
            );
        }

        #[test]
        fn event_outside_roster_reports_no_change() {
            let mut connectivity = PlatformConnectivity::default();

            assert!(!connectivity.apply_event(&connection_event(
                off_roster().as_str(),
                ConnectionState::Connected,
            )));
        }

        #[test]
        fn event_outside_roster_leaves_service_offline() {
            let mut connectivity = PlatformConnectivity::default();

            connectivity.apply_event(&connection_event(
                off_roster().as_str(),
                ConnectionState::Connected,
            ));

            assert!(!connectivity.is_connected(&off_roster()));
        }
    }
}
