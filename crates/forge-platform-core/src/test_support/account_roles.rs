use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use forge_events::SenderRole;
use forge_types::{MessageCode, MessageRef, RecoverMutex, UserText, VerbatimText};

use crate::{
    AccountRoleDeclaration, AccountRoleFailure, AccountRoleId, AccountRoleOperation,
    AccountRoleOutcome, AccountRoleSignIn, AccountRoleState, AccountRoleStatus, AccountRoleTexts,
    AccountRolesSignal, AccountRolesSnapshot, AccountRolesWatch, DeviceAuthEnd, DeviceCodeAttempt,
    DeviceCodeEndTexts, DeviceCodePrompt, DeviceCodeSignIn, IntegrationAccountRoles, PlatformError,
    PollCadence, SetupActionText, SignInCancelled,
};

pub const SCRIPTED_USER_CODE: &str = "WDJBMKHT";
pub const SCRIPTED_VERIFICATION_URI: &str = "https://example.invalid/activate";
pub const SCRIPTED_CODE_LIFETIME: Duration = Duration::from_secs(1800);
pub const SCRIPTED_POLL_INTERVAL: Duration = Duration::from_secs(5);

pub fn role_text(role: &str, field: &str) -> String {
    format!("{role} {field}")
}

fn verbatim(text: String) -> UserText {
    VerbatimText::new(text).into()
}

fn action_text(idle: String) -> SetupActionText {
    SetupActionText {
        busy: verbatim(format!("{idle} busy")),
        idle: verbatim(idle),
    }
}

pub fn scripted_role(id: &str, sends_as: Option<SenderRole>) -> AccountRoleDeclaration {
    let text = |field: &str| verbatim(role_text(id, field));
    AccountRoleDeclaration {
        id: AccountRoleId::new(id),
        texts: AccountRoleTexts {
            title: text("title"),
            intro: text("intro"),
            sign_in: text("sign in"),
            sign_in_advice: text("sign in advice"),
            signing_in_status: text("signing in"),
            absent_status: text("absent"),
            reauth_status: text("reauth status"),
            reauth_detail: text("reauth detail"),
            reauth_action: text("reauth action"),
            sign_out: action_text(role_text(id, "sign out")),
            refused_account: text("refused account"),
            primary_sign_in: text("primary sign in"),
        },
        operations: Vec::new(),
        sends_as,
    }
}

pub fn scripted_operation(key: &str) -> AccountRoleOperation {
    AccountRoleOperation {
        key: key.to_owned(),
        action: action_text(format!("run {key}")),
    }
}

pub fn role_status(state: AccountRoleState) -> AccountRoleStatus {
    AccountRoleStatus {
        state,
        remediations: Vec::new(),
    }
}

