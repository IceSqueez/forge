use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use forge_speech_types::{EngineId, PcmBuffer, TtsVoice, VoiceId};

mod ssml;
mod thread_engine;

pub use ssml::xml_escape;
pub use thread_engine::{ABANDON_POLL_INTERVAL, AbandonWatch, ThreadEngine, ThreadEngineSpec};

pub const SEMITONES_PER_OCTAVE: f32 = 12.0;

pub fn pitch_ratio_from_semitones(semitones: f32) -> f32 {
    2.0_f32.powf(semitones / SEMITONES_PER_OCTAVE)
}

pub const ENGINE_SYNTHESIS_BUDGET: std::time::Duration = std::time::Duration::from_secs(25);

pub const ENGINE_ID_PIPER: &str = "piper";
pub const ENGINE_ID_ESPEAK_NG: &str = "espeak-ng";
pub const ENGINE_ID_SAPI: &str = "sapi";
pub const ENGINE_ID_AVSPEECH_STORED_AS_NSSPEECH: &str = "nsspeech";
pub const ENGINE_ID_AZURE: &str = "azure";
pub const ENGINE_ID_ELEVENLABS: &str = "elevenlabs";
pub const ENGINE_ID_OPENAI: &str = "openai";
pub const ENGINE_ID_POLLY: &str = "polly";

pub fn engine_display_name(id: &str) -> &str {
    match id {
        ENGINE_ID_PIPER => "Piper",
        ENGINE_ID_ESPEAK_NG => "eSpeak-NG",
        ENGINE_ID_SAPI => "Microsoft SAPI 5",
        ENGINE_ID_AVSPEECH_STORED_AS_NSSPEECH => "Apple AVSpeech",
        ENGINE_ID_AZURE => "Azure Speech",
        ENGINE_ID_ELEVENLABS => "ElevenLabs",
        ENGINE_ID_OPENAI => "OpenAI TTS",
        ENGINE_ID_POLLY => "Amazon Polly",
        other => other,
    }
}

const MIN_RATE_MULTIPLIER: f32 = 0.25;
const MAX_RATE_MULTIPLIER: f32 = 4.0;
const MAX_PITCH_SEMITONES: f32 = 12.0;

#[derive(Debug, Clone)]
pub struct SynthesisRequest {
    pub text: String,
    pub voice_id: VoiceId,
    pub pitch_semitones: f32,
    pub rate_multiplier: f32,
}

impl SynthesisRequest {
    pub fn new(
        text: String,
        voice_id: VoiceId,
        pitch_semitones: f32,
        rate_multiplier: f32,
    ) -> Self {
        Self {
            text,
            voice_id,
            pitch_semitones: bounded(
                pitch_semitones,
                0.0,
                -MAX_PITCH_SEMITONES,
                MAX_PITCH_SEMITONES,
            ),
            rate_multiplier: bounded(
                rate_multiplier,
                1.0,
                MIN_RATE_MULTIPLIER,
                MAX_RATE_MULTIPLIER,
            ),
        }
    }
}

