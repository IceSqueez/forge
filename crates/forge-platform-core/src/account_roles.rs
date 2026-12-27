use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use forge_events::SenderRole;
use forge_types::UserText;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::auth::{DeviceCodeSignIn, LoopbackSignIn};
use crate::collections::RevisionWait;
use crate::setup::SetupActionText;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountRoleId(String);

impl AccountRoleId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AccountRoleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRoleTexts {
    pub title: UserText,
    pub intro: UserText,
    pub sign_in: UserText,
    pub sign_in_advice: UserText,
    pub signing_in_status: UserText,
    pub absent_status: UserText,
    pub reauth_status: UserText,
    pub reauth_detail: UserText,
    pub reauth_action: UserText,
    pub sign_out: SetupActionText,
    pub refused_account: UserText,
    pub primary_sign_in: UserText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRoleOperation {
    pub key: String,
    pub action: SetupActionText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRoleDeclaration {
    pub id: AccountRoleId,
    pub texts: AccountRoleTexts,
    pub operations: Vec<AccountRoleOperation>,
    pub sends_as: Option<SenderRole>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountRoleState {
    Absent,
    Connected {
        account: String,
    },
    ReauthRequired {
        account: String,
        fallback: Option<UserText>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRoleRemediation {
    pub operation: String,
    pub note: UserText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRoleStatus {
    pub state: AccountRoleState,
    pub remediations: Vec<AccountRoleRemediation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSenderLine {
    pub label: UserText,
    pub account: String,
    pub role: UserText,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountRolesSnapshot {
    pub roles: BTreeMap<AccountRoleId, AccountRoleStatus>,
    pub sender: Option<AccountSenderLine>,
}

#[derive(Debug)]
pub struct AccountRolesSignal(watch::Sender<AccountRolesSnapshot>);

impl AccountRolesSignal {
    pub fn new(initial: AccountRolesSnapshot) -> Self {
        Self(watch::Sender::new(initial))
    }

    pub fn update(&self, change: impl FnOnce(&mut AccountRolesSnapshot)) {
        self.0.send_if_modified(|current| {
            let before = current.clone();
            change(current);
            *current != before
        });
    }

    pub fn watch(&self) -> AccountRolesWatch {
        AccountRolesWatch(self.0.subscribe())
    }
}

impl Default for AccountRolesSignal {
    fn default() -> Self {
        Self::new(AccountRolesSnapshot::default())
    }
}

#[derive(Debug, Clone)]
pub struct AccountRolesWatch(watch::Receiver<AccountRolesSnapshot>);

impl AccountRolesWatch {
    pub fn current(&self) -> AccountRolesSnapshot {
        self.0.borrow().clone()
    }

    pub async fn changed(&mut self) -> RevisionWait {
        match self.0.changed().await {
            Ok(()) => RevisionWait::Changed,
            Err(_) => RevisionWait::SignalDropped,
        }
    }
}

#[derive(Clone)]
pub enum AccountRoleSignIn {
    DeviceCode(Arc<dyn DeviceCodeSignIn>),
    Loopback(Arc<dyn LoopbackSignIn>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountRoleFailure {
    Failed(UserText),
    PrimarySignInRequired(UserText),
    Unsupported,
}

impl fmt::Display for AccountRoleFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(message) | Self::PrimarySignInRequired(message) => {
                f.write_str(&message.code_or_text())
            }
            Self::Unsupported => f.write_str("operation is not offered by this account role"),
        }
    }
}

impl std::error::Error for AccountRoleFailure {}

pub type AccountRoleOutcome<T> = Result<T, AccountRoleFailure>;

#[async_trait]
pub trait IntegrationAccountRoles: Send + Sync {
    fn roles(&self) -> Vec<AccountRoleDeclaration>;

    fn watch(&self) -> AccountRolesWatch;

    fn sign_in(&self, role: &AccountRoleId) -> Option<AccountRoleSignIn>;

    async fn sign_out(&self, role: &AccountRoleId) -> AccountRoleOutcome<()>;

    async fn run_operation(&self, role: &AccountRoleId, operation: &str) -> AccountRoleOutcome<()> {
        let _ = (role, operation);
        Err(AccountRoleFailure::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use forge_types::VerbatimText;

    use super::*;

    fn poll_once(watch: &mut AccountRolesWatch) -> Option<RevisionWait> {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let changed = std::pin::pin!(watch.changed());
        match changed.poll(&mut context) {
            std::task::Poll::Ready(wait) => Some(wait),
            std::task::Poll::Pending => None,
        }
    }

    fn connected_bot() -> AccountRolesSnapshot {
        AccountRolesSnapshot {
            roles: BTreeMap::from([(
                AccountRoleId::new("bot"),
                AccountRoleStatus {
                    state: AccountRoleState::Connected {
                        account: "@helper".to_owned(),
                    },
                    remediations: Vec::new(),
                },
            )]),
            sender: Some(AccountSenderLine {
                label: VerbatimText::new("Sent as").into(),
                account: "@helper".to_owned(),
                role: VerbatimText::new("bot").into(),
            }),
        }
    }

    mod signal {
        use super::*;

        #[test]
        fn update_notifies_watcher_when_snapshot_changes() {
            let signal = AccountRolesSignal::default();
            let mut watch = signal.watch();

            signal.update(|current| *current = connected_bot());

            assert_eq!(poll_once(&mut watch), Some(RevisionWait::Changed));
        }

        #[test]
        fn update_stays_silent_when_snapshot_is_rewritten_unchanged() {
            let signal = AccountRolesSignal::new(connected_bot());
            let mut watch = signal.watch();

            signal.update(|current| *current = connected_bot());

            assert_eq!(poll_once(&mut watch), None);
        }

        #[test]
        fn dropping_signal_ends_wait() {
            let signal = AccountRolesSignal::default();
            let mut watch = signal.watch();

            drop(signal);

            assert_eq!(poll_once(&mut watch), Some(RevisionWait::SignalDropped));
        }
    }
}
