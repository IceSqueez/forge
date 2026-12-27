#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test fixtures assert directly"
)]
use std::sync::Arc;

use async_trait::async_trait;
use forge_speak_queue::{QueueConfig, RequestId, SpeakCommand, SpeakEvent};
use forge_speech_types::{AssignmentStrategy, EngineId, PcmBuffer, TtsVoice};
use forge_tts_core::{SynthesisRequest, TtsEngine, TtsEngineFactory, TtsError, TtsRegistry};
use rstest::rstest;
use tokio::sync::Notify;

use crate::common::{HANG_GUARD, make_deps, recording_sink, request, voice, wait_for};

struct DropSignal(Arc<Notify>);

impl Drop for DropSignal {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

struct StuckEngine {
    entered: Arc<Notify>,
    dropped: Arc<Notify>,
}

#[async_trait]
impl TtsEngine for StuckEngine {
    fn engine_id(&self) -> &EngineId {
        static ID: std::sync::OnceLock<EngineId> = std::sync::OnceLock::new();
        ID.get_or_init(|| EngineId("stuck".into()))
    }
    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        Ok(vec![voice("s-voice", "stuck")])
    }
    async fn synthesize(&self, _req: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        let _guard = DropSignal(Arc::clone(&self.dropped));
        self.entered.notify_one();
        std::future::pending::<()>().await;
        Ok(PcmBuffer::new(vec![0i16; 8], 22_050, 1))
    }
}

struct StuckFactory {
    entered: Arc<Notify>,
    dropped: Arc<Notify>,
}

impl TtsEngineFactory for StuckFactory {
    fn engine_id(&self) -> EngineId {
        EngineId("stuck".into())
    }

    fn class(&self) -> forge_tts_core::EngineClass {
        forge_tts_core::EngineClass::Local
    }

    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
        Ok(Box::new(StuckEngine {
            entered: Arc::clone(&self.entered),
            dropped: Arc::clone(&self.dropped),
        }))
    }
}

struct Harness {
    handle: forge_speak_queue::SpeakQueueHandle,
    _stream: forge_speak_queue::SpeakEventStream,
    request_id: RequestId,
    dropped: Arc<Notify>,
}

async fn with_synthesis_in_flight() -> Harness {
    let entered = Arc::new(Notify::new());
    let dropped = Arc::new(Notify::new());
    let mut registry = TtsRegistry::new();
    registry.register(Arc::new(StuckFactory {
        entered: Arc::clone(&entered),
        dropped: Arc::clone(&dropped),
    }));
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        registry,
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
    let req = request("viewer", "never finishes synthesizing");
    let request_id = req.request_id.clone();
    handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    wait_for_entered(&entered).await;
    wait_for(&mut stream, |e| matches!(e, SpeakEvent::Enqueued { .. })).await;
    Harness {
        handle,
        _stream: stream,
        request_id,
        dropped,
    }
}

async fn wait_for_entered(entered: &Notify) {
    tokio::time::timeout(HANG_GUARD, entered.notified())
        .await
        .expect("the engine never started synthesizing");
}

async fn assert_synthesis_future_dropped(dropped: &Notify) {
    tokio::time::timeout(HANG_GUARD, dropped.notified())
        .await
        .expect("the in-flight synthesis kept running after the item was abandoned");
}

#[derive(Clone, Copy)]
enum StopCommand {
    Skip,
    Clear,
    Cancel,
}

impl StopCommand {
    fn command(self, active: &RequestId) -> SpeakCommand {
        match self {
            Self::Skip => SpeakCommand::Skip,
            Self::Clear => SpeakCommand::Clear,
            Self::Cancel => SpeakCommand::Cancel(active.clone()),
        }
    }
}

#[rstest]
#[case::skip(StopCommand::Skip)]
#[case::clear(StopCommand::Clear)]
#[case::cancel_active(StopCommand::Cancel)]
#[tokio::test]
async fn in_flight_synthesis_is_aborted_by(#[case] stop: StopCommand) {
    let h = with_synthesis_in_flight().await;

    h.handle.send(stop.command(&h.request_id)).await.unwrap();

    assert_synthesis_future_dropped(&h.dropped).await;
}
