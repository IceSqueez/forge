#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_speak_queue::{QueueConfig, RequestId, SpeakCommand, SpeakEvent, SpeakEventStream};
use forge_speech_types::AssignmentStrategy;
use forge_speech_types::{EngineId, PcmBuffer, TtsVoice};
use forge_tts_core::{SynthesisRequest, TtsEngine, TtsEngineFactory, TtsError, TtsRegistry};
use rstest::rstest;
use tokio::sync::Notify;

use crate::common::{
    assert_no_event_once_settled_on_paused_clock, make_deps, next_matching, payload_of,
    recording_bus, recording_sink, request, voice, wait_for,
};
use forge_events::test_support::CapturingPublisher;

const ENGINE: &str = "gated";
const HANGING_TEXT: &str = "this synthesis never returns";
const SHORT_SYNTHESIS_TIMEOUT: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Gate {
    entered: Notify,
    release: Notify,
}

struct GatedEngine {
    id: EngineId,
    gate: Option<Arc<Gate>>,
}

#[async_trait]
impl TtsEngine for GatedEngine {
    fn engine_id(&self) -> &EngineId {
        &self.id
    }
    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        Ok(vec![voice("gated-voice", ENGINE)])
    }
    async fn synthesize(&self, req: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        if req.text.as_str() == HANGING_TEXT {
            std::future::pending::<()>().await;
        }
        if let Some(gate) = &self.gate {
            gate.entered.notify_one();
            gate.release.notified().await;
        }
        Ok(PcmBuffer::new(vec![0i16; 4], 22_050, 1))
    }
}

struct GatedFactory {
    gate: Option<Arc<Gate>>,
}

impl TtsEngineFactory for GatedFactory {
    fn engine_id(&self) -> EngineId {
        EngineId(ENGINE.into())
    }

    fn class(&self) -> forge_tts_core::EngineClass {
        forge_tts_core::EngineClass::Local
    }

    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
        Ok(Box::new(GatedEngine {
            id: EngineId(ENGINE.into()),
            gate: self.gate.clone(),
        }))
    }
}

fn config() -> QueueConfig {
    QueueConfig {
        per_user_limit: 10,
        max_queue_len: 50,
        ..QueueConfig::default()
    }
}

fn is_started_with_a_voice(ev: &SpeakEvent) -> bool {
    matches!(ev, SpeakEvent::Started { voice_id, .. } if voice_id.is_some())
}

fn is_finished(ev: &SpeakEvent, id: &RequestId) -> bool {
    matches!(ev, SpeakEvent::Finished { request_id } if request_id == id)
}

struct Harness {
    handle: forge_speak_queue::SpeakQueueHandle,
    stream: SpeakEventStream,
    plays: Arc<Mutex<usize>>,
    bus: Arc<CapturingPublisher>,
}

impl Harness {
    fn plays(&self) -> usize {
        *self.plays.lock().unwrap()
    }
}

fn spawn_queue(config: QueueConfig, gate: Option<Arc<Gate>>) -> Harness {
    let (sink, plays) = recording_sink();
    let mut registry = TtsRegistry::new();
    registry.register(Arc::new(GatedFactory { gate }));
    let (deps, bus) = recording_bus(make_deps(
        registry,
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    ));
    let (handle, stream) = forge_speak_queue::spawn(config, deps);
    Harness {
        handle,
        stream,
        plays,
        bus,
    }
}

async fn paused_mid_synthesis(q: &mut Harness, gate: &Gate, text: &str) -> RequestId {
    let req = request("viewer", text);
    let id = req.request_id.clone();
    q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    gate.entered.notified().await;
    q.handle.send(SpeakCommand::Pause).await.unwrap();
    wait_for(&mut q.stream, |e| matches!(e, SpeakEvent::Paused)).await;
    gate.release.notify_one();
    id
}

#[tokio::test(start_paused = true)]
async fn clip_synthesized_while_paused_is_held_until_resume() {
    let gate = Arc::new(Gate::default());
    let mut q = spawn_queue(config(), Some(Arc::clone(&gate)));
    let id = paused_mid_synthesis(&mut q, &gate, "sponsor read in progress").await;

    assert_no_event_once_settled_on_paused_clock(&mut q.stream, |e| {
        is_started_with_a_voice(e) || is_finished(e, &id)
    })
    .await;
    assert_eq!(q.plays(), 0, "the sink ran while the queue was paused");

    q.handle.send(SpeakCommand::Resume).await.unwrap();
    wait_for(&mut q.stream, |e| is_finished(e, &id)).await;
    assert_eq!(q.plays(), 1, "resume must play the held clip once");
}

async fn skip_held_clip_then_play_next(q: &mut Harness, gate: &Gate) -> RequestId {
    let held = paused_mid_synthesis(q, gate, "held then skipped").await;
    assert_no_event_once_settled_on_paused_clock(&mut q.stream, is_started_with_a_voice).await;

    q.handle.send(SpeakCommand::Skip).await.unwrap();
    wait_for(
        &mut q.stream,
        |e| matches!(e, SpeakEvent::Skipped { request_id, .. } if *request_id == held),
    )
    .await;
    let next = request("viewer", "the next message");
    let next_id = next.request_id.clone();
    q.handle.send(SpeakCommand::Enqueue(next)).await.unwrap();
    q.handle.send(SpeakCommand::Resume).await.unwrap();
    gate.entered.notified().await;
    gate.release.notify_one();
    wait_for(&mut q.stream, |e| is_finished(e, &next_id)).await;
    held
}

