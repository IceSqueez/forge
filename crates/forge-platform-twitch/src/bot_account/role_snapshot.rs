use std::collections::BTreeMap;

use forge_platform_core::{
    AccountRoleId, AccountRoleRemediation, AccountRoleState, AccountRoleStatus,
    AccountRolesSnapshot, AccountSenderLine,
};

use super::{BotModerator, BotStatus};
use crate::vocabulary::{labels, messages};

pub(super) const BOT_ROLE: &str = "bot";
pub(super) const MAKE_MODERATOR: &str = "make_moderator";

pub(super) fn roles_snapshot(
    status: &BotStatus,
    moderator: BotModerator,
    streamer_login: Option<&str>,
) -> AccountRolesSnapshot {
    let bot = AccountRoleStatus {
        state: role_state(status, streamer_login),
        remediations: remediations(status, moderator),
    };
    AccountRolesSnapshot {
        roles: BTreeMap::from([(AccountRoleId::new(BOT_ROLE), bot)]),
        sender: sender_line(status, streamer_login),
    }
}

fn role_state(status: &BotStatus, streamer_login: Option<&str>) -> AccountRoleState {
    match status {
        BotStatus::NotConnected => AccountRoleState::Absent,
        BotStatus::Connected { login } => AccountRoleState::Connected {
            account: handle(login),
        },
        BotStatus::ReauthRequired { login } => AccountRoleState::ReauthRequired {
            account: handle(login),
            fallback: streamer_login.map(|streamer| messages::bot_fallback_active(streamer).into()),
        },
    }
}

fn remediations(status: &BotStatus, moderator: BotModerator) -> Vec<AccountRoleRemediation> {
    let needs_moderator =
        matches!(status, BotStatus::Connected { .. }) && moderator == BotModerator::NotModerator;
    needs_moderator
        .then(|| AccountRoleRemediation {
            operation: MAKE_MODERATOR.to_owned(),
            note: labels::BOT_NOT_MODERATOR_NOTE.into(),
        })
        .into_iter()
        .collect()
}

fn sender_line(status: &BotStatus, streamer_login: Option<&str>) -> Option<AccountSenderLine> {
    let (account, role) = match status {
        BotStatus::Connected { login } => (login.as_str(), labels::SENT_AS_BOT),
        BotStatus::NotConnected | BotStatus::ReauthRequired { .. } => {
            (streamer_login?, labels::SENT_AS_STREAMER)
        }
    };
    Some(AccountSenderLine {
        label: labels::SENT_AS.into(),
        account: handle(account),
        role: role.into(),
    })
}

fn handle(login: &str) -> String {
    format!("@{login}")
}

#[cfg(test)]
mod tests {
    use forge_platform_core::AccountRoleState;
    use forge_types::UserText;
    use rstest::rstest;

    use super::*;

    const BOT: &str = "helper_bot";
    const STREAMER: &str = "streamer";

    fn connected() -> BotStatus {
        BotStatus::Connected {
            login: BOT.to_owned(),
        }
    }

    fn reauth() -> BotStatus {
        BotStatus::ReauthRequired {
            login: BOT.to_owned(),
        }
    }

    fn bot_status(snapshot: &AccountRolesSnapshot) -> &AccountRoleStatus {
        &snapshot.roles[&AccountRoleId::new(BOT_ROLE)]
    }

    mod role_state {
        use super::*;

        #[test]
        fn is_absent_when_bot_not_connected() {
            let snapshot = roles_snapshot(&BotStatus::NotConnected, BotModerator::Unknown, None);

            assert_eq!(bot_status(&snapshot).state, AccountRoleState::Absent);
        }

        #[test]
        fn shows_bot_handle_when_connected() {
            let snapshot = roles_snapshot(&connected(), BotModerator::Moderator, Some(STREAMER));

            assert_eq!(
                bot_status(&snapshot).state,
                AccountRoleState::Connected {
                    account: "@helper_bot".to_owned()
                }
            );
        }

        #[test]
        fn reauth_names_streamer_fallback_when_streamer_known() {
            let snapshot = roles_snapshot(&reauth(), BotModerator::Unknown, Some(STREAMER));

            assert_eq!(
                bot_status(&snapshot).state,
                AccountRoleState::ReauthRequired {
                    account: "@helper_bot".to_owned(),
                    fallback: Some(UserText::from(messages::bot_fallback_active(STREAMER))),
                }
            );
        }

        #[test]
        fn reauth_has_no_fallback_when_streamer_unknown() {
            let snapshot = roles_snapshot(&reauth(), BotModerator::Unknown, None);

            assert_eq!(
                bot_status(&snapshot).state,
                AccountRoleState::ReauthRequired {
                    account: "@helper_bot".to_owned(),
                    fallback: None,
                }
            );
        }
    }

    mod remediations {
        use super::*;

        #[test]
        fn offers_make_moderator_when_connected_bot_is_not_moderator() {
            let snapshot = roles_snapshot(&connected(), BotModerator::NotModerator, Some(STREAMER));

            assert_eq!(
                bot_status(&snapshot).remediations,
                vec![AccountRoleRemediation {
                    operation: MAKE_MODERATOR.to_owned(),
                    note: labels::BOT_NOT_MODERATOR_NOTE.into(),
                }]
            );
        }

        #[rstest]
        #[case::connected_moderator(connected(), BotModerator::Moderator)]
        #[case::connected_unknown(connected(), BotModerator::Unknown)]
        #[case::reauth_not_moderator(reauth(), BotModerator::NotModerator)]
        #[case::absent_not_moderator(BotStatus::NotConnected, BotModerator::NotModerator)]
        fn are_empty_unless_connected_bot_is_not_moderator(
            #[case] status: BotStatus,
            #[case] moderator: BotModerator,
        ) {
            let snapshot = roles_snapshot(&status, moderator, Some(STREAMER));

            assert!(bot_status(&snapshot).remediations.is_empty());
        }
    }

    mod sender_line {
        use super::*;

        fn line(account: &str, role: forge_types::MessageCode) -> Option<AccountSenderLine> {
            Some(AccountSenderLine {
                label: labels::SENT_AS.into(),
                account: account.to_owned(),
                role: role.into(),
            })
        }

        #[rstest]
        #[case::streamer_known(Some(STREAMER))]
        #[case::streamer_unknown(None)]
        fn names_bot_when_bot_connected(#[case] streamer: Option<&str>) {
            let snapshot = roles_snapshot(&connected(), BotModerator::Moderator, streamer);

            assert_eq!(snapshot.sender, line("@helper_bot", labels::SENT_AS_BOT));
        }

        #[rstest]
        #[case::bot_absent(BotStatus::NotConnected)]
        #[case::bot_needs_reauth(reauth())]
        fn names_streamer_when_bot_cannot_send(#[case] status: BotStatus) {
            let snapshot = roles_snapshot(&status, BotModerator::Unknown, Some(STREAMER));

            assert_eq!(snapshot.sender, line("@streamer", labels::SENT_AS_STREAMER));
        }

        #[rstest]
        #[case::bot_absent(BotStatus::NotConnected)]
        #[case::bot_needs_reauth(reauth())]
        fn is_absent_when_neither_account_can_send(#[case] status: BotStatus) {
            let snapshot = roles_snapshot(&status, BotModerator::Unknown, None);

            assert_eq!(snapshot.sender, None);
        }
    }
}
