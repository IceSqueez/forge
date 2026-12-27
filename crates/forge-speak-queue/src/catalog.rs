use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use forge_net::TaskOwner;
use forge_speech_types::{EngineId, TtsVoice};
use forge_tts_core::{EngineSlot, TtsRegistry};

use crate::SpeakRequest;

pub(crate) const ENGINE_CATALOG_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const CATALOG_UPDATE_CAPACITY: usize = 16;

pub(crate) struct CatalogUpdate {
    generation: u64,
    engine_id: EngineId,
    voices: Option<Vec<TtsVoice>>,
}

pub(crate) type CatalogUpdateSender = tokio::sync::mpsc::Sender<CatalogUpdate>;

pub(crate) struct VoiceCatalogState {
    tasks: TaskOwner,
    generation: u64,
    expected: HashSet<EngineId>,
    listing: HashSet<EngineId>,
    settled: HashMap<EngineId, Vec<TtsVoice>>,
    startup_complete: bool,
}

impl VoiceCatalogState {
    pub(crate) fn owned_by(tasks: TaskOwner) -> Self {
        Self {
            tasks,
            generation: 0,
            expected: HashSet::new(),
            listing: HashSet::new(),
            settled: HashMap::new(),
            startup_complete: false,
        }
    }

    pub(crate) fn rebuild(
        &mut self,
        registry: &TtsRegistry,
        disabled: &HashSet<EngineId>,
        tx: &CatalogUpdateSender,
    ) -> Arc<Vec<TtsVoice>> {
        let slots: Vec<(EngineId, Arc<EngineSlot>)> = registry
            .engine_ids()
            .into_iter()
            .filter(|engine_id| !disabled.contains(engine_id))
            .filter_map(|engine_id| registry.slot(&engine_id).map(|slot| (engine_id, slot)))
            .collect();
        self.generation = self.generation.wrapping_add(1);
        self.expected = slots
            .iter()
            .map(|(engine_id, _)| engine_id.clone())
            .collect();
        self.listing = self.expected.clone();
        let expected = &self.expected;
        self.settled
            .retain(|engine_id, _| expected.contains(engine_id));
        for (engine_id, slot) in slots {
            spawn_engine_listing(&self.tasks, self.generation, engine_id, slot, tx.clone());
        }
        self.note_startup_progress();
        self.merged()
    }

    pub(crate) fn apply(&mut self, update: CatalogUpdate) -> Option<Arc<Vec<TtsVoice>>> {
        if update.generation != self.generation || !self.expected.contains(&update.engine_id) {
            return None;
        }
        self.listing.remove(&update.engine_id);
        match update.voices {
            Some(voices) => {
                self.settled.insert(update.engine_id, voices);
            }
            None => {
                self.settled.entry(update.engine_id).or_default();
            }
        }
        self.note_startup_progress();
        Some(self.merged())
    }

    pub(crate) fn serves(&self, request: &SpeakRequest, alias_engine: Option<&EngineId>) -> bool {
        if self.startup_complete {
            return true;
        }
        let settled = |engine_id: &EngineId| self.settled.contains_key(engine_id);
        request.engine_override.as_ref().is_some_and(settled)
            || alias_engine.is_some_and(settled)
            || self.all_settled()
    }

    pub(crate) fn listing_done(&self) -> bool {
        self.listing.is_empty()
    }

    fn all_settled(&self) -> bool {
        self.expected
            .iter()
            .all(|engine_id| self.settled.contains_key(engine_id))
    }

    fn note_startup_progress(&mut self) {
        if !self.startup_complete && self.all_settled() {
            self.startup_complete = true;
        }
    }

    fn merged(&self) -> Arc<Vec<TtsVoice>> {
        let mut engines: Vec<(&EngineId, &Vec<TtsVoice>)> = self.settled.iter().collect();
        engines.sort_by(|(a, _), (b, _)| a.0.cmp(&b.0));
        Arc::new(
            engines
                .into_iter()
                .flat_map(|(_, voices)| voices.iter().cloned())
                .collect(),
        )
    }
}

