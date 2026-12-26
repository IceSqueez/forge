#[derive(Default)]
pub struct BotPresence {
    connected: bool,
    composer_sends_as_bot: bool,
}

impl BotPresence {
    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn composer_sends_as_bot(&self) -> bool {
        self.composer_sends_as_bot && self.connected
    }

    pub fn set_composer_sends_as_bot(&mut self, as_bot: bool) -> bool {
        let next = as_bot && self.connected;
        let changed = self.composer_sends_as_bot != next;
        self.composer_sends_as_bot = next;
        changed
    }

    pub fn set_connected(&mut self, connected: bool) -> bool {
        if self.connected == connected {
            return false;
        }
        self.connected = connected;
        if !connected {
            self.composer_sends_as_bot = false;
        }
        true
    }
}
