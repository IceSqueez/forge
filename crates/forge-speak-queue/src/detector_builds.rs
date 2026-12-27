use std::sync::Arc;

use forge_net::TaskOwner;
use forge_speech_types::TtsVoice;
use forge_tts_pipeline::LanguageDetector;

use crate::voice::candidate_languages;

pub(crate) struct DetectorBuild {
    pub(crate) generation: u64,
    pub(crate) detector: Option<Arc<LanguageDetector>>,
}

pub(crate) struct DetectorBuilds {
    pub(crate) generation: u64,
    tx: tokio::sync::mpsc::Sender<DetectorBuild>,
    ready: tokio::sync::watch::Sender<bool>,
    tasks: TaskOwner,
}

impl DetectorBuilds {
    pub(crate) fn new(
        tx: tokio::sync::mpsc::Sender<DetectorBuild>,
        ready: tokio::sync::watch::Sender<bool>,
        tasks: TaskOwner,
    ) -> Self {
        Self {
            generation: 0,
            tx,
            ready,
            tasks,
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.ready.send_replace(false);
    }

    pub(crate) fn settle(&self, ready: bool) {
        self.ready.send_replace(ready);
    }

    pub(crate) fn is_current(&self, generation: u64) -> bool {
        self.generation == generation
    }

    pub(crate) fn rebuild(&mut self, catalog: &[TtsVoice]) {
        self.invalidate();
        let generation = self.generation;
        let candidates = candidate_languages(catalog);
        let tx = self.tx.clone();
        self.tasks.spawn_until_stopped(async move {
            let built = tokio::task::spawn_blocking(move || {
                LanguageDetector::new(&candidates).map(Arc::new)
            })
            .await;
            let detector = match built {
                Ok(detector) => detector,
                Err(e) => {
                    tracing::warn!(error = %e, "language detector build failed");
                    None
                }
            };
            if tx
                .send(DetectorBuild {
                    generation,
                    detector,
                })
                .await
                .is_err()
            {
                tracing::debug!("speak queue stopped before the language detector was rebuilt");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn builds() -> (DetectorBuilds, tokio::sync::mpsc::Receiver<DetectorBuild>) {
        let (tx, rx) = tokio::sync::mpsc::channel::<DetectorBuild>(4);
        let builds =
            DetectorBuilds::new(tx, tokio::sync::watch::Sender::new(false), TaskOwner::new());
        (builds, rx)
    }

    #[tokio::test]
    async fn finished_build_is_current_when_nothing_superseded_it() {
        let (mut builds, mut rx) = builds();

        builds.rebuild(&[]);
        let build = rx.recv().await.expect("build result");

        assert!(builds.is_current(build.generation));
    }

    #[derive(Clone, Copy)]
    enum Supersede {
        NewerRebuild,
        Invalidation,
    }

    #[rstest]
    #[case::newer_rebuild(Supersede::NewerRebuild)]
    #[case::invalidation(Supersede::Invalidation)]
    #[tokio::test]
    async fn finished_build_is_stale_when_superseded(#[case] supersede: Supersede) {
        let (mut builds, mut rx) = builds();
        builds.rebuild(&[]);
        let first = rx.recv().await.expect("build result");

        match supersede {
            Supersede::NewerRebuild => builds.rebuild(&[]),
            Supersede::Invalidation => builds.invalidate(),
        }

        assert!(!builds.is_current(first.generation));
    }
}