fn spawn_engine_listing(
    tasks: &TaskOwner,
    generation: u64,
    engine_id: EngineId,
    slot: Arc<EngineSlot>,
    tx: CatalogUpdateSender,
) {
    tasks.spawn_until_stopped(async move {
        let listing_id = engine_id.clone();
        let mut listing = tokio::spawn(async move { list_engine_voices(&listing_id, &slot).await });
        let voices = match tokio::time::timeout(ENGINE_CATALOG_TIMEOUT, &mut listing).await {
            Ok(Ok(voices)) => voices,
            Ok(Err(e)) => {
                tracing::warn!(engine = %engine_id.0, "voice listing task failed: {e}");
                None
            }
            Err(_) => {
                listing.abort();
                tracing::warn!(
                    engine = %engine_id.0,
                    timeout_secs = ENGINE_CATALOG_TIMEOUT.as_secs(),
                    "voice listing timed out"
                );
                None
            }
        };
        if tx
            .send(CatalogUpdate {
                generation,
                engine_id,
                voices,
            })
            .await
            .is_err()
        {
            tracing::debug!("speak queue stopped before the voice catalog arrived");
        }
    });
}

async fn list_engine_voices(engine_id: &EngineId, slot: &EngineSlot) -> Option<Vec<TtsVoice>> {
    match slot.engine().await {
        Ok(engine) => match engine.list_voices().await {
            Ok(voices) => Some(voices),
            Err(e) => {
                tracing::warn!(engine = %engine_id.0, "list_voices: {e}");
                None
            }
        },
        Err(e) => {
            tracing::warn!(engine = %engine_id.0, "create engine: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_tts_core::{EngineClass, TtsEngine, TtsEngineFactory, TtsError};

    use super::*;

    struct Unbuildable(&'static str);

    impl TtsEngineFactory for Unbuildable {
        fn engine_id(&self) -> EngineId {
            EngineId(self.0.to_owned())
        }

        fn class(&self) -> EngineClass {
            EngineClass::Local
        }

        fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
            Err(TtsError::EngineUnavailable {
                id: self.engine_id(),
                detail: "test engine".to_owned(),
            })
        }
    }

    fn registry(ids: &[&'static str]) -> TtsRegistry {
        let mut registry = TtsRegistry::new();
        for id in ids {
            registry.register(Arc::new(Unbuildable(id)));
        }
        registry
    }

    fn answer(generation: u64, engine: &str) -> CatalogUpdate {
        CatalogUpdate {
            generation,
            engine_id: EngineId(engine.to_owned()),
            voices: Some(Vec::new()),
        }
    }

    struct Rig {
        catalog: VoiceCatalogState,
        tx: CatalogUpdateSender,
        _rx: tokio::sync::mpsc::Receiver<CatalogUpdate>,
    }

    impl Rig {
        fn new() -> Self {
            let (tx, rx) = tokio::sync::mpsc::channel(CATALOG_UPDATE_CAPACITY);
            Self {
                catalog: VoiceCatalogState::owned_by(TaskOwner::new()),
                tx,
                _rx: rx,
            }
        }

        fn rebuild(&mut self, registry: &TtsRegistry) -> u64 {
            self.catalog.rebuild(registry, &HashSet::new(), &self.tx);
            self.catalog.generation
        }
    }

    mod listing_done {
        use super::*;

        #[tokio::test]
        async fn turns_true_only_after_last_engine_of_rebuild_answers() {
            let mut rig = Rig::new();
            let generation = rig.rebuild(&registry(&["alpha", "beta"]));
            let mut done = vec![rig.catalog.listing_done()];

            for engine in ["alpha", "beta"] {
                rig.catalog.apply(answer(generation, engine));
                done.push(rig.catalog.listing_done());
            }

            assert_eq!(done, [false, false, true]);
        }

        #[tokio::test]
        async fn stays_false_when_answer_comes_from_older_rebuild() {
            let mut rig = Rig::new();
            let engines = registry(&["alpha"]);
            let stale = rig.rebuild(&engines);
            rig.rebuild(&engines);

            rig.catalog.apply(answer(stale, "alpha"));

            assert!(!rig.catalog.listing_done());
        }

        #[tokio::test]
        async fn turns_true_at_once_when_rebuild_has_no_engines() {
            let mut rig = Rig::new();
            rig.rebuild(&registry(&["alpha"]));

            rig.rebuild(&registry(&[]));

            assert!(rig.catalog.listing_done());
        }
    }
}
