use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_trait::async_trait;
use forge_types::UserText;
use futures_core::Stream;

use crate::builtin::{QuickActionField, QuickActionFieldValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretReveal {
    StoredValue,
    PresenceOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupSecret {
    pub reveal: SecretReveal,
    pub blank_keeps_stored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupLink {
    pub label: UserText,
    pub url: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SetupField {
    pub field: QuickActionField,
    pub secret: Option<SetupSecret>,
    pub link: Option<SetupLink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupFragmentTone {
    Plain,
    Path,
    Control,
    Code,
    DefaultValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupFragment {
    pub text: UserText,
    pub tone: SetupFragmentTone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupGuideStep {
    pub fragments: Vec<SetupFragment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupGuide {
    pub intro: UserText,
    pub steps: Vec<SetupGuideStep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupFact {
    pub label: UserText,
    pub value: UserText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupGlyph {
    Reconnect,
    Launch,
    Schedule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupMarkerTone {
    Neutral,
    Info,
    Success,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupMarker {
    pub glyph: SetupGlyph,
    pub tone: SetupMarkerTone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SetupLiveSetting {
    pub field: QuickActionField,
    pub marker: Option<SetupMarker>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupActionText {
    pub idle: UserText,
    pub busy: UserText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupTargetTexts {
    pub label: UserText,
    pub hint: UserText,
    pub load: SetupActionText,
    pub confirm: UserText,
    pub forget_body: UserText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupForgetTexts {
    pub action: UserText,
    pub title: UserText,
    pub body: UserText,
    pub done: UserText,
    pub failed: UserText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupTargetChoice {
    pub none_available: UserText,
    pub texts: Option<SetupTargetTexts>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SetupDeclaration {
    pub guide: Option<SetupGuide>,
    pub subtitle: Option<UserText>,
    pub fields: Vec<SetupField>,
    pub facts: Vec<SetupFact>,
    pub first_attempt_hint: Option<UserText>,
    pub live_settings: Vec<SetupLiveSetting>,
    pub target_choice: Option<SetupTargetChoice>,
    pub probes: bool,
    pub forgets: bool,
    pub forget_texts: Option<SetupForgetTexts>,
}

impl SetupDeclaration {
    pub fn secret_field(&self) -> Option<&SetupField> {
        self.fields.iter().find(|field| field.secret.is_some())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredSetup {
    pub values: BTreeMap<String, QuickActionFieldValue>,
    pub stored_secrets: BTreeSet<String>,
    pub target: Option<String>,
    pub live_values: BTreeMap<String, QuickActionFieldValue>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SetupDraft {
    pub values: BTreeMap<String, QuickActionFieldValue>,
    pub target: Option<String>,
}

impl SetupDraft {
    pub fn text(&self, key: &str) -> &str {
        match self.values.get(key) {
            Some(QuickActionFieldValue::Text(text)) => text.trim(),
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupTarget {
    pub id: String,
    pub title: UserText,
    pub details: Vec<UserText>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetupSuccess {
    pub lines: Vec<UserText>,
    pub saved_target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupFailure {
    pub message: UserText,
    pub field: Option<String>,
}

impl SetupFailure {
    pub fn new(message: impl Into<UserText>) -> Self {
        Self {
            message: message.into(),
            field: None,
        }
    }
}

impl fmt::Display for SetupFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message.code_or_text())
    }
}

impl std::error::Error for SetupFailure {}

pub type SetupOutcome<T> = Result<T, SetupFailure>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupStep {
    Busy,
    AwaitingOutside { prompt: UserText },
    ChooseTarget { targets: Vec<SetupTarget> },
    Succeeded(SetupSuccess),
    Failed(SetupFailure),
}

impl SetupStep {
    pub fn is_settled(&self) -> bool {
        !matches!(self, Self::Busy | Self::AwaitingOutside { .. })
    }
}

impl From<SetupOutcome<SetupSuccess>> for SetupStep {
    fn from(outcome: SetupOutcome<SetupSuccess>) -> Self {
        match outcome {
            Ok(success) => Self::Succeeded(success),
            Err(failure) => Self::Failed(failure),
        }
    }
}

type BoxedSteps = Pin<Box<dyn Stream<Item = SetupStep> + Send>>;
type BoxedSettle = Pin<Box<dyn Future<Output = SetupStep> + Send>>;

pub struct SetupProgress(BoxedSteps);

impl SetupProgress {
    pub fn new(steps: impl Stream<Item = SetupStep> + Send + 'static) -> Self {
        Self(Box::pin(steps))
    }

    pub fn settling(outcome: impl Future<Output = SetupStep> + Send + 'static) -> Self {
        Self::new(Settling {
            announced: false,
            outcome: Some(Box::pin(outcome)),
        })
    }
}

impl Stream for SetupProgress {
    type Item = SetupStep;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<SetupStep>> {
        self.0.as_mut().poll_next(cx)
    }
}

struct Settling {
    announced: bool,
    outcome: Option<BoxedSettle>,
}

impl Stream for Settling {
    type Item = SetupStep;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<SetupStep>> {
        if !self.announced {
            self.announced = true;
            return Poll::Ready(Some(SetupStep::Busy));
        }
        let Some(outcome) = self.outcome.as_mut() else {
            return Poll::Ready(None);
        };
        match outcome.as_mut().poll(cx) {
            Poll::Ready(step) => {
                self.outcome = None;
                Poll::Ready(Some(step))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

#[async_trait]
pub trait IntegrationSetup: Send + Sync {
    fn declaration(&self) -> SetupDeclaration;

    async fn stored(&self) -> SetupOutcome<StoredSetup>;

    fn probe(self: Arc<Self>, draft: SetupDraft) -> SetupProgress;

    fn commit(self: Arc<Self>, draft: SetupDraft) -> SetupProgress;

    async fn forget(&self) -> SetupOutcome<()>;

    async fn adjust(
        &self,
        key: &str,
        value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue>;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rstest::rstest;
    use tokio::sync::oneshot;
    use tokio_stream::StreamExt as _;

    use super::*;

    fn succeeded() -> SetupStep {
        SetupStep::Succeeded(SetupSuccess::default())
    }

    fn settling_on(gate: oneshot::Receiver<()>) -> SetupProgress {
        SetupProgress::settling(async move {
            let _released = gate.await;
            succeeded()
        })
    }

    mod settling {
        use super::*;

        #[tokio::test]
        async fn announces_busy_then_outcome_then_ends() {
            let steps: Vec<SetupStep> = SetupProgress::settling(async { succeeded() })
                .collect()
                .await;

            assert_eq!(steps, vec![SetupStep::Busy, succeeded()]);
        }

        #[tokio::test]
        async fn stays_pending_after_busy_until_outcome_is_ready() {
            let (_release, gate) = oneshot::channel();
            let mut progress = settling_on(gate);
            assert_eq!(progress.next().await, Some(SetupStep::Busy));

            let next = tokio::time::timeout(Duration::ZERO, progress.next()).await;

            assert!(next.is_err(), "{next:?}");
        }

        #[tokio::test]
        async fn dropping_progress_cancels_pending_outcome() {
            let (release, gate) = oneshot::channel();
            let mut progress = settling_on(gate);
            assert_eq!(progress.next().await, Some(SetupStep::Busy));
            let pending = tokio::time::timeout(Duration::ZERO, progress.next()).await;
            assert!(pending.is_err(), "{pending:?}");

            drop(progress);

            assert!(release.is_closed());
        }
    }

    mod draft_text {
        use super::*;

        #[rstest]
        #[case::trimmed_text(Some(QuickActionFieldValue::Text("  tok \n".to_owned())), "tok")]
        #[case::missing_key(None, "")]
        #[case::non_text_value(Some(QuickActionFieldValue::Int(7)), "")]
        #[case::blank_text(Some(QuickActionFieldValue::Text("   ".to_owned())), "")]
        fn reads_trimmed_text_or_empty(
            #[case] value: Option<QuickActionFieldValue>,
            #[case] expected: &str,
        ) {
            let draft = SetupDraft {
                values: value
                    .map(|value| ("token".to_owned(), value))
                    .into_iter()
                    .collect(),
                target: None,
            };

            assert_eq!(draft.text("token"), expected);
        }
    }
}
