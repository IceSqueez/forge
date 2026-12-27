use forge_events::SenderRole;
use forge_platform_core::{AccountRoleDeclaration, AccountRoleState, AccountRolesSnapshot};

#[derive(Default)]
pub(crate) struct BotSender {
    connected: bool,
    chosen: bool,
}

impl BotSender {
    pub(crate) fn is_connected(&self) -> bool {
        self.connected
    }

    pub(crate) fn sends_as_bot(&self) -> bool {
        self.chosen && self.connected
    }

    pub(crate) fn choose(&mut self, as_bot: bool) -> bool {
        let next = as_bot && self.connected;
        let changed = self.chosen != next;
        self.chosen = next;
        changed
    }

    pub(crate) fn set_connected(&mut self, connected: bool) -> bool {
        if self.connected == connected {
            return false;
        }
        self.connected = connected;
        if !connected {
            self.chosen = false;
        }
        true
    }
}

pub(crate) fn bot_sender_connected(
    roles: &[AccountRoleDeclaration],
    snapshot: &AccountRolesSnapshot,
) -> bool {
    roles
        .iter()
        .filter(|role| role.sends_as == Some(SenderRole::Bot))
        .filter_map(|role| snapshot.roles.get(&role.id))
        .any(|status| matches!(status.state, AccountRoleState::Connected { .. }))
}
