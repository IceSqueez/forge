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

#[cfg(test)]
mod tests {
    use forge_events::SenderRole;
    use forge_platform_core::test_support::{connected_as, role_status, scripted_role};
    use forge_platform_core::{AccountRoleId, AccountRoleState, AccountRolesSnapshot};
    use rstest::rstest;

    use super::{BotSender, bot_sender_connected};

    fn connected_sender() -> BotSender {
        let mut sender = BotSender::default();
        sender.set_connected(true);
        sender
    }

    mod bot_sender {
        use super::*;

        #[test]
        fn choosing_bot_while_disconnected_keeps_streamer() {
            let mut sender = BotSender::default();

            sender.choose(true);

            assert!(!sender.sends_as_bot());
        }

        #[test]
        fn choosing_bot_while_connected_sends_as_bot() {
            let mut sender = connected_sender();

            sender.choose(true);

            assert!(sender.sends_as_bot());
        }

        #[test]
        fn choosing_current_choice_again_reports_no_change() {
            let mut sender = connected_sender();
            sender.choose(true);

            assert!(!sender.choose(true));
        }

        #[test]
        fn disconnect_resets_choice_to_streamer_across_reconnect() {
            let mut sender = connected_sender();
            sender.choose(true);

            sender.set_connected(false);
            sender.set_connected(true);

            assert!(!sender.sends_as_bot());
        }

        #[test]
        fn repeated_connection_state_reports_no_change() {
            let mut sender = connected_sender();

            assert!(!sender.set_connected(true));
        }
    }

    mod connected_bot {
        use super::*;

        #[rstest]
        #[case::bot_connected(Some(SenderRole::Bot), connected_as("forgebot"), true)]
        #[case::bot_absent(Some(SenderRole::Bot), AccountRoleState::Absent, false)]
        #[case::bot_needs_reauth(
            Some(SenderRole::Bot),
            AccountRoleState::ReauthRequired { account: "forgebot".to_owned(), fallback: None },
            false
        )]
        #[case::streamer_role_connected(
            Some(SenderRole::Streamer),
            connected_as("forgebot"),
            false
        )]
        #[case::role_without_sender_connected(None, connected_as("forgebot"), false)]
        fn counts_only_connected_role_sending_as_bot(
            #[case] sends_as: Option<SenderRole>,
            #[case] state: AccountRoleState,
            #[case] expected: bool,
        ) {
            let snapshot = AccountRolesSnapshot {
                roles: [(AccountRoleId::new("helper"), role_status(state))]
                    .into_iter()
                    .collect(),
                sender: None,
            };

            assert_eq!(
                bot_sender_connected(&[scripted_role("helper", sends_as)], &snapshot),
                expected
            );
        }

        #[test]
        fn bot_role_missing_from_snapshot_is_not_connected() {
            let roles = [scripted_role("helper", Some(SenderRole::Bot))];

            assert!(!bot_sender_connected(
                &roles,
                &AccountRolesSnapshot::default()
            ));
        }
    }
}
