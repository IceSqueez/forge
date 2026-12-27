#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_audio::{
    AudioSink, PlaybackCorrelation, PlaybackTarget, RemoteDestinationId, TargetedSinkFactory,
};
use forge_speak_queue::{
    QueueConfig, RequestId, SpeakCommand, SpeakEvent, SpeakEventStream, SpeakQueueHandle,
    SpeakRequest,
};
use forge_speech_types::AssignmentStrategy;
use forge_speech_types::PcmBuffer;
use forge_speech_types::{EngineId, TtsVoice};
use forge_tts_core::{SynthesisRequest, TtsEngine, TtsEngineFactory, TtsError, TtsRegistry};
use rstest::rstest;
use tokio::sync::Notify;

use crate::common::{
    drain_once_settled_on_paused_clock, make_deps, next_event, next_matching, recording_sink,
    request, standard_registry, voice, wait_for,
};

struct RecordingLegs {
    targets: Mutex<Vec<PlaybackTarget>>,
    legs: Arc<dyn AudioSink>,
    plays: Arc<Mutex<usize>>,
}

impl RecordingLegs {
    fn new() -> Arc<Self> {
        let (legs, plays) = recording_sink();
        Arc::new(Self {
            targets: Mutex::new(Vec::new()),
            legs,
            plays,
        })
    }

    fn plays(&self) -> usize {
        *self.plays.lock().unwrap()
    }
}

impl TargetedSinkFactory for RecordingLegs {
    fn sink_for(&self, target: &PlaybackTarget) -> Arc<dyn AudioSink> {
        self.targets.lock().unwrap().push(target.clone());
        Arc::clone(&self.legs)
    }
}

fn target() -> PlaybackTarget {
    PlaybackTarget {
        destination: RemoteDestinationId::new("stage-alert"),
        correlation: PlaybackCorrelation::new("01J9ZC4W6R7Q2N3M4K5P6S7T8V"),
    }
}

fn targeted(text: &str) -> SpeakRequest {
    SpeakRequest {
        target: Some(target()),
        ..request("donor", text)
    }
}

fn is_terminal_for(event: &SpeakEvent, id: &RequestId) -> bool {
    match event {
        SpeakEvent::Finished { request_id }
        | SpeakEvent::Failed { request_id, .. }
        | SpeakEvent::Skipped { request_id, .. }
        | SpeakEvent::Removed { request_id }
        | SpeakEvent::Rejected { request_id, .. } => request_id == id,
        _ => false,
    }
}

async fn terminal_of(stream: &mut SpeakEventStream, id: &RequestId) -> SpeakEvent {
    next_matching(stream, |event| is_terminal_for(event, id)).await
}

mod targeted_speech {
    use super::*;

    #[tokio::test]
    async fn plays_only_through_its_target_legs() {
        let (global, global_plays) = recording_sink();
        let deps = make_deps(
            standard_registry(),
            global,
            AssignmentStrategy::DeterministicByName,
            vec![],
        );
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
        let legs = RecordingLegs::new();
        handle.install_targeted_legs(legs.clone());

        let speech = targeted("thanks for the five");
        let id = speech.request_id.clone();
        handle.send(SpeakCommand::Enqueue(speech)).await.unwrap();

        assert!(
            matches!(
                terminal_of(&mut stream, &id).await,
                SpeakEvent::Finished { .. }
            ),
            "a targeted request with legs installed did not play to the end"
        );
        assert_eq!(
            (
                *global_plays.lock().unwrap(),
                legs.plays(),
                legs.targets.lock().unwrap().clone()
            ),
            (0, 1, vec![target()]),
            "show speech reached the global receiver too, or its legs were built for another target"
        );
    }

    async fn enqueue_targeted_without_legs() -> (SpeakEvent, Arc<Mutex<usize>>) {
        let (global, global_plays) = recording_sink();
        let deps = make_deps(
            standard_registry(),
            global,
            AssignmentStrategy::DeterministicByName,
            vec![],
        );
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

        let speech = targeted("thanks for the five");
        let id = speech.request_id.clone();
        handle.send(SpeakCommand::Enqueue(speech)).await.unwrap();

        (terminal_of(&mut stream, &id).await, global_plays)
    }

    #[tokio::test]
    async fn fails_when_no_legs_are_installed() {
        let (outcome, _global_plays) = enqueue_targeted_without_legs().await;

        assert!(
            matches!(outcome, SpeakEvent::Failed { .. }),
            "a targeted request with no legs ended as {outcome:?}"
        );
    }

