#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use forge_audio::{AudioError, AudioSink, ControlledPlayback, PlaybackControl};
use forge_speak_queue::{QueueConfig, SpeakCommand, SpeakEvent, SpeakEventStream};
use forge_speech_types::AssignmentStrategy;
use forge_speech_types::PcmBuffer;

use crate::common::{make_deps, next_matching, request, standard_registry};

const DEVICE_REFUSAL: &str = "device 'hw:9,9' not found";

struct RefusingSink;

#[async_trait]
impl AudioSink for RefusingSink {
    async fn start(&self, _buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
        Err(AudioError::Host(DEVICE_REFUSAL.to_owned()))
    }
}

#[tokio::test]
async fn fails_utterance_with_device_reason_when_device_refuses_stream() {
    let deps = make_deps(
        standard_registry(),
        Arc::new(RefusingSink),
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::Enqueue(request(
            "viewer",
            "the device is gone",
        )))
        .await
        .unwrap();

    let outcome = next_matching(&mut stream, |event| {
        matches!(
            event,
            SpeakEvent::Failed { .. } | SpeakEvent::Finished { .. }
        )
    })
    .await;
    let SpeakEvent::Failed { message, .. } = outcome else {
        panic!("a device that never opened must not finish the utterance, got {outcome:?}");
    };
    assert_eq!(
        (
            message.code().to_string(),
            message.detail().map(|d| d.as_str().to_owned()),
        ),
        (
            "speak.audio_host_failed".to_owned(),
            Some(DEVICE_REFUSAL.to_owned()),
        ),
        "the device reason was replaced"
    );
}

const HUNG_START_WAIT: Duration = Duration::from_secs(3_600);

async fn wait_past_the_start_timeout<F>(stream: &mut SpeakEventStream, settled: F)
where
    F: Fn(&SpeakEvent) -> bool,
{
    let settled_in_time = tokio::time::timeout(HUNG_START_WAIT, async {
        while let Ok(event) = stream.recv().await {
            if settled(&event) {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(settled_in_time, Ok(true), "the hung start never settled");
}

struct MarkOnDrop(Arc<AtomicBool>);

impl Drop for MarkOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct HangsOnFirstStart {
    hang_next: AtomicBool,
    start_abandoned: Arc<AtomicBool>,
}

impl HangsOnFirstStart {
    fn new() -> Self {
        Self {
            hang_next: AtomicBool::new(true),
            start_abandoned: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[async_trait]
impl AudioSink for HangsOnFirstStart {
    async fn start(&self, _buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
        if self.hang_next.swap(false, Ordering::SeqCst) {
            let _abandoned = MarkOnDrop(Arc::clone(&self.start_abandoned));
            std::future::pending::<()>().await;
        }
        Ok(ControlledPlayback::new(
            PlaybackControl::new(),
            std::future::ready(Ok(())),
        ))
    }
}

struct HungStartRun {
    handle: forge_speak_queue::SpeakQueueHandle,
    stream: SpeakEventStream,
    hung_id: forge_speak_queue::RequestId,
    abandoned: Arc<AtomicBool>,
}

fn spawn_with_hanging_first_start() -> HungStartRun {
    let sink = Arc::new(HangsOnFirstStart::new());
    let abandoned = Arc::clone(&sink.start_abandoned);
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let (handle, stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
    HungStartRun {
        handle,
        stream,
        hung_id: forge_speak_queue::RequestId::new(),
        abandoned,
    }
}

impl HungStartRun {
    async fn enqueue_hung_and_wait_for_timeout(&mut self) {
        let hung = request("viewer", "the device hangs on this one");
        self.hung_id = hung.request_id.clone();
        self.handle.send(SpeakCommand::Enqueue(hung)).await.unwrap();
        let hung_id = self.hung_id.clone();
        wait_past_the_start_timeout(&mut self.stream, |event| {
            matches!(
                event,
                SpeakEvent::Failed { request_id, message, .. }
                    if *request_id == hung_id
                        && message.code().to_string() == "speak.audio_start_timed_out"
            )
        })
        .await;
    }

    async fn play_next_to_finish(&mut self) {
        let next = request("viewer", "this one plays after the hang");
        let next_id = next.request_id.clone();
        self.handle.send(SpeakCommand::Enqueue(next)).await.unwrap();
        wait_past_the_start_timeout(
            &mut self.stream,
            |event| matches!(event, SpeakEvent::Finished { request_id, .. } if *request_id == next_id),
        )
        .await;
    }
}

mod start_never_returns {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails_utterance_as_start_timed_out() {
        let mut run = spawn_with_hanging_first_start();

        run.enqueue_hung_and_wait_for_timeout().await;
    }

    #[tokio::test(start_paused = true)]
    async fn next_utterance_still_plays() {
        let mut run = spawn_with_hanging_first_start();
        run.enqueue_hung_and_wait_for_timeout().await;

        run.play_next_to_finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn drops_timed_out_start_so_sink_can_stop_it() {
        let mut run = spawn_with_hanging_first_start();
        run.enqueue_hung_and_wait_for_timeout().await;
        run.play_next_to_finish().await;

        assert!(
            run.abandoned.load(Ordering::SeqCst),
            "the timed-out start must be dropped so the sink can stop it"
        );
    }
}
