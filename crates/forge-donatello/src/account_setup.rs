use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_platform_core::{
    IntegrationSetup, QuickActionField, QuickActionFieldKind, QuickActionFieldValue, SecretReveal,
    SetupDeclaration, SetupDraft, SetupFailure, SetupField, SetupLink, SetupOutcome, SetupProgress,
    SetupSecret, SetupStep, SetupSuccess, StoredSetup,
};
use forge_storage::has_credentials_for;
use forge_types::{MessageCode, MessageRef, UserText, VerbatimText};

use crate::config::{DONATELLO_POLL_INTERVAL_SECS, MAX_POLL_INTERVAL, MIN_POLL_INTERVAL};
use crate::error::DonatelloError;
use crate::messages::{
    SETUP_POLL_LABEL, SETUP_PROBLEM_COOLING_DOWN, SETUP_PROBLEM_COOLING_DOWN_SOON,
    SETUP_PROBLEM_LOCAL, SETUP_PROBLEM_MALFORMED, SETUP_PROBLEM_MISSING,
    SETUP_PROBLEM_PROFILE_INCOMPLETE, SETUP_PROBLEM_REJECTED, SETUP_PROBLEM_SERVICE_ERROR,
    SETUP_PROBLEM_STORAGE, SETUP_PROBLEM_UNREACHABLE, SETUP_PROBLEM_UNREADABLE, SETUP_TOKEN_LABEL,
    SETUP_TOKEN_PAGE_LINK, SETUP_TOKEN_PLACEHOLDER, SETUP_TOKEN_SAVED, SETUP_TOKEN_SAVED_AS,
    SETUP_TOKEN_WORKS, SETUP_TOKEN_WORKS_AS,
};
use crate::provider::DonatelloProvider;

const TOKEN_PAGE: &str = "https://donatello.to/panel/doc-api";
const TOKEN_FIELD: &str = "token";

fn seconds(interval: Duration) -> i64 {
    i64::try_from(interval.as_secs()).unwrap_or(i64::MAX)
}

fn setup_failure(error: &DonatelloError) -> SetupFailure {
    let message = match error {
        DonatelloError::MissingToken => MessageRef::new(SETUP_PROBLEM_MISSING),
        DonatelloError::MalformedToken => MessageRef::new(SETUP_PROBLEM_MALFORMED),
        DonatelloError::Unauthorized => MessageRef::new(SETUP_PROBLEM_REJECTED),
        DonatelloError::ProfileIncomplete => MessageRef::new(SETUP_PROBLEM_PROFILE_INCOMPLETE),
        DonatelloError::RateLimited {
            retry_after_secs: 0,
        }
        | DonatelloError::RateLimitExhausted => MessageRef::new(SETUP_PROBLEM_COOLING_DOWN_SOON),
        DonatelloError::RateLimited { retry_after_secs } => {
            MessageRef::new(SETUP_PROBLEM_COOLING_DOWN).with_arg("seconds", *retry_after_secs)
        }
        DonatelloError::Http { status } => {
            MessageRef::new(SETUP_PROBLEM_SERVICE_ERROR).with_arg("status", u32::from(*status))
        }
        DonatelloError::Network { .. } => MessageRef::new(SETUP_PROBLEM_UNREACHABLE),
        DonatelloError::MalformedResponse { .. } | DonatelloError::InvalidDonation { .. } => {
            MessageRef::new(SETUP_PROBLEM_UNREADABLE)
        }
        DonatelloError::Credential(_) | DonatelloError::CredentialBundle { .. } => {
            MessageRef::new(SETUP_PROBLEM_STORAGE)
        }
        DonatelloError::ClientInit { .. } | DonatelloError::NoRuntime => {
            MessageRef::new(SETUP_PROBLEM_LOCAL)
        }
    };
    SetupFailure::new(message)
}

fn account_line(nickname: Option<String>, anonymous: MessageCode, named: MessageCode) -> UserText {
    match nickname {
        Some(name) => MessageRef::new(named)
            .with_arg("name", VerbatimText::new(name))
            .into(),
        None => anonymous.into(),
    }
}