    #[tokio::test]
    async fn never_falls_back_to_queue_sink_when_no_legs_are_installed() {
        let (_outcome, global_plays) = enqueue_targeted_without_legs().await;

        assert_eq!(*global_plays.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn replay_plays_again_on_its_overlay_only() {
        let (global, global_plays) = recording_sink();
        let deps = make_deps(
            standard_registry(),
            global,
            AssignmentStrategy::DeterministicByName,
            vec![],
        );
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
        let legs = RecordingLegs::new();
        handle.install_targeted_legs(legs.clone());
        let speech = targeted("thanks for the five");
        let id = speech.request_id.clone();
        handle.send(SpeakCommand::Enqueue(speech)).await.unwrap();
        terminal_of(&mut stream, &id).await;

        handle.send(SpeakCommand::Replay).await.unwrap();
        let replayed = loop {
            match stream.recv().await {
                Ok(SpeakEvent::Enqueued { request_id, .. }) => break request_id,
                Ok(_) => continue,
                Err(e) => panic!("the replay was never admitted: {e:?}"),
            }
        };
        let outcome = terminal_of(&mut stream, &replayed).await;

        assert_eq!(
            (
                matches!(outcome, SpeakEvent::Finished { .. }),
                *global_plays.lock().unwrap(),
                legs.targets.lock().unwrap().clone()
            ),
            (true, 0, vec![target(), target()]),
            "a replayed show speech lost its overlay target and reached the global receiver"
        );
    }
}

mod untargeted_speech {
    use super::*;

    #[tokio::test]
    async fn keeps_queue_sink_while_targeted_legs_are_installed() {
        let (global, global_plays) = recording_sink();
        let deps = make_deps(
            standard_registry(),
            global,
            AssignmentStrategy::DeterministicByName,
            vec![],
        );
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
        let legs = RecordingLegs::new();
        handle.install_targeted_legs(legs.clone());

        let chat = request("viewer", "hello chat");
        let id = chat.request_id.clone();
        handle.send(SpeakCommand::Enqueue(chat)).await.unwrap();

        assert!(matches!(
            terminal_of(&mut stream, &id).await,
            SpeakEvent::Finished { .. }
        ));
        assert_eq!(
            (*global_plays.lock().unwrap(), legs.plays()),
            (1, 0),
            "ordinary speech left the global route once show legs were installed"
        );
    }
}

struct GatedEngine {
    gate: Arc<Notify>,
}

#[async_trait]
impl TtsEngine for GatedEngine {
    fn engine_id(&self) -> &EngineId {
        static ID: std::sync::OnceLock<EngineId> = std::sync::OnceLock::new();
        ID.get_or_init(|| EngineId("gate".into()))
    }
    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        Ok(vec![voice("g-voice", "gate")])
    }
    async fn synthesize(&self, _req: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        self.gate.notified().await;
        Ok(PcmBuffer::new(vec![0i16; 8], 22_050, 1))
    }
}

struct GatedFactory {
    gate: Arc<Notify>,
}

impl TtsEngineFactory for GatedFactory {
    fn engine_id(&self) -> EngineId {
        EngineId("gate".into())
    }

    fn class(&self) -> forge_tts_core::EngineClass {
        forge_tts_core::EngineClass::Local
    }

    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
        Ok(Box::new(GatedEngine {
            gate: self.gate.clone(),
        }))
    }
}

async fn held_queue() -> (SpeakQueueHandle, SpeakEventStream, Arc<Notify>, RequestId) {
    let gate = Arc::new(Notify::new());
    let mut registry = TtsRegistry::new();
    registry.register(Arc::new(GatedFactory { gate: gate.clone() }));
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        registry,
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
    let head = request("viewer", "on screen now");
    let head_id = head.request_id.clone();
    handle.send(SpeakCommand::Enqueue(head)).await.unwrap();
    wait_for(
        &mut stream,
        |e| matches!(e, SpeakEvent::Started { request_id, .. } if *request_id == head_id),
    )
    .await;
    (handle, stream, gate, head_id)
}

