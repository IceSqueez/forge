use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use async_trait::async_trait;
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDeclaration, SetupDraft, SetupOutcome,
    SetupProgress, SetupStep, StoredSetup,
};
use futures_util::{Stream, StreamExt as _, future, stream};

pub(crate) struct ScriptedSetup {
    commit_steps: Vec<SetupStep>,
    commit_dropped: Arc<AtomicBool>,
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
    pub(crate) fn committing(steps: impl IntoIterator<Item = SetupStep>) -> Arc<Self> {
        Arc::new(Self {
            commit_steps: steps.into_iter().collect(),
            commit_dropped: Arc::new(AtomicBool::new(false)),
        })
    }

    pub(crate) fn commit_dropped(&self) -> bool {
        self.commit_dropped.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl IntegrationSetup for ScriptedSetup {
    fn declaration(&self) -> SetupDeclaration {
        SetupDeclaration {
            fields: Vec::new(),
            live_settings: Vec::new(),
            target_choice: None,
            probes: true,
            forgets: false,
            ..SetupDeclaration::default()
        }
    }

    async fn stored(&self) -> SetupOutcome<StoredSetup> {
        Ok(StoredSetup::default())
    }

    fn probe(self: Arc<Self>, _draft: SetupDraft) -> SetupProgress {
        SetupProgress::settling(future::pending())
    }

    fn commit(self: Arc<Self>, _draft: SetupDraft) -> SetupProgress {
        SetupProgress::new(DropFlagged {
            steps: stream::iter(self.commit_steps.clone())
                .chain(stream::pending())
                .boxed(),
            dropped: Arc::clone(&self.commit_dropped),
        })
    }

    async fn forget(&self) -> SetupOutcome<()> {
        Ok(())
    }

    async fn adjust(
        &self,
        _key: &str,
        value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue> {
        Ok(value)
    }
}
