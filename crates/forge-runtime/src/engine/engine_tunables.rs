#[derive(Debug, Clone)]
pub struct EngineTunables {
    pub max_nesting_depth: u32,
    pub condition_op_limit: u64,
    pub condition_wall_time_ms: u64,
    pub max_cooldown_entries: usize,
}

impl Default for EngineTunables {
    fn default() -> Self {
        Self {
            max_nesting_depth: 32,
            condition_op_limit: 10_000,
            condition_wall_time_ms: 50,
            max_cooldown_entries: 4096,
        }
    }
}