mod skip_held_clip {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn reports_user_skip_on_bus() {
        let gate = Arc::new(Gate::default());
        let mut q = spawn_queue(config(), Some(Arc::clone(&gate)));

        let held = skip_held_clip_then_play_next(&mut q, &gate).await;

        assert_eq!(
            payload_of(&q.bus, "speak.skipped", &held).map(|p| p["reason"].clone()),
            Some(serde_json::json!("user_skip"))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn lets_only_next_message_reach_sink_after_resume() {
        let gate = Arc::new(Gate::default());
        let mut q = spawn_queue(config(), Some(Arc::clone(&gate)));

        skip_held_clip_then_play_next(&mut q, &gate).await;

        assert_eq!(
            q.plays(),
            1,
            "only the next message may reach the sink, never the skipped held clip"
        );
    }
}

async fn run_stuck_then_next() -> (Harness, RequestId) {
    let mut q = spawn_queue(
        QueueConfig {
            timeout_per_item: SHORT_SYNTHESIS_TIMEOUT,
            ..config()
        },
        None,
    );
    let stuck = request("viewer", HANGING_TEXT);
    let stuck_id = stuck.request_id.clone();
    let next = request("viewer", "spoken after the stuck one");
    let next_id = next.request_id.clone();

    q.handle.send(SpeakCommand::Enqueue(stuck)).await.unwrap();
    q.handle.send(SpeakCommand::Enqueue(next)).await.unwrap();
    wait_for(&mut q.stream, |e| is_finished(e, &next_id)).await;
    (q, stuck_id)
}

mod synthesis_past_timeout_per_item {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails_as_engine_timeout() {
        let (q, stuck_id) = run_stuck_then_next().await;

        assert_eq!(
            payload_of(&q.bus, "speak.failed", &stuck_id).map(|p| p["reason"].clone()),
            Some(serde_json::json!("engine_timeout"))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn plays_next_message_only() {
        let (q, _) = run_stuck_then_next().await;

        assert_eq!(q.plays(), 1, "only the message after the stuck one played");
    }
}

async fn speak_once(q: &mut Harness, viewer: &str) {
    let req = request(viewer, "the message a replay repeats");
    let id = req.request_id.clone();
    q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    wait_for(&mut q.stream, |e| is_finished(e, &id)).await;
    q.handle.send(SpeakCommand::Pause).await.unwrap();
    wait_for(&mut q.stream, |e| matches!(e, SpeakEvent::Paused)).await;
}

async fn enqueue_admitted(q: &mut Harness, viewer: &str) {
    let req = request(viewer, "already waiting");
    let id = req.request_id.clone();
    q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    wait_for(
        &mut q.stream,
        |e| matches!(e, SpeakEvent::Enqueued { request_id, .. } if *request_id == id),
    )
    .await;
}

async fn next_admission(q: &mut Harness) -> SpeakEvent {
    next_matching(&mut q.stream, |e| {
        matches!(e, SpeakEvent::Enqueued { .. } | SpeakEvent::Rejected { .. })
    })
    .await
}

mod replay {
    use super::*;

    #[rstest]
    #[case::queue_full(
        QueueConfig { max_queue_len: 1, ..config() },
        "someone-else",
        "speak.rejected_queue_full"
    )]
    #[case::per_user_limit_spent(
        QueueConfig { per_user_limit: 1, ..config() },
        "replayed-viewer",
        "speak.rejected_per_user_limit"
    )]
    #[tokio::test]
    async fn is_rejected_when(
        #[case] queue_config: QueueConfig,
        #[case] waiting_viewer: &str,
        #[case] expected_code: &str,
    ) {
        let mut q = spawn_queue(queue_config, None);
        speak_once(&mut q, "replayed-viewer").await;
        enqueue_admitted(&mut q, waiting_viewer).await;

        q.handle.send(SpeakCommand::Replay).await.unwrap();

        let admission = next_admission(&mut q).await;
        assert!(
            matches!(&admission, SpeakEvent::Rejected { message, .. } if message.code().to_string() == expected_code),
            "expected {expected_code}, got {admission:?}"
        );
    }

    #[tokio::test]
    async fn counts_against_viewer_limit_once_admitted() {
        let mut q = spawn_queue(
            QueueConfig {
                per_user_limit: 2,
                ..config()
            },
            None,
        );
        speak_once(&mut q, "replayed-viewer").await;
        enqueue_admitted(&mut q, "replayed-viewer").await;
        q.handle.send(SpeakCommand::Replay).await.unwrap();
        assert!(matches!(
            next_admission(&mut q).await,
            SpeakEvent::Enqueued { .. }
        ));

        q.handle
            .send(SpeakCommand::Enqueue(request(
                "replayed-viewer",
                "one too many",
            )))
            .await
            .unwrap();

        let admission = next_admission(&mut q).await;
        assert!(
            matches!(&admission, SpeakEvent::Rejected { message, .. } if message.code().to_string() == "speak.rejected_per_user_limit"),
            "the replay must have used one of the viewer's slots, got {admission:?}"
        );
    }
}
