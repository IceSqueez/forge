use forge_types::IntegrationId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionsTally {
    pub connections: Vec<(IntegrationId, bool)>,
    pub connected: usize,
    pub total: usize,
}

impl ConnectionsTally {
    pub fn of_enabled(
        connections: &[(IntegrationId, bool)],
        is_enabled: impl Fn(&IntegrationId) -> bool,
    ) -> Self {
        let connections: Vec<(IntegrationId, bool)> = connections
            .iter()
            .filter(|(integ, _)| is_enabled(integ))
            .cloned()
            .collect();
        Self {
            connected: connections.iter().filter(|(_, ok)| *ok).count(),
            total: connections.len(),
            connections,
        }
    }

    pub fn warn(&self) -> bool {
        self.connected < self.total
    }
}
