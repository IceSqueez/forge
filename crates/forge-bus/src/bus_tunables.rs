#[derive(Debug, Clone)]
pub struct BusTunables {
    pub bus_ring_retention: usize,
    pub bus_observer_capacity: usize,
    pub critical_priority_capacity: usize,
    pub critical_bulk_capacity: usize,
    pub persist_batch_max_rows: usize,
    pub persist_batch_linger_ms: u64,
    pub run_history_capacity: usize,
}

impl Default for BusTunables {
    fn default() -> Self {
        Self {
            bus_ring_retention: 131_072,
            bus_observer_capacity: 65_536,
            critical_priority_capacity: 16_384,
            critical_bulk_capacity: 65_536,
            persist_batch_max_rows: 2_048,
            persist_batch_linger_ms: 0,
            run_history_capacity: 65_536,
        }
    }
}