fn token_field() -> SetupField {
    SetupField {
        field: QuickActionField {
            key: TOKEN_FIELD.to_owned(),
            label: SETUP_TOKEN_LABEL.into(),
            kind: QuickActionFieldKind::Text,
            default: None,
            placeholder: Some(SETUP_TOKEN_PLACEHOLDER.into()),
            hint: None,
            required: true,
            reads_current: false,
        },
        secret: Some(SetupSecret {
            reveal: SecretReveal::PresenceOnly,
            blank_keeps_stored: false,
        }),
        link: Some(SetupLink {
            label: SETUP_TOKEN_PAGE_LINK.into(),
            url: TOKEN_PAGE,
        }),
    }
}

fn poll_setting() -> QuickActionField {
    QuickActionField {
        key: DONATELLO_POLL_INTERVAL_SECS.name().to_owned(),
        label: SETUP_POLL_LABEL.into(),
        kind: QuickActionFieldKind::Int {
            min: seconds(MIN_POLL_INTERVAL),
            max: seconds(MAX_POLL_INTERVAL),
        },
        default: None,
        placeholder: None,
        hint: None,
        required: false,
        reads_current: true,
    }
}

impl DonatelloProvider {
    async fn probe_draft(&self, draft: &SetupDraft) -> SetupOutcome<SetupSuccess> {
        let account = self
            .verify_token(draft.text(TOKEN_FIELD))
            .await
            .map_err(|error| setup_failure(&error))?;
        Ok(SetupSuccess {
            lines: vec![account_line(
                account.nickname,
                SETUP_TOKEN_WORKS,
                SETUP_TOKEN_WORKS_AS,
            )],
            saved_target: None,
        })
    }

    async fn commit_draft(&self, draft: &SetupDraft) -> SetupOutcome<SetupSuccess> {
        let account = self
            .save_token(draft.text(TOKEN_FIELD))
            .await
            .map_err(|error| setup_failure(&error))?;
        Ok(SetupSuccess {
            lines: vec![account_line(
                account.nickname,
                SETUP_TOKEN_SAVED,
                SETUP_TOKEN_SAVED_AS,
            )],
            saved_target: None,
        })
    }
}

#[async_trait]
impl IntegrationSetup for DonatelloProvider {
    fn declaration(&self) -> SetupDeclaration {
        SetupDeclaration {
            fields: vec![token_field()],
            live_settings: vec![poll_setting()],
            target_choice: None,
            probes: true,
            forgets: true,
        }
    }

    async fn stored(&self) -> SetupOutcome<StoredSetup> {
        let token_stored = has_credentials_for(self.creds.as_ref(), self.poll.id())
            .await
            .map_err(|_| SetupFailure::new(SETUP_PROBLEM_STORAGE))?;
        Ok(StoredSetup {
            stored_secrets: token_stored
                .then(|| TOKEN_FIELD.to_owned())
                .into_iter()
                .collect(),
            live_values: [(
                DONATELLO_POLL_INTERVAL_SECS.name().to_owned(),
                QuickActionFieldValue::Int(seconds(self.poll_status().poll_interval)),
            )]
            .into(),
            ..StoredSetup::default()
        })
    }

    fn probe(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        SetupProgress::settling(async move { SetupStep::from(self.probe_draft(&draft).await) })
    }

    fn commit(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        SetupProgress::settling(async move { SetupStep::from(self.commit_draft(&draft).await) })
    }

    async fn forget(&self) -> SetupOutcome<()> {
        self.remove_token()
            .await
            .map(|_| ())
            .map_err(|error| setup_failure(&error))
    }

    async fn adjust(
        &self,
        key: &str,
        value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue> {
        match value {
            QuickActionFieldValue::Int(requested) if key == DONATELLO_POLL_INTERVAL_SECS.name() => {
                let requested = Duration::from_secs(u64::try_from(requested).unwrap_or_default());
                Ok(QuickActionFieldValue::Int(seconds(
                    self.set_poll_interval(requested),
                )))
            }
            _ => Err(SetupFailure::new(SETUP_PROBLEM_LOCAL)),
        }
    }
}
