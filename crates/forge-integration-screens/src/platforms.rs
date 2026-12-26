use std::sync::Arc;

use forge_events::{ConnectionState, Event, PlatformConnectionChanged, TypedEvent};
use forge_platform_core::{BuiltinStatus, RevisionWait};
use forge_types::IntegrationId;
use gpui::{App, Entity};

use forge_host::integrations::BuiltinRegistry;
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