pub fn connected_as(account: &str) -> AccountRoleState {
    AccountRoleState::Connected {
        account: account.to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleCall {
    SignOut(AccountRoleId),
    Operation(AccountRoleId, String),
}

pub struct ScriptedAccountRoles {
    roles: Vec<AccountRoleDeclaration>,
    signal: AccountRolesSignal,
    sign_ins: HashMap<AccountRoleId, AccountRoleSignIn>,
    sign_out_outcome: AccountRoleOutcome<()>,
    operation_outcomes: HashMap<String, AccountRoleOutcome<()>>,
    calls: Mutex<Vec<RoleCall>>,
}

impl ScriptedAccountRoles {
    pub fn declaring(roles: impl IntoIterator<Item = AccountRoleDeclaration>) -> Self {
        Self {
            roles: roles.into_iter().collect(),
            signal: AccountRolesSignal::default(),
            sign_ins: HashMap::new(),
            sign_out_outcome: Ok(()),
            operation_outcomes: HashMap::new(),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn starting_at(self, snapshot: AccountRolesSnapshot) -> Self {
        self.signal.update(|current| *current = snapshot);
        self
    }

    pub fn signs_in_with(mut self, role: &str, sign_in: AccountRoleSignIn) -> Self {
        self.sign_ins.insert(AccountRoleId::new(role), sign_in);
        self
    }

    pub fn signs_out_with(self, outcome: AccountRoleOutcome<()>) -> Self {
        Self {
            sign_out_outcome: outcome,
            ..self
        }
    }

    pub fn runs(mut self, operation: &str, outcome: AccountRoleOutcome<()>) -> Self {
        self.operation_outcomes
            .insert(operation.to_owned(), outcome);
        self
    }

    pub fn shared(self) -> Arc<Self> {
        Arc::new(self)
    }

    pub fn publish(&self, change: impl FnOnce(&mut AccountRolesSnapshot)) {
        self.signal.update(change);
    }

    pub fn set_status(&self, role: &str, status: AccountRoleStatus) {
        self.publish(|snapshot| {
            snapshot.roles.insert(AccountRoleId::new(role), status);
        });
    }

    pub fn calls(&self) -> Vec<RoleCall> {
        self.calls.lock_recover().clone()
    }
}

#[async_trait]
impl IntegrationAccountRoles for ScriptedAccountRoles {
    fn roles(&self) -> Vec<AccountRoleDeclaration> {
        self.roles.clone()
    }

    fn watch(&self) -> AccountRolesWatch {
        self.signal.watch()
    }

    fn sign_in(&self, role: &AccountRoleId) -> Option<AccountRoleSignIn> {
        self.sign_ins.get(role).cloned()
    }

    async fn sign_out(&self, role: &AccountRoleId) -> AccountRoleOutcome<()> {
        self.calls
            .lock_recover()
            .push(RoleCall::SignOut(role.clone()));
        self.sign_out_outcome.clone()
    }

    async fn run_operation(&self, role: &AccountRoleId, operation: &str) -> AccountRoleOutcome<()> {
        self.calls
            .lock_recover()
            .push(RoleCall::Operation(role.clone(), operation.to_owned()));
        self.operation_outcomes
            .get(operation)
            .cloned()
            .unwrap_or(Err(AccountRoleFailure::Unsupported))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceCodeEnding {
    Granted,
    Ended(DeviceAuthEnd),
    AwaitingCancel,
}

pub struct ScriptedDeviceCodeSignIn {
    ending: DeviceCodeEnding,
    user_codes: Vec<String>,
    verification_uri: String,
    end_texts: DeviceCodeEndTexts,
    attempts: AtomicUsize,
}

impl ScriptedDeviceCodeSignIn {
    pub fn ending(ending: DeviceCodeEnding) -> Self {
        let denied = MessageRef::new(MessageCode::from_static("scripted", "sign_in_denied"));
        Self {
            ending,
            user_codes: vec![SCRIPTED_USER_CODE.to_owned()],
            verification_uri: SCRIPTED_VERIFICATION_URI.to_owned(),
            end_texts: DeviceCodeEndTexts {
                denied: denied.clone(),
                unsafe_link: denied,
            },
            attempts: AtomicUsize::new(0),
        }
    }

    pub fn issuing_codes<const N: usize>(mut self, codes: [&str; N]) -> Self {
        self.user_codes = codes.into_iter().map(str::to_owned).collect();
        self
    }

    pub fn linking_to(mut self, verification_uri: &str) -> Self {
        verification_uri.clone_into(&mut self.verification_uri);
        self
    }

    pub fn with_end_texts(mut self, end_texts: DeviceCodeEndTexts) -> Self {
        self.end_texts = end_texts;
        self
    }

    pub fn shared(self) -> Arc<Self> {
        Arc::new(self)
    }

    fn next_user_code(&self) -> String {
        let attempt = self.attempts.fetch_add(1, Ordering::Relaxed);
        self.user_codes
            .get(attempt)
            .or(self.user_codes.last())
            .cloned()
            .unwrap_or_default()
    }
}

struct ScriptedDeviceCodeAttempt {
    ending: DeviceCodeEnding,
    user_code: String,
    verification_uri: String,
}

impl DeviceCodeSignIn for ScriptedDeviceCodeSignIn {
    fn attempt(&self) -> Box<dyn DeviceCodeAttempt> {
        Box::new(ScriptedDeviceCodeAttempt {
            ending: self.ending,
            user_code: self.next_user_code(),
            verification_uri: self.verification_uri.clone(),
        })
    }

    fn end_texts(&self) -> DeviceCodeEndTexts {
        self.end_texts.clone()
    }
}

#[async_trait]
impl DeviceCodeAttempt for ScriptedDeviceCodeAttempt {
    async fn start(&mut self) -> Result<DeviceCodePrompt, PlatformError> {
        Ok(DeviceCodePrompt {
            user_code: self.user_code.clone(),
            verification_uri: self.verification_uri.clone(),
            expires_at: SystemTime::now() + SCRIPTED_CODE_LIFETIME,
            poll_cadence: PollCadence::fixed(SCRIPTED_POLL_INTERVAL),
            requested_scopes: &[],
        })
    }

    async fn complete(self: Box<Self>, cancelled: SignInCancelled) -> Result<(), PlatformError> {
        match self.ending {
            DeviceCodeEnding::Granted => Ok(()),
            DeviceCodeEnding::Ended(end) => Err(PlatformError::DeviceAuthEnded(end)),
            DeviceCodeEnding::AwaitingCancel => {
                cancelled.await;
                Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled))
            }
        }
    }
}
