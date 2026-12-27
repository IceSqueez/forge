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
