use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    IntegrationSetup, QuickActionField, QuickActionFieldKind, QuickActionFieldValue, SecretReveal,
    SetupActionText, SetupDeclaration, SetupDraft, SetupFailure, SetupField, SetupLink,
    SetupOutcome, SetupProgress, SetupSecret, SetupStep, SetupSuccess, SetupTarget,
    SetupTargetChoice, SetupTargetTexts, StoredSetup,
};
use forge_storage::has_credentials_for;
use forge_types::{MessageRef, UserText, VerbatimText};

use crate::error::MonobankError;
use crate::jar::{JarId, MonobankJar};
use crate::messages::{
    SETUP_FORGET_BODY, SETUP_JAR_GOAL, SETUP_JAR_HINT, SETUP_JAR_LABEL, SETUP_JAR_LOAD,
    SETUP_JAR_LOADING, SETUP_JAR_NONE, SETUP_JAR_SAVED, SETUP_JAR_UNTITLED, SETUP_JAR_USE,
    SETUP_PROBLEM_COOLING_DOWN, SETUP_PROBLEM_COOLING_DOWN_SOON, SETUP_PROBLEM_JAR_NOT_FOUND,
    SETUP_PROBLEM_LOCAL, SETUP_PROBLEM_MALFORMED, SETUP_PROBLEM_MISSING, SETUP_PROBLEM_NO_JAR,
    SETUP_PROBLEM_REJECTED, SETUP_PROBLEM_SERVICE_ERROR, SETUP_PROBLEM_STORAGE,
    SETUP_PROBLEM_UNREACHABLE, SETUP_PROBLEM_UNREADABLE, SETUP_SUBTITLE, SETUP_TOKEN_LABEL,
    SETUP_TOKEN_PAGE_LINK, SETUP_TOKEN_PLACEHOLDER,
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

fn jar_texts() -> SetupTargetTexts {
    SetupTargetTexts {
        label: SETUP_JAR_LABEL.into(),
        hint: SETUP_JAR_HINT.into(),
        load: SetupActionText {
            idle: SETUP_JAR_LOAD.into(),
            busy: SETUP_JAR_LOADING.into(),
        },
        confirm: SETUP_JAR_USE.into(),
        forget_body: SETUP_FORGET_BODY.into(),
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
            subtitle: Some(SETUP_SUBTITLE.into()),
            fields: vec![token_field()],
            live_settings: Vec::new(),
            target_choice: Some(SetupTargetChoice {
                none_available: SETUP_JAR_NONE.into(),
                texts: Some(jar_texts()),
            }),
            probes: true,
            forgets: true,
            ..SetupDeclaration::default()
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use forge_test_support::ftl_variables;
    use forge_types::MessageArg;
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::*;
    use crate::messages::MONOBANK_MESSAGES;
    use crate::wire::JarWire;

    const JAR: &str = "jarAAA111";

    fn jar(wire: Value) -> MonobankJar {
        MonobankJar::from_wire(serde_json::from_value::<JarWire>(wire).unwrap()).unwrap()
    }

    fn full_jar() -> MonobankJar {
        jar(json!({
            "id": JAR,
            "title": "На стрім",
            "currencyCode": 980,
            "goal": 1_000_000,
        }))
    }

    fn bare_jar() -> MonobankJar {
        jar(json!({ "id": JAR }))
    }

    fn every_error() -> Vec<MonobankError> {
        vec![
            MonobankError::MissingToken,
            MonobankError::MalformedToken,
            MonobankError::Unauthorized,
            MonobankError::MissingJar,
            MonobankError::JarNotFound,
            MonobankError::InvalidJarId,
            MonobankError::CoolingDown {
                retry_after_secs: 0,
            },
            MonobankError::CoolingDown {
                retry_after_secs: 42,
            },
            MonobankError::RateLimited {
                retry_after_secs: 0,
            },
            MonobankError::RateLimited {
                retry_after_secs: 60,
            },
            MonobankError::Http { status: 503 },
            MonobankError::Network {
                reason: String::new(),
            },
            MonobankError::MalformedResponse {
                reason: String::new(),
            },
            MonobankError::InvalidDonation {
                donation_id: String::new(),
                reason: String::new(),
            },
            MonobankError::Credential {
                reason: String::new(),
            },
            MonobankError::ClientInit {
                reason: String::new(),
            },
            MonobankError::NoRuntime,
        ]
    }

    fn message_of(text: UserText) -> Option<MessageRef> {
        match text {
            UserText::Message(message) => Some(message),
            UserText::Verbatim(_) => None,
        }
    }

    fn nested_messages(message: MessageRef) -> Vec<MessageRef> {
        let nested: Vec<MessageRef> = message
            .args()
            .filter_map(|(_, arg)| match arg {
                MessageArg::Message(nested) => Some(nested.as_ref().clone()),
                _ => None,
            })
            .collect();
        std::iter::once(message).chain(nested).collect()
    }

    fn every_setup_text() -> Vec<UserText> {
        let token = token_field();
        let link = token.link.map(|link| link.label);
        let jar_texts = jar_texts();
        let mut texts: Vec<UserText> = [
            SETUP_SUBTITLE.into(),
            token.field.label,
            SETUP_JAR_NONE.into(),
            jar_texts.label,
            jar_texts.hint,
            jar_texts.load.idle,
            jar_texts.load.busy,
            jar_texts.confirm,
            jar_texts.forget_body,
        ]
        .into_iter()
        .chain(token.field.placeholder)
        .chain(token.field.hint)
        .chain(link)
        .collect();
        for jar in [full_jar(), bare_jar()] {
            let target = target_of(&jar);
            texts.push(target.title);
            texts.extend(target.details);
            texts.extend(saved_jar(&jar).lines);
        }
        texts.extend(
            every_error()
                .iter()
                .map(|error| setup_failure(error).message),
        );
        texts
    }

    mod setup_failure {
        use super::*;

        #[rstest]
        #[case::missing_token(MonobankError::MissingToken, MessageRef::new(SETUP_PROBLEM_MISSING))]
        #[case::malformed_token(
            MonobankError::MalformedToken,
            MessageRef::new(SETUP_PROBLEM_MALFORMED)
        )]
        #[case::unauthorized(MonobankError::Unauthorized, MessageRef::new(SETUP_PROBLEM_REJECTED))]
        #[case::missing_jar(MonobankError::MissingJar, MessageRef::new(SETUP_PROBLEM_NO_JAR))]
        #[case::unsafe_jar_id(MonobankError::InvalidJarId, MessageRef::new(SETUP_PROBLEM_NO_JAR))]
        #[case::jar_not_found(
            MonobankError::JarNotFound,
            MessageRef::new(SETUP_PROBLEM_JAR_NOT_FOUND)
        )]
        #[case::cooling_down_without_wait(
            MonobankError::CoolingDown { retry_after_secs: 0 },
            MessageRef::new(SETUP_PROBLEM_COOLING_DOWN_SOON)
        )]
        #[case::cooling_down_for_seconds(
            MonobankError::CoolingDown { retry_after_secs: 42 },
            MessageRef::new(SETUP_PROBLEM_COOLING_DOWN).with_arg("seconds", 42_u32)
        )]
        #[case::rate_limited_without_wait(
            MonobankError::RateLimited { retry_after_secs: 0 },
            MessageRef::new(SETUP_PROBLEM_COOLING_DOWN_SOON)
        )]
        #[case::rate_limited_for_seconds(
            MonobankError::RateLimited { retry_after_secs: 60 },
            MessageRef::new(SETUP_PROBLEM_COOLING_DOWN).with_arg("seconds", 60_u32)
        )]
        #[case::http_status(
            MonobankError::Http { status: 503 },
            MessageRef::new(SETUP_PROBLEM_SERVICE_ERROR).with_arg("status", 503_u32)
        )]
        #[case::network(
            MonobankError::Network { reason: String::new() },
            MessageRef::new(SETUP_PROBLEM_UNREACHABLE)
        )]
        #[case::malformed_response(
            MonobankError::MalformedResponse { reason: String::new() },
            MessageRef::new(SETUP_PROBLEM_UNREADABLE)
        )]
        #[case::invalid_donation(
            MonobankError::InvalidDonation { donation_id: String::new(), reason: String::new() },
            MessageRef::new(SETUP_PROBLEM_UNREADABLE)
        )]
        #[case::credential_storage(
            MonobankError::Credential { reason: String::new() },
            MessageRef::new(SETUP_PROBLEM_STORAGE)
        )]
        #[case::client_init(
            MonobankError::ClientInit { reason: String::new() },
            MessageRef::new(SETUP_PROBLEM_LOCAL)
        )]
        #[case::no_runtime(MonobankError::NoRuntime, MessageRef::new(SETUP_PROBLEM_LOCAL))]
        fn names_problem_for_error(#[case] error: MonobankError, #[case] expected: MessageRef) {
            assert_eq!(super::setup_failure(&error).message, expected.into());
        }
    }

    mod target_of {
        use super::*;

        #[test]
        fn keys_target_by_jar_id() {
            assert_eq!(target_of(&full_jar()).id, JAR);
        }

        #[test]
        fn titles_target_with_jar_title() {
            assert_eq!(
                target_of(&full_jar()).title,
                VerbatimText::new("На стрім").into()
            );
        }

        #[test]
        fn titles_untitled_jar_with_fallback_text() {
            assert_eq!(target_of(&bare_jar()).title, SETUP_JAR_UNTITLED.into());
        }

        #[test]
        fn details_currency_then_goal() {
            let details: Vec<String> = target_of(&full_jar())
                .details
                .iter()
                .map(UserText::code_or_text)
                .collect();

            assert_eq!(details, ["UAH", "monobank.setup_jar_goal"]);
        }

        #[test]
        fn details_nothing_for_jar_without_currency_or_goal() {
            assert_eq!(target_of(&bare_jar()).details, Vec::new());
        }
    }

    mod saved_jar {
        use super::*;

        #[test]
        fn names_saved_target_by_jar_id() {
            assert_eq!(saved_jar(&full_jar()).saved_target.as_deref(), Some(JAR));
        }

        #[test]
        fn names_jar_title_in_saved_line() {
            assert_eq!(
                saved_jar(&full_jar()).lines,
                vec![
                    MessageRef::new(SETUP_JAR_SAVED)
                        .with_arg("jar", VerbatimText::new("На стрім"))
                        .into()
                ]
            );
        }
    }

    #[test]
    fn every_setup_text_is_localized_in_both_languages_with_matching_variables() {
        let en = ftl_variables(MONOBANK_MESSAGES.en_ftl);
        let uk = ftl_variables(MONOBANK_MESSAGES.uk_ftl);
        for message in every_setup_text()
            .into_iter()
            .filter_map(message_of)
            .flat_map(nested_messages)
        {
            let code = message.code();
            assert!(
                MONOBANK_MESSAGES.codes.contains(code),
                "{code} not catalogued"
            );
            let passed: BTreeSet<String> =
                message.args().map(|(name, _)| name.to_owned()).collect();
            for (language, ftl) in [("en", &en), ("uk", &uk)] {
                assert_eq!(
                    ftl.get(&code.ftl_key()),
                    Some(&passed),
                    "{code} in {language}"
                );
            }
        }
    }
}
