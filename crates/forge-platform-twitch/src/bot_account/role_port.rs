use std::sync::Arc;

use async_trait::async_trait;
use forge_events::SenderRole;
use forge_platform_core::{
    AccountRoleDeclaration, AccountRoleFailure, AccountRoleId, AccountRoleOperation,
    AccountRoleOutcome, AccountRoleSignIn, AccountRoleTexts, AccountRolesWatch,
    IntegrationAccountRoles, SetupActionText,
};
use tracing::warn;

use super::TwitchBotAccount;
use super::role_snapshot::{BOT_ROLE, MAKE_MODERATOR};
use super::sign_in_port::BotDeviceCodeSignIn;
use crate::error::TwitchError;
use crate::vocabulary::{labels, messages};

pub(crate) struct TwitchAccountRoles {
    bot: Arc<TwitchBotAccount>,
}

impl TwitchAccountRoles {
    pub(crate) fn new(bot: Arc<TwitchBotAccount>) -> Self {
        Self { bot }
    }
}

#[async_trait]
impl IntegrationAccountRoles for TwitchAccountRoles {
    fn roles(&self) -> Vec<AccountRoleDeclaration> {
        vec![bot_role()]
    }

    fn watch(&self) -> AccountRolesWatch {
        self.bot.roles.watch()
    }

    fn sign_in(&self, role: &AccountRoleId) -> Option<AccountRoleSignIn> {
        is_bot(role).then(|| {
            AccountRoleSignIn::DeviceCode(Arc::new(BotDeviceCodeSignIn::new(Arc::clone(&self.bot))))
        })
    }

    async fn sign_out(&self, role: &AccountRoleId) -> AccountRoleOutcome<()> {
        if !is_bot(role) {
            return Err(AccountRoleFailure::Unsupported);
        }
        self.bot.logout().await.map_err(|error| {
            warn!(error = %error, "twitch bot sign-out failed");
            AccountRoleFailure::Failed(error.bot_sign_out_failure().into())
        })
    }

    async fn run_operation(&self, role: &AccountRoleId, operation: &str) -> AccountRoleOutcome<()> {
        if !is_bot(role) || operation != MAKE_MODERATOR {
            return Err(AccountRoleFailure::Unsupported);
        }
        self.bot.make_moderator().await.map_err(moderator_failure)
    }
}

fn is_bot(role: &AccountRoleId) -> bool {
    role.as_str() == BOT_ROLE
}

fn moderator_failure(error: TwitchError) -> AccountRoleFailure {
    warn!(error = %error, "twitch bot moderator change failed");
    let message = error.moderator_change_failure().into();
    match error {
        TwitchError::BroadcasterReauthRequired => {
            AccountRoleFailure::PrimarySignInRequired(message)
        }
        _ => AccountRoleFailure::Failed(message),
    }
}

fn bot_role() -> AccountRoleDeclaration {
    AccountRoleDeclaration {
        id: AccountRoleId::new(BOT_ROLE),
        texts: AccountRoleTexts {
            title: labels::BOT_SECTION_TITLE.into(),
            intro: labels::BOT_INTRO.into(),
            sign_in: labels::BOT_CONNECT.into(),
            sign_in_advice: labels::BOT_PRIVATE_WINDOW_HINT.into(),
            signing_in_status: labels::BOT_SIGNING_IN.into(),
            absent_status: labels::BOT_NOT_CONNECTED.into(),
            reauth_status: labels::BOT_SIGN_IN_NEEDED.into(),
            reauth_detail: labels::BOT_REAUTH_DETAIL.into(),
            reauth_action: labels::BOT_SIGN_IN_AGAIN.into(),
            sign_out: SetupActionText {
                idle: labels::BOT_DISCONNECT.into(),
                busy: labels::BOT_DISCONNECTING.into(),
            },
            refused_account: messages::bot_sign_in_same_account().into(),
            primary_sign_in: labels::STREAMER_REAUTHORIZE.into(),
        },
        operations: vec![AccountRoleOperation {
            key: MAKE_MODERATOR.to_owned(),
            action: SetupActionText {
                idle: labels::BOT_MAKE_MODERATOR.into(),
                busy: labels::BOT_MAKING_MODERATOR.into(),
            },
        }],
        sends_as: Some(SenderRole::Bot),
    }
}