fn bounded(value: f32, neutral: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        neutral
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineClass {
    Local,
    System,
    Cloud,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredEngine {
    pub id: EngineId,
    pub class: EngineClass,
}

#[derive(Debug, thiserror::Error)]
pub enum TtsError {
    #[error("synthesis timed out after {ms}ms")]
    Timeout { ms: u64 },

    #[error("authentication failed: {reason}")]
    AuthFailed { reason: String },

    #[error("engine {id:?} is unavailable: {detail}")]
    EngineUnavailable { id: EngineId, detail: String },

    #[error("rate limited; retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },

    #[error("voice {id:?} is not recognized by this engine")]
    InvalidVoice { id: VoiceId },

    #[error("network failure: {0}")]
    NetworkFailed(String),

    #[error("engine I/O: {0}")]
    Io(#[from] std::io::Error),

    #[error("quota exhausted for engine {id:?}: {detail}")]
    QuotaExceeded { id: EngineId, detail: String },

    #[error("engine {id:?} failed to synthesize: {detail}")]
    SynthesisFailed { id: EngineId, detail: String },
}

impl TtsError {
    pub fn timeout_after(budget: std::time::Duration) -> Self {
        Self::Timeout {
            ms: u64::try_from(budget.as_millis()).unwrap_or(u64::MAX),
        }
    }
}

#[async_trait]
pub trait TtsEngine: Send + Sync {
    fn engine_id(&self) -> &EngineId;
    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError>;
    async fn synthesize(&self, request: SynthesisRequest) -> Result<PcmBuffer, TtsError>;

    async fn test_connection(&self) -> Result<(), TtsError> {
        self.list_voices().await.map(|_| ())
    }
}

pub trait TtsEngineFactory: Send + Sync {
    fn engine_id(&self) -> EngineId;

    fn class(&self) -> EngineClass;

    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError>;
}

pub async fn build_engine(
    id: &EngineId,
    factory: Arc<dyn TtsEngineFactory>,
) -> Result<Arc<dyn TtsEngine>, TtsError> {
    tokio::task::spawn_blocking(move || factory.create())
        .await
        .map_err(|e| TtsError::EngineUnavailable {
            id: id.clone(),
            detail: e.to_string(),
        })?
        .map(Arc::from)
}

pub struct EngineSlot {
    id: EngineId,
    factory: Arc<dyn TtsEngineFactory>,
    engine: tokio::sync::OnceCell<Arc<dyn TtsEngine>>,
}

impl EngineSlot {
    fn unbuilt(id: EngineId, factory: Arc<dyn TtsEngineFactory>) -> Self {
        Self {
            id,
            factory,
            engine: tokio::sync::OnceCell::new(),
        }
    }

    fn built(id: EngineId, factory: Arc<dyn TtsEngineFactory>, engine: Arc<dyn TtsEngine>) -> Self {
        Self {
            id,
            factory,
            engine: tokio::sync::OnceCell::new_with(Some(engine)),
        }
    }

    pub async fn engine(&self) -> Result<Arc<dyn TtsEngine>, TtsError> {
        self.engine
            .get_or_try_init(|| build_engine(&self.id, Arc::clone(&self.factory)))
            .await
            .cloned()
    }
}

#[derive(Clone)]
pub struct TtsRegistry {
    slots: HashMap<EngineId, Arc<EngineSlot>>,
}

impl TtsRegistry {
    pub fn new() -> Self {
        Self {
            slots: HashMap::new(),
        }
    }

    pub fn register(&mut self, factory: Arc<dyn TtsEngineFactory>) {
        let id = factory.engine_id();
        let slot = EngineSlot::unbuilt(id.clone(), factory);
        self.slots.insert(id, Arc::new(slot));
    }

    pub fn register_built(
        &mut self,
        factory: Arc<dyn TtsEngineFactory>,
        engine: Arc<dyn TtsEngine>,
    ) {
        let id = factory.engine_id();
        let slot = EngineSlot::built(id.clone(), factory, engine);
        self.slots.insert(id, Arc::new(slot));
    }

    pub fn slot(&self, id: &EngineId) -> Option<Arc<EngineSlot>> {
        self.slots.get(id).cloned()
    }

    pub fn invalidate(&mut self, id: &EngineId) {
        if let Some(slot) = self.slots.get_mut(id) {
            *slot = Arc::new(EngineSlot::unbuilt(id.clone(), Arc::clone(&slot.factory)));
        }
    }

    pub fn invalidate_all(&mut self) {
        let ids: Vec<EngineId> = self.slots.keys().cloned().collect();
        for id in ids {
            self.invalidate(&id);
        }
    }

    pub fn roster(&self) -> Vec<RegisteredEngine> {
        let mut roster: Vec<_> = self
            .slots
            .iter()
            .map(|(id, slot)| RegisteredEngine {
                id: id.clone(),
                class: slot.factory.class(),
            })
            .collect();
        roster.sort_by(|a, b| a.id.0.cmp(&b.id.0));
        roster
    }

    pub fn engine_ids(&self) -> Vec<EngineId> {
        let mut ids: Vec<_> = self.slots.keys().cloned().collect();
        ids.sort_by(|a, b| a.0.cmp(&b.0));
        ids
    }
}

impl Default for TtsRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use rstest::rstest;

    use super::*;

    struct NullEngine {
        id: EngineId,
    }

    #[async_trait]
    impl TtsEngine for NullEngine {
        fn engine_id(&self) -> &EngineId {
            &self.id
        }
        async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
            Ok(Vec::new())
        }
        async fn synthesize(&self, _request: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
            Ok(PcmBuffer::new(vec![0; 4], 22_050, 1))
        }
    }

    fn null_engine(id: &str) -> Arc<dyn TtsEngine> {
        Arc::new(NullEngine {
            id: EngineId(id.into()),
        })
    }

    struct CountingFactory {
        id: EngineId,
        class: EngineClass,
        creates: AtomicUsize,
        failing_first: usize,
        gate: Option<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>,
        entered: Option<tokio::sync::mpsc::UnboundedSender<()>>,
    }

    impl CountingFactory {
        fn new(id: &str) -> Arc<Self> {
            Arc::new(Self::plain(id))
        }

        fn plain(id: &str) -> Self {
            Self {
                id: EngineId(id.into()),
                class: EngineClass::Local,
                creates: AtomicUsize::new(0),
                failing_first: 0,
                gate: None,
                entered: None,
            }
        }

        fn creates(&self) -> usize {
            self.creates.load(Ordering::SeqCst)
        }
    }

    impl TtsEngineFactory for CountingFactory {
        fn engine_id(&self) -> EngineId {
            self.id.clone()
        }

        fn class(&self) -> EngineClass {
            self.class
        }

        fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
            let attempt = self.creates.fetch_add(1, Ordering::SeqCst);
            if let Some(entered) = &self.entered {
                entered.send(()).expect("test still listening");
            }
            if let Some(gate) = &self.gate {
                gate.lock().unwrap().recv().expect("gate opened");
            }
            if attempt < self.failing_first {
                return Err(TtsError::EngineUnavailable {
                    id: self.id.clone(),
                    detail: "not ready yet".into(),
                });
            }
            Ok(Box::new(NullEngine {
                id: self.id.clone(),
            }))
        }
    }

    struct PanickingFactory;

    impl TtsEngineFactory for PanickingFactory {
        fn engine_id(&self) -> EngineId {
            id("alpha")
        }

        fn class(&self) -> EngineClass {
            EngineClass::Local
        }

        fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
            panic!("engine constructor crashed")
        }
    }

    fn id(name: &str) -> EngineId {
        EngineId(name.into())
    }

    async fn engine_of(reg: &TtsRegistry, name: &str) -> Arc<dyn TtsEngine> {
        reg.slot(&id(name))
            .expect("registered")
            .engine()
            .await
            .expect("engine builds")
    }

    mod pitch_ratio_from_semitones {
        use super::*;

        const TOLERANCE: f32 = 1e-5;

        #[rstest]
        #[case::unison(0.0, 1.0)]
        #[case::octave_up(12.0, 2.0)]
        #[case::octave_down(-12.0, 0.5)]
        #[case::two_octaves_up(24.0, 4.0)]
        fn doubles_per_octave(#[case] semitones: f32, #[case] ratio: f32) {
            assert!((pitch_ratio_from_semitones(semitones) - ratio).abs() < TOLERANCE);
        }
    }

    mod synthesis_request {
        use super::*;

        fn request(pitch_semitones: f32, rate_multiplier: f32) -> SynthesisRequest {
            SynthesisRequest::new(
                "hi".into(),
                VoiceId("v".into()),
                pitch_semitones,
                rate_multiplier,
            )
        }

        #[rstest]
        #[case::inside_range(-3.5, -3.5)]
        #[case::at_upper_bound(12.0, 12.0)]
        #[case::past_upper_bound(12.5, 12.0)]
        #[case::at_lower_bound(-12.0, -12.0)]
        #[case::past_lower_bound(-40.0, -12.0)]
        #[case::nan(f32::NAN, 0.0)]
        #[case::infinite(f32::INFINITY, 0.0)]
        fn bounds_pitch_to_one_octave(#[case] given: f32, #[case] kept: f32) {
            assert_eq!(request(given, 1.0).pitch_semitones, kept);
        }

        #[rstest]
        #[case::inside_range(1.5, 1.5)]
        #[case::at_upper_bound(4.0, 4.0)]
        #[case::past_upper_bound(4.01, 4.0)]
        #[case::at_lower_bound(0.25, 0.25)]
        #[case::past_lower_bound(0.0, 0.25)]
        #[case::nan(f32::NAN, 1.0)]
        #[case::negative_infinite(f32::NEG_INFINITY, 1.0)]
        fn bounds_rate_to_supported_multipliers(#[case] given: f32, #[case] kept: f32) {
            assert_eq!(request(0.0, given).rate_multiplier, kept);
        }
    }

    mod timeout_after {
        use super::*;

        fn reported_ms(budget: Duration) -> Option<u64> {
            match TtsError::timeout_after(budget) {
                TtsError::Timeout { ms } => Some(ms),
                _ => None,
            }
        }

        #[rstest]
        #[case::zero(Duration::ZERO, 0)]
        #[case::sub_millisecond_remainder(Duration::from_micros(1_999), 1)]
        #[case::one_below_u64_max(Duration::from_millis(u64::MAX - 1), u64::MAX - 1)]
        fn reports_whole_milliseconds(#[case] budget: Duration, #[case] ms: u64) {
            assert_eq!(reported_ms(budget), Some(ms));
        }

        #[rstest]
        #[case::at_u64_max(Duration::from_millis(u64::MAX))]
        #[case::one_past_u64_max(Duration::from_millis(u64::MAX) + Duration::from_millis(1))]
        #[case::duration_max(Duration::MAX)]
        fn saturates_at_u64_max(#[case] budget: Duration) {
            assert_eq!(reported_ms(budget), Some(u64::MAX));
        }
    }

    mod engine_display_name {
        use super::*;

        #[rstest]
        #[case::piper("piper", "Piper")]
        #[case::espeak_ng("espeak-ng", "eSpeak-NG")]
        #[case::sapi("sapi", "Microsoft SAPI 5")]
        #[case::avspeech_stored_as_nsspeech("nsspeech", "Apple AVSpeech")]
        #[case::azure("azure", "Azure Speech")]
        #[case::elevenlabs("elevenlabs", "ElevenLabs")]
        #[case::openai("openai", "OpenAI TTS")]
        #[case::polly("polly", "Amazon Polly")]
        fn shows_product_name_for_stored_id(#[case] id: &str, #[case] shown: &str) {
            assert_eq!(engine_display_name(id), shown);
        }

        #[rstest]
        #[case::retired_id("avfoundation")]
        #[case::third_party_id("my-engine")]
        #[case::empty("")]
        fn shows_unknown_id_verbatim(#[case] id: &str) {
            assert_eq!(engine_display_name(id), id);
        }
    }

    mod registry {
        use super::*;

        #[test]
        fn engine_ids_lists_every_registered_engine_sorted_by_id() {
            let mut reg = TtsRegistry::new();
            reg.register(CountingFactory::new("zzz"));
            reg.register(CountingFactory::new("aaa"));
            reg.register_built(CountingFactory::new("mmm"), null_engine("mmm"));

            assert_eq!(reg.engine_ids(), vec![id("aaa"), id("mmm"), id("zzz")]);
        }

        #[test]
        fn roster_lists_every_registered_engine_with_its_class_sorted_by_id() {
            let factory_of = |name: &str, class: EngineClass| {
                Arc::new(CountingFactory {
                    class,
                    ..CountingFactory::plain(name)
                })
            };
            let mut reg = TtsRegistry::new();
            reg.register(factory_of("zzz", EngineClass::Cloud));
            reg.register(factory_of("aaa", EngineClass::System));
            reg.register_built(factory_of("mmm", EngineClass::Local), null_engine("mmm"));

            assert_eq!(
                reg.roster(),
                vec![
                    RegisteredEngine {
                        id: id("aaa"),
                        class: EngineClass::System,
                    },
                    RegisteredEngine {
                        id: id("mmm"),
                        class: EngineClass::Local,
                    },
                    RegisteredEngine {
                        id: id("zzz"),
                        class: EngineClass::Cloud,
                    },
                ]
            );
        }

        #[tokio::test]
        async fn invalidate_rebuilds_invalidated_engine_from_its_factory() {
            let alpha = CountingFactory::new("alpha");
            let alpha_prebuilt = null_engine("alpha");
            let mut reg = TtsRegistry::new();
            reg.register_built(alpha.clone(), alpha_prebuilt.clone());

            reg.invalidate(&id("alpha"));
            let alpha_after = engine_of(&reg, "alpha").await;

            assert!(!Arc::ptr_eq(&alpha_after, &alpha_prebuilt));
            assert_eq!(alpha.creates(), 1);
        }

        #[tokio::test]
        async fn invalidate_keeps_other_engines_built() {
            let beta = CountingFactory::new("beta");
            let mut reg = TtsRegistry::new();
            reg.register_built(CountingFactory::new("alpha"), null_engine("alpha"));
            reg.register(beta.clone());
            let beta_before = engine_of(&reg, "beta").await;

            reg.invalidate(&id("alpha"));
            let beta_after = engine_of(&reg, "beta").await;

            assert!(Arc::ptr_eq(&beta_before, &beta_after));
            assert_eq!(beta.creates(), 1);
        }

        #[tokio::test]
        async fn invalidate_all_rebuilds_each_engine_once_on_next_use() {
            let factories = [CountingFactory::new("alpha"), CountingFactory::new("beta")];
            let mut reg = TtsRegistry::new();
            for (name, factory) in ["alpha", "beta"].into_iter().zip(&factories) {
                reg.register(factory.clone());
                engine_of(&reg, name).await;
            }

            reg.invalidate_all();
            for name in ["alpha", "beta"] {
                engine_of(&reg, name).await;
                engine_of(&reg, name).await;
            }

            assert_eq!(factories.map(|f| f.creates()), [2, 2]);
        }

        #[test]
        fn invalidate_of_unregistered_engine_registers_nothing() {
            let mut reg = TtsRegistry::new();

            reg.invalidate(&id("ghost"));

            assert!(reg.engine_ids().is_empty());
        }
    }

    mod engine_slot {
        use super::*;

        #[tokio::test]
        async fn every_use_shares_one_built_instance() {
            let factory = CountingFactory::new("alpha");
            let mut reg = TtsRegistry::new();
            reg.register(factory.clone());

            let first = engine_of(&reg, "alpha").await;
            for _ in 0..4 {
                assert!(Arc::ptr_eq(&first, &engine_of(&reg, "alpha").await));
            }
            assert_eq!(factory.creates(), 1);
        }

        #[tokio::test]
        async fn failed_build_is_retried_on_next_use() {
            let factory = Arc::new(CountingFactory {
                failing_first: 1,
                ..CountingFactory::plain("alpha")
            });
            let mut reg = TtsRegistry::new();
            reg.register(factory.clone());
            let slot = reg.slot(&id("alpha")).expect("registered");

            let failed = slot.engine().await;
            let served = slot.engine().await;

            assert!(matches!(failed, Err(TtsError::EngineUnavailable { .. })));
            assert!(served.is_ok(), "the retry must serve the engine");
            assert_eq!(factory.creates(), 2);
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn concurrent_first_uses_build_engine_once() {
            const USERS: usize = 8;
            let (open_gate, gate) = std::sync::mpsc::channel();
            let (entered_tx, mut entered_rx) = tokio::sync::mpsc::unbounded_channel();
            let factory = Arc::new(CountingFactory {
                gate: Some(std::sync::Mutex::new(gate)),
                entered: Some(entered_tx),
                ..CountingFactory::plain("alpha")
            });
            let mut reg = TtsRegistry::new();
            reg.register(factory.clone());
            let slot = reg.slot(&id("alpha")).expect("registered");

            let users: Vec<_> = (0..USERS)
                .map(|_| {
                    let slot = Arc::clone(&slot);
                    tokio::spawn(async move { slot.engine().await })
                })
                .collect();
            entered_rx.recv().await.expect("a build started");
            for _ in 0..USERS {
                tokio::task::yield_now().await;
            }
            for _ in 0..USERS {
                open_gate.send(()).expect("factory listening");
            }
            let mut engines = Vec::new();
            for user in users {
                engines.push(user.await.expect("task").expect("engine"));
            }

            assert_eq!(factory.creates(), 1);
            assert!(engines.iter().all(|e| Arc::ptr_eq(e, &engines[0])));
        }

        #[tokio::test]
        async fn serves_pre_built_engine_without_calling_its_factory() {
            let factory = CountingFactory::new("alpha");
            let prebuilt = null_engine("alpha");
            let mut reg = TtsRegistry::new();
            reg.register_built(factory.clone(), prebuilt.clone());

            let served = engine_of(&reg, "alpha").await;

            assert!(Arc::ptr_eq(&served, &prebuilt));
            assert_eq!(factory.creates(), 0);
        }

        #[tokio::test]
        async fn slot_taken_before_invalidation_keeps_serving_its_engine() {
            let factory = CountingFactory::new("alpha");
            let mut reg = TtsRegistry::new();
            reg.register(factory.clone());
            let in_flight = reg.slot(&id("alpha")).expect("registered");
            let old = in_flight.engine().await.expect("engine");

            reg.invalidate(&id("alpha"));
            let still_old = in_flight.engine().await.expect("engine");

            assert!(Arc::ptr_eq(&old, &still_old));
            assert_eq!(factory.creates(), 1);
        }
    }

    mod build_engine {
        use super::*;

        #[tokio::test]
        async fn reports_engine_unavailable_when_factory_panics() {
            let result = build_engine(&id("alpha"), Arc::new(PanickingFactory)).await;

            assert!(
                matches!(&result, Err(TtsError::EngineUnavailable { id, .. }) if id.0 == "alpha"),
                "expected EngineUnavailable for alpha"
            );
        }
    }
}
