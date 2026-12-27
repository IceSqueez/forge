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

#[cfg(test)]
mod tests {
    use forge_platform_core::{AccountRoleState, AccountRoleStatus};
    use rstest::rstest;
    use wiremock::ResponseTemplate;

    use super::*;
    use crate::bot_account::BotModerator;
    use crate::test_support::MockTransport;
    use crate::test_support::bot_account::BotHarness;

    fn bot() -> AccountRoleId {
        AccountRoleId::new(BOT_ROLE)
    }

    fn port(harness: &BotHarness) -> TwitchAccountRoles {
        TwitchAccountRoles::new(Arc::clone(&harness.bot))
    }

    fn bot_status(roles: &TwitchAccountRoles) -> AccountRoleStatus {
        roles.watch().current().roles[&bot()].clone()
    }

    async fn not_moderator_bot(after_lookup: Result<serde_json::Value, TwitchError>) -> BotHarness {
        let harness = BotHarness::connected().await;
        harness
            .broadcaster
            .route_to(Arc::new(MockTransport::returning_sequence(vec![
                Ok(serde_json::json!({"data": []})),
                after_lookup,
            ])));
        harness.bot.refresh_moderator_status().await;
        assert_eq!(harness.bot.moderator_status(), BotModerator::NotModerator);
        harness
    }

    fn bot_is_vip() -> Result<serde_json::Value, TwitchError> {
        Err(TwitchError::Http {
            status: forge_net::status::UNPROCESSABLE_ENTITY,
            body: String::new(),
        })
    }

    mod sign_in {
        use super::*;

        #[tokio::test]
        async fn offers_device_code_for_bot_role() {
            let harness = BotHarness::without_bot_row().await;

            let sign_in = port(&harness).sign_in(&bot());

            assert!(matches!(sign_in, Some(AccountRoleSignIn::DeviceCode(_))));
        }

        #[tokio::test]
        async fn offers_nothing_for_foreign_role() {
            let harness = BotHarness::without_bot_row().await;

            let sign_in = port(&harness).sign_in(&AccountRoleId::new("editor"));

            assert!(sign_in.is_none());
        }
    }

    mod run_operation {
        use super::*;

        #[rstest]
        #[case::foreign_role("editor", MAKE_MODERATOR)]
        #[case::foreign_operation(BOT_ROLE, "make_vip")]
        #[tokio::test]
        async fn is_unsupported_outside_bot_make_moderator(
            #[case] role: &str,
            #[case] operation: &str,
        ) {
            let harness = BotHarness::connected().await;

            let outcome = port(&harness)
                .run_operation(&AccountRoleId::new(role), operation)
                .await;

            assert_eq!(outcome, Err(AccountRoleFailure::Unsupported));
        }

        #[tokio::test]
        async fn make_moderator_success_clears_moderator_remediation() {
            let harness = not_moderator_bot(Ok(serde_json::json!({}))).await;
            let roles = port(&harness);
            assert!(!bot_status(&roles).remediations.is_empty());

            roles.run_operation(&bot(), MAKE_MODERATOR).await.unwrap();

            assert!(bot_status(&roles).remediations.is_empty());
        }

        #[tokio::test]
        async fn make_moderator_failure_reports_failed_with_cause_text() {
            let harness = not_moderator_bot(bot_is_vip()).await;

            let outcome = port(&harness).run_operation(&bot(), MAKE_MODERATOR).await;

            assert_eq!(
                outcome,
                Err(AccountRoleFailure::Failed(
                    TwitchError::BotIsVip.moderator_change_failure().into()
                ))
            );
        }

        #[tokio::test]
        async fn make_moderator_failure_keeps_moderator_remediation() {
            let harness = not_moderator_bot(bot_is_vip()).await;
            let roles = port(&harness);

            let _failed = roles.run_operation(&bot(), MAKE_MODERATOR).await;

            assert!(!bot_status(&roles).remediations.is_empty());
        }

        #[tokio::test]
        async fn make_moderator_asks_primary_sign_in_when_streamer_token_rejected() {
            let harness = not_moderator_bot(Err(TwitchError::ReauthRequired)).await;

            let outcome = port(&harness).run_operation(&bot(), MAKE_MODERATOR).await;

            assert_eq!(
                outcome,
                Err(AccountRoleFailure::PrimarySignInRequired(
                    TwitchError::BroadcasterReauthRequired
                        .moderator_change_failure()
                        .into()
                ))
            );
        }
    }

    mod sign_out {
        use super::*;

        #[tokio::test]
        async fn leaves_bot_role_absent() {
            let harness = BotHarness::connected().await;
            harness
                .mount(
                    "POST",
                    "/revoke",
                    ResponseTemplate::new(reqwest::StatusCode::OK),
                )
                .await;
            let roles = port(&harness);

            roles.sign_out(&bot()).await.unwrap();

            assert_eq!(bot_status(&roles).state, AccountRoleState::Absent);
        }

        #[tokio::test]
        async fn is_unsupported_for_foreign_role() {
            let harness = BotHarness::connected().await;

            let outcome = port(&harness).sign_out(&AccountRoleId::new("editor")).await;

            assert_eq!(outcome, Err(AccountRoleFailure::Unsupported));
        }

        #[tokio::test]
        async fn reports_failed_when_credentials_cannot_be_cleared() {
            let harness = BotHarness::connected().await;
            harness
                .repo
                .fail_loads_with(|| forge_storage::StorageError::Connection {
                    reason: "offline".to_owned(),
                });

            let outcome = port(&harness).sign_out(&bot()).await;

            assert!(
                matches!(outcome, Err(AccountRoleFailure::Failed(_))),
                "{outcome:?}"
            );
        }
    }
}
