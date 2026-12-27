use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use async_trait::async_trait;
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDeclaration, SetupDraft, SetupOutcome,
    SetupProgress, SetupStep, StoredSetup,
};
use forge_types::RecoverMutex;
use futures_util::{Stream, StreamExt as _, future, stream};

pub(crate) struct ScriptedSetup {
    declaration: SetupDeclaration,
    stored: StoredSetup,
    probe_step: Option<SetupStep>,
    commit_steps: Vec<SetupStep>,
    commit_dropped: Arc<AtomicBool>,
    commits: Mutex<Vec<SetupDraft>>,
    forget_outcome: SetupOutcome<()>,
    forgets: AtomicUsize,
    adjust_outcome: Option<SetupOutcome<QuickActionFieldValue>>,
    adjusted: Mutex<Vec<(String, QuickActionFieldValue)>>,
}

struct DropFlagged {
    steps: Pin<Box<dyn Stream<Item = SetupStep> + Send>>,
    dropped: Arc<AtomicBool>,
}

impl Stream for DropFlagged {
    type Item = SetupStep;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<SetupStep>> {
        self.steps.as_mut().poll_next(cx)
    }
}

impl Drop for DropFlagged {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

impl ScriptedSetup {
    pub(crate) fn declaring(declaration: SetupDeclaration) -> Self {
        Self {
            declaration,
            stored: StoredSetup::default(),
            probe_step: None,
            commit_steps: Vec::new(),
            commit_dropped: Arc::new(AtomicBool::new(false)),
            commits: Mutex::new(Vec::new()),
            forget_outcome: Ok(()),
            forgets: AtomicUsize::new(0),
            adjust_outcome: None,
            adjusted: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn committing(steps: impl IntoIterator<Item = SetupStep>) -> Arc<Self> {
        Self::declaring(SetupDeclaration {
            probes: true,
            ..SetupDeclaration::default()
        })
        .commits(steps)
        .shared()
    }

    pub(crate) fn storing(self, stored: StoredSetup) -> Self {
        Self { stored, ..self }
    }

    pub(crate) fn probes(self, step: SetupStep) -> Self {
        Self {
            probe_step: Some(step),
            ..self
        }
    }

    pub(crate) fn commits(self, steps: impl IntoIterator<Item = SetupStep>) -> Self {
        Self {
            commit_steps: steps.into_iter().collect(),
            ..self
        }
    }

    pub(crate) fn forgets_with(self, outcome: SetupOutcome<()>) -> Self {
        Self {
            forget_outcome: outcome,
            ..self
        }
    }

    pub(crate) fn adjusts_to(self, outcome: SetupOutcome<QuickActionFieldValue>) -> Self {
        Self {
            adjust_outcome: Some(outcome),
            ..self
        }
    }

    pub(crate) fn shared(self) -> Arc<Self> {
        Arc::new(self)
    }

    pub(crate) fn commit_dropped(&self) -> bool {
        self.commit_dropped.load(Ordering::SeqCst)
    }

    pub(crate) fn committed_drafts(&self) -> Vec<SetupDraft> {
        self.commits.lock_recover().clone()
    }

    pub(crate) fn forget_calls(&self) -> usize {
        self.forgets.load(Ordering::SeqCst)
    }

    pub(crate) fn adjustments(&self) -> Vec<(String, QuickActionFieldValue)> {
        self.adjusted.lock_recover().clone()
    }
}

#[async_trait]
impl IntegrationSetup for ScriptedSetup {
    fn declaration(&self) -> SetupDeclaration {
        self.declaration.clone()
    }

    async fn stored(&self) -> SetupOutcome<StoredSetup> {
        Ok(self.stored.clone())
    }

    fn probe(self: Arc<Self>, _draft: SetupDraft) -> SetupProgress {
        match self.probe_step.clone() {
            Some(step) => SetupProgress::settling(future::ready(step)),
            None => SetupProgress::settling(future::pending()),
        }
    }

    fn commit(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        self.commits.lock_recover().push(draft);
        SetupProgress::new(DropFlagged {
            steps: stream::iter(self.commit_steps.clone())
                .chain(stream::pending())
                .boxed(),
            dropped: Arc::clone(&self.commit_dropped),
        })
    }

    async fn forget(&self) -> SetupOutcome<()> {
        self.forgets.fetch_add(1, Ordering::SeqCst);
        self.forget_outcome.clone()
    }

    async fn adjust(
        &self,
        key: &str,
        value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue> {
        self.adjusted
            .lock_recover()
            .push((key.to_owned(), value.clone()));
        self.adjust_outcome.clone().unwrap_or(Ok(value))
    }
}
