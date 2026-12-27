use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    IntegrationSetup, QuickActionField, QuickActionFieldKind, QuickActionFieldValue, SecretReveal,
    SetupDeclaration, SetupDraft, SetupFailure, SetupField, SetupLink, SetupOutcome, SetupProgress,
    SetupSecret, SetupStep, SetupSuccess, SetupTarget, SetupTargetChoice, StoredSetup,
};
use forge_storage::has_credentials_for;
use forge_types::{MessageRef, UserText, VerbatimText};

use crate::error::MonobankError;
use crate::jar::{JarId, MonobankJar};
use crate::messages::{
    SETUP_JAR_GOAL, SETUP_JAR_NONE, SETUP_JAR_SAVED, SETUP_JAR_UNTITLED,
    SETUP_PROBLEM_COOLING_DOWN, SETUP_PROBLEM_COOLING_DOWN_SOON, SETUP_PROBLEM_JAR_NOT_FOUND,
    SETUP_PROBLEM_LOCAL, SETUP_PROBLEM_MALFORMED, SETUP_PROBLEM_MISSING, SETUP_PROBLEM_NO_JAR,
    SETUP_PROBLEM_REJECTED, SETUP_PROBLEM_SERVICE_ERROR, SETUP_PROBLEM_STORAGE,
    SETUP_PROBLEM_UNREACHABLE, SETUP_PROBLEM_UNREADABLE, SETUP_TOKEN_LABEL, SETUP_TOKEN_PAGE_LINK,
    SETUP_TOKEN_PLACEHOLDER,
};
use crate::provider::MonobankProvider;

const TOKEN_PAGE: &str = "https://api.monobank.ua/";
const TOKEN_FIELD: &str = "token";

fn setup_failure(error: &MonobankError) -> SetupFailure {
    let message = match error {
        MonobankError::MissingToken => MessageRef::new(SETUP_PROBLEM_MISSING),
        MonobankError::MalformedToken => MessageRef::new(SETUP_PROBLEM_MALFORMED),
        MonobankError::Unauthorized => MessageRef::new(SETUP_PROBLEM_REJECTED),
        MonobankError::MissingJar | MonobankError::InvalidJarId => {
            MessageRef::new(SETUP_PROBLEM_NO_JAR)
        }
        MonobankError::JarNotFound => MessageRef::new(SETUP_PROBLEM_JAR_NOT_FOUND),
        MonobankError::CoolingDown {
            retry_after_secs: 0,
        }
        | MonobankError::RateLimited {
            retry_after_secs: 0,
        } => MessageRef::new(SETUP_PROBLEM_COOLING_DOWN_SOON),
        MonobankError::CoolingDown { retry_after_secs }
        | MonobankError::RateLimited { retry_after_secs } => {
            MessageRef::new(SETUP_PROBLEM_COOLING_DOWN).with_arg("seconds", *retry_after_secs)
        }
        MonobankError::Http { status } => {
            MessageRef::new(SETUP_PROBLEM_SERVICE_ERROR).with_arg("status", u32::from(*status))
        }
        MonobankError::Network { .. } => MessageRef::new(SETUP_PROBLEM_UNREACHABLE),
        MonobankError::MalformedResponse { .. } | MonobankError::InvalidDonation { .. } => {
            MessageRef::new(SETUP_PROBLEM_UNREADABLE)
        }
        MonobankError::Credential { .. } => MessageRef::new(SETUP_PROBLEM_STORAGE),
        MonobankError::ClientInit { .. } | MonobankError::NoRuntime => {
            MessageRef::new(SETUP_PROBLEM_LOCAL)
        }
    };
    SetupFailure::new(message)
}

fn jar_title(jar: &MonobankJar) -> UserText {
    match &jar.title {
        Some(title) => VerbatimText::new(title.clone()).into(),
        None => SETUP_JAR_UNTITLED.into(),
    }
}

fn target_of(jar: &MonobankJar) -> SetupTarget {
    let currency = jar
        .currency
        .as_ref()
        .map(|currency| VerbatimText::new(currency.to_string()).into());
    let goal = jar.goal.as_ref().map(|goal| {
        MessageRef::new(SETUP_JAR_GOAL)
            .with_arg("goal", VerbatimText::new(goal.formatted()))
            .into()
    });
    SetupTarget {
        id: jar.id.as_str().to_owned(),
        title: jar_title(jar),
        details: currency.into_iter().chain(goal).collect(),
    }
}

fn saved_jar(jar: &MonobankJar) -> SetupSuccess {
    SetupSuccess {
        lines: vec![
            MessageRef::new(SETUP_JAR_SAVED)
                .with_arg("jar", jar_title(jar))
                .into(),
        ],
        saved_target: Some(jar.id.as_str().to_owned()),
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
            blank_keeps_stored: true,
        }),
        link: Some(SetupLink {
            label: SETUP_TOKEN_PAGE_LINK.into(),
            url: TOKEN_PAGE,
        }),
    }
}

impl MonobankProvider {
    async fn probe_draft(&self, draft: &SetupDraft) -> SetupStep {
        let raw = draft.text(TOKEN_FIELD);
        let jars = if raw.is_empty() {
            self.stored_jars().await
        } else {
            self.verify_token(raw).await
        };
        match jars {
            Ok(jars) => SetupStep::ChooseTarget {
                targets: jars.iter().map(target_of).collect(),
            },
            Err(error) => SetupStep::Failed(setup_failure(&error)),
        }
    }

    async fn commit_draft(&self, draft: &SetupDraft) -> SetupOutcome<SetupSuccess> {
        let target = draft
            .target
            .as_deref()
            .ok_or_else(|| SetupFailure::new(SETUP_PROBLEM_NO_JAR))?;
        let target = JarId::parse(target).map_err(|error| setup_failure(&error))?;
        let raw = draft.text(TOKEN_FIELD);
        let jar = if raw.is_empty() {
            self.select_jar(target).await
        } else {
            self.save_token(raw, target).await
        };
        jar.map(|jar| saved_jar(&jar))
            .map_err(|error| setup_failure(&error))
    }

    async fn stored_jar_id(&self) -> Option<String> {
        match self.selected_jar_id().await {
            Ok(jar) => jar.map(|jar| jar.as_str().to_owned()),
            Err(error) => {
                tracing::warn!(%error, "could not read the selected Monobank jar");
                None
            }
        }
    }
}

#[async_trait]
impl IntegrationSetup for MonobankProvider {
    fn declaration(&self) -> SetupDeclaration {
        SetupDeclaration {
            fields: vec![token_field()],
            live_settings: Vec::new(),
            target_choice: Some(SetupTargetChoice {
                none_available: SETUP_JAR_NONE.into(),
            }),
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
            target: self.stored_jar_id().await,
            ..StoredSetup::default()
        })
    }

    fn probe(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        SetupProgress::settling(async move { self.probe_draft(&draft).await })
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
        _key: &str,
        _value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue> {
        Err(SetupFailure::new(SETUP_PROBLEM_LOCAL))
    }
}