async fn enqueue_waiting(handle: &SpeakQueueHandle, count: usize) -> Vec<RequestId> {
    let mut ids = Vec::new();
    for index in 0..count {
        let waiting = targeted(&format!("waiting {index}"));
        ids.push(waiting.request_id.clone());
        handle.send(SpeakCommand::Enqueue(waiting)).await.unwrap();
    }
    ids
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Terminal {
    Finished,
    Failed,
    Skipped,
    Removed,
    Rejected,
}

fn terminal_of_event(event: SpeakEvent) -> Option<(RequestId, Terminal)> {
    match event {
        SpeakEvent::Finished { request_id } => Some((request_id, Terminal::Finished)),
        SpeakEvent::Failed { request_id, .. } => Some((request_id, Terminal::Failed)),
        SpeakEvent::Skipped { request_id, .. } => Some((request_id, Terminal::Skipped)),
        SpeakEvent::Removed { request_id } => Some((request_id, Terminal::Removed)),
        SpeakEvent::Rejected { request_id, .. } => Some((request_id, Terminal::Rejected)),
        _ => None,
    }
}

async fn terminals_once_settled(
    stream: &mut SpeakEventStream,
    expected: &[&RequestId],
) -> HashMap<RequestId, Vec<Terminal>> {
    let mut seen: HashMap<RequestId, Vec<Terminal>> = HashMap::new();
    while !expected.iter().all(|id| seen.contains_key(*id)) {
        if let Some((id, terminal)) = terminal_of_event(next_event(stream).await) {
            seen.entry(id).or_default().push(terminal);
        }
    }
    for event in drain_once_settled_on_paused_clock(stream).await {
        if let Some((id, terminal)) = terminal_of_event(event) {
            seen.entry(id).or_default().push(terminal);
        }
    }
    seen
}

mod cancel {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn ends_waiting_request_as_removed() {
        let (handle, mut stream, gate, _head) = held_queue().await;
        let waiting = enqueue_waiting(&handle, 1).await.remove(0);

        handle
            .send(SpeakCommand::Cancel(waiting.clone()))
            .await
            .unwrap();
        gate.notify_one();

        let seen = terminals_once_settled(&mut stream, &[&waiting]).await;
        assert_eq!(seen.get(&waiting).cloned(), Some(vec![Terminal::Removed]));
    }

    #[tokio::test(start_paused = true)]
    async fn ends_active_request_as_skipped_exactly_once_when_repeated() {
        let (handle, mut stream, gate, head) = held_queue().await;

        handle
            .send(SpeakCommand::Cancel(head.clone()))
            .await
            .unwrap();
        handle
            .send(SpeakCommand::Cancel(head.clone()))
            .await
            .unwrap();
        gate.notify_one();

        let seen = terminals_once_settled(&mut stream, &[&head]).await;
        assert_eq!(
            seen.get(&head).cloned(),
            Some(vec![Terminal::Skipped]),
            "a repeated cancel reached the active request again"
        );
    }
}

mod clear {
    use super::*;

    #[rstest]
    #[case::clear(SpeakCommand::Clear)]
    #[case::clear_pending(SpeakCommand::ClearPending)]
    #[tokio::test(start_paused = true)]
    async fn ends_every_dropped_request_as_removed_so_no_waiter_hangs(
        #[case] command: SpeakCommand,
    ) {
        let (handle, mut stream, gate, head) = held_queue().await;
        let waiting = enqueue_waiting(&handle, 2).await;

        handle.send(command).await.unwrap();
        gate.notify_one();

        let expected: Vec<&RequestId> = waiting.iter().chain([&head]).collect();
        let seen = terminals_once_settled(&mut stream, &expected).await;
        let dropped: Vec<_> = waiting.iter().map(|id| seen.get(id).cloned()).collect();
        assert_eq!(dropped, vec![Some(vec![Terminal::Removed]); waiting.len()]);
    }

    #[rstest]
    #[case::clear_skips_head(SpeakCommand::Clear, Terminal::Skipped)]
    #[case::clear_pending_lets_head_finish(SpeakCommand::ClearPending, Terminal::Finished)]
    #[tokio::test(start_paused = true)]
    async fn ends_head_request_exactly_once(
        #[case] command: SpeakCommand,
        #[case] head_ends_as: Terminal,
    ) {
        let (handle, mut stream, gate, head) = held_queue().await;
        let waiting = enqueue_waiting(&handle, 2).await;

        handle.send(command).await.unwrap();
        gate.notify_one();

        let expected: Vec<&RequestId> = waiting.iter().chain([&head]).collect();
        let seen = terminals_once_settled(&mut stream, &expected).await;
        assert_eq!(seen.get(&head).cloned(), Some(vec![head_ends_as]));
    }
}
