pub const PLATFORM_DATA_RETENTION_DAYS: u32 = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlatformDataErasure {
    pub chat_messages: u64,
    pub viewers: u64,
    pub bans: u64,
    pub latest_values: u64,
    pub follows: u64,
    pub events: u64,
    pub action_runs: u64,
    pub scheduled_runs: u64,
    pub provisional_user_globals: u64,
    pub provisional_voice_aliases: u64,
}

impl PlatformDataErasure {
    pub fn total_rows(&self) -> u64 {
        self.chat_messages
            + self.viewers
            + self.bans
            + self.latest_values
            + self.follows
            + self.events
            + self.action_runs
            + self.scheduled_runs
            + self.provisional_user_globals
            + self.provisional_voice_aliases
    }
}
