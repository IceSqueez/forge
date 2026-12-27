#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_audio::{
    AudioError, AudioSink, ControlledPlayback, PlaybackControl, RemoteAudioDestination, RemoteClip,
    RemoteCommand, RemoteDelivery, RemoteDestinationId, RemoteSink, RemoteVerdict,
};
use forge_speak_queue::{
    Priority, QueueConfig, RequestId, SpeakCommand, SpeakEvent, SpeakEventStream, SpeakQueueHandle,
};
use forge_speech_types::{AssignmentStrategy, PcmBuffer};
use forge_types::RemoteClipId;
use rstest::rstest;
use tokio::sync::{Notify, mpsc, oneshot};

use crate::common::{make_deps, request, standard_registry, wait_for};

const DESTINATION: &str = "stage-audio";
const COMMAND_WAIT: Duration = Duration::from_secs(30);
const PAST_THE_START_BOUND: Duration = Duration::from_secs(6);
const PAST_ONE_CONTROL_POLL: Duration = Duration::from_millis(200);

enum Start {
    Hang,
    Immediately,
    Gated(oneshot::Receiver<()>),
    Panics,
}

struct ScriptedSink {
    script: Mutex<VecDeque<(Start, oneshot::Receiver<()>)>>,
    entered: mpsc::UnboundedSender<usize>,
    calls: AtomicUsize,
    live: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}

impl ScriptedSink {
    fn new(
        script: Vec<(Start, oneshot::Receiver<()>)>,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<usize>) {
        let (entered, arrivals) = mpsc::unbounded_channel();
        let sink = Arc::new(Self {
            script: Mutex::new(script.into()),
            entered,
            calls: AtomicUsize::new(0),
            live: Arc::new(AtomicUsize::new(0)),
            peak: Arc::new(AtomicUsize::new(0)),
        });
        (sink, arrivals)
    }
}

#[async_trait]
impl AudioSink for ScriptedSink {
    async fn start(&self, _buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        let live_now = self.live.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(live_now, Ordering::SeqCst);
        let scripted = self.script.lock().unwrap().pop_front();
        self.entered.send(call).unwrap();
        let (start, finish) = scripted.expect("every start is scripted");
        match start {
            Start::Hang => std::future::pending::<()>().await,
            Start::Immediately => {}
            Start::Gated(gate) => gate.await.unwrap(),
            Start::Panics => panic!("the device driver blew up"),
        }
        let live = Arc::clone(&self.live);
        Ok(ControlledPlayback::new(
            PlaybackControl::new(),
            async move {
                finish.await.unwrap();
                live.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            },
        ))
    }
}

fn finishes_at_once() -> oneshot::Receiver<()> {
    let (done, finish) = oneshot::channel();
    done.send(()).unwrap();
    finish
}

fn spawn_queue(sink: Arc<dyn AudioSink>) -> (SpeakQueueHandle, SpeakEventStream) {
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    forge_speak_queue::spawn(QueueConfig::default(), deps)
}

async fn events_until_pause_marker(
    handle: &SpeakQueueHandle,
    stream: &mut SpeakEventStream,
) -> Vec<SpeakEvent> {
    handle.send(SpeakCommand::Pause).await.unwrap();
    let mut seen = Vec::new();
    loop {
        let event = tokio::time::timeout(COMMAND_WAIT, stream.recv())
            .await
            .unwrap()
            .unwrap();
        if matches!(event, SpeakEvent::Paused) {
            return seen;
        }
        seen.push(event);
    }
}

mod hung_start {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn answers_commands_while_sink_hangs() {
        let (sink, mut entered) = ScriptedSink::new(vec![(Start::Hang, finishes_at_once())]);
        let (handle, mut stream) = spawn_queue(sink);
        let waiting = request("viewer", "enqueued while the device hangs");
        let waiting_id = waiting.request_id.clone();

        handle
            .send(SpeakCommand::Enqueue(request("viewer", "hangs")))
            .await
            .unwrap();
        entered.recv().await.unwrap();
        let hang_began = tokio::time::Instant::now();
        handle.send(SpeakCommand::Enqueue(waiting)).await.unwrap();
        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Enqueued { request_id, .. } if *request_id == waiting_id),
        )
    .await;
        handle.send(SpeakCommand::Pause).await.unwrap();
        wait_for(&mut stream, |event| matches!(event, SpeakEvent::Paused)).await;

        assert_eq!(
            hang_began.elapsed(),
            Duration::ZERO,
            "the actor must not wait for the start before answering"
        );
    }

    struct SkippedHungStart {
        handle: SpeakQueueHandle,
        stream: SpeakEventStream,
        hung_id: RequestId,
        skip_took: Duration,
    }

    async fn skip_hung_start_then_play_next() -> SkippedHungStart {
        let (sink, mut entered) = ScriptedSink::new(vec![
            (Start::Hang, finishes_at_once()),
            (Start::Immediately, finishes_at_once()),
        ]);
        let (handle, mut stream) = spawn_queue(sink);
        let hung = request("viewer", "hangs");
        let hung_id = hung.request_id.clone();
        let next = request("viewer", "plays right after the skip");
        let next_id = next.request_id.clone();

        handle.send(SpeakCommand::Enqueue(hung)).await.unwrap();
        entered.recv().await.unwrap();
        handle.send(SpeakCommand::Enqueue(next)).await.unwrap();
        let skipped_at = tokio::time::Instant::now();
        handle.send(SpeakCommand::Skip).await.unwrap();
        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Skipped { request_id, .. } if *request_id == hung_id),
        )
        .await;
        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Finished { request_id } if *request_id == next_id),
        )
        .await;
        SkippedHungStart {
            handle,
            stream,
            hung_id,
            skip_took: skipped_at.elapsed(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn skip_lands_at_once() {
        let run = skip_hung_start_then_play_next().await;

        assert_eq!(run.skip_took, Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn skipped_start_reports_no_failure_once_past_start_bound() {
        let mut run = skip_hung_start_then_play_next().await;

        tokio::time::sleep(PAST_THE_START_BOUND).await;
        let later = events_until_pause_marker(&run.handle, &mut run.stream).await;

        let hung_id = run.hung_id;
        assert!(
            !later.iter().any(
                |event| matches!(event, SpeakEvent::Failed { request_id, .. } if *request_id == hung_id)
            ),
            "a skipped utterance must not also fail when its start times out, got {later:?}"
        );
    }
}

mod panicking_start {
    use super::*;

    #[tokio::test]
    async fn fails_only_its_own_utterance() {
        let (sink, _entered) = ScriptedSink::new(vec![
            (Start::Panics, finishes_at_once()),
            (Start::Immediately, finishes_at_once()),
        ]);
        let (handle, mut stream) = spawn_queue(sink);
        let doomed = request("viewer", "panics");
        let doomed_id = doomed.request_id.clone();
        let next = request("viewer", "still plays");
        let next_id = next.request_id.clone();

        handle.send(SpeakCommand::Enqueue(doomed)).await.unwrap();
        handle.send(SpeakCommand::Enqueue(next)).await.unwrap();

        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Failed { request_id, .. } if *request_id == doomed_id),
        )
        .await;
        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Finished { request_id } if *request_id == next_id),
        )
        .await;
    }
}

mod slow_start {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn never_overlaps_utterances() {
        let (open_gate, gate) = oneshot::channel();
        let (finish_first, first_finish) = oneshot::channel();
        let (finish_second, second_finish) = oneshot::channel();
        let (sink, mut entered) = ScriptedSink::new(vec![
            (Start::Gated(gate), first_finish),
            (Start::Immediately, second_finish),
            (Start::Immediately, finishes_at_once()),
        ]);
        let peak = Arc::clone(&sink.peak);
        let (handle, mut stream) = spawn_queue(sink);

        let first = request("first", "slow to start");
        let normal = request("second", "normal priority");
        let mut urgent = request("third", "high priority");
        urgent.priority = Priority::High;
        let first_id = first.request_id.clone();

        handle.send(SpeakCommand::Enqueue(first)).await.unwrap();
        entered.recv().await.unwrap();
        handle.send(SpeakCommand::Enqueue(normal)).await.unwrap();
        handle.send(SpeakCommand::Enqueue(urgent)).await.unwrap();
        open_gate.send(()).unwrap();
        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Progress { request_id, .. } if *request_id == first_id),
        )
        .await;
        assert!(
            entered.try_recv().is_err(),
            "nothing else may reach the sink while the first clip plays"
        );

        finish_first.send(()).unwrap();
        assert_eq!(entered.recv().await, Some(1));
        finish_second.send(()).unwrap();

        let mut finished = 0;
        while finished < 3 {
            let event = tokio::time::timeout(COMMAND_WAIT, stream.recv())
                .await
                .unwrap()
                .unwrap();
            if matches!(event, SpeakEvent::Finished { .. }) {
                finished += 1;
            }
        }
        assert_eq!(peak.load(Ordering::SeqCst), 1);
    }
}

struct GatedPage {
    gates: Mutex<VecDeque<Option<oneshot::Receiver<()>>>>,
    delivered: AtomicUsize,
    arrivals: mpsc::UnboundedSender<String>,
    commands: mpsc::UnboundedSender<(String, RemoteCommand)>,
    settle: Notify,
}

struct Page {
    sink: Arc<dyn AudioSink>,
    page: Arc<GatedPage>,
    arrivals: mpsc::UnboundedReceiver<String>,
    commands: mpsc::UnboundedReceiver<(String, RemoteCommand)>,
}

fn page_with(gates: Vec<Option<oneshot::Receiver<()>>>) -> Page {
    let (arrived, arrivals) = mpsc::unbounded_channel();
    let (pushed, commands) = mpsc::unbounded_channel();
    let page = Arc::new(GatedPage {
        gates: Mutex::new(gates.into()),
        delivered: AtomicUsize::new(0),
        arrivals: arrived,
        commands: pushed,
        settle: Notify::new(),
    });
    let sink: Arc<dyn AudioSink> = Arc::new(RemoteSink::new(
        Arc::clone(&page) as Arc<dyn RemoteAudioDestination>,
        RemoteDestinationId::new(DESTINATION),
    ));
    Page {
        sink,
        page,
        arrivals,
        commands,
    }
}

#[async_trait]
impl RemoteAudioDestination for GatedPage {
    async fn deliver(
        &self,
        _destination: &RemoteDestinationId,
        _clip: RemoteClip,
    ) -> Result<RemoteDelivery, AudioError> {
        let clip = format!("clip-{}", self.delivered.fetch_add(1, Ordering::SeqCst));
        let gate = self.gates.lock().unwrap().pop_front().flatten();
        self.arrivals.send(clip.clone()).unwrap();
        if let Some(gate) = gate {
            gate.await.unwrap();
        }
        Ok(RemoteDelivery {
            clip_id: RemoteClipId::new(clip),
            live_players: 1,
        })
    }

    async fn control(
        &self,
        _destination: &RemoteDestinationId,
        clip_id: &RemoteClipId,
        command: RemoteCommand,
    ) -> Result<(), AudioError> {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self.commands.send((clip_id.expose().to_owned(), command));
        Ok(())
    }

    async fn verdict(&self, clip_id: &RemoteClipId) -> Result<RemoteVerdict, AudioError> {
        if clip_id.expose() == "clip-0" {
            return std::future::pending().await;
        }
        self.settle.notified().await;
        Ok(RemoteVerdict::Played)
    }
}

async fn next_command(
    commands: &mut mpsc::UnboundedReceiver<(String, RemoteCommand)>,
) -> Option<(String, RemoteCommand)> {
    tokio::time::timeout(COMMAND_WAIT, commands.recv())
        .await
        .unwrap()
}

#[derive(Clone, Copy)]
enum StopMidStart {
    Skip,
    CancelActive,
    Clear,
    PlayNowQueued,
}

impl StopMidStart {
    fn command(self, active: RequestId, queued: RequestId) -> SpeakCommand {
        match self {
            Self::Skip => SpeakCommand::Skip,
            Self::CancelActive => SpeakCommand::Cancel(active),
            Self::Clear => SpeakCommand::Clear,
            Self::PlayNowQueued => SpeakCommand::PlayNow(queued),
        }
    }
}

async fn pause_while_start_is_gated() -> (Page, SpeakQueueHandle, SpeakEventStream) {
    let (open_gate, gate) = oneshot::channel();
    let mut page = page_with(vec![Some(gate)]);
    let (handle, mut stream) = spawn_queue(Arc::clone(&page.sink));

    handle
        .send(SpeakCommand::Enqueue(request("viewer", "paused mid start")))
        .await
        .unwrap();
    page.arrivals.recv().await.unwrap();
    handle.send(SpeakCommand::Pause).await.unwrap();
    wait_for(&mut stream, |event| matches!(event, SpeakEvent::Paused)).await;
    open_gate.send(()).unwrap();
    (page, handle, stream)
}

async fn skip_start_that_lands_during_next_clip()
-> (Page, SpeakQueueHandle, SpeakEventStream, RequestId) {
    let (open_gate, gate) = oneshot::channel();
    let mut page = page_with(vec![Some(gate), None]);
    let (handle, mut stream) = spawn_queue(Arc::clone(&page.sink));
    let next = request("viewer", "keeps playing");
    let next_id = next.request_id.clone();

    handle
        .send(SpeakCommand::Enqueue(request("troll", "skipped mid start")))
        .await
        .unwrap();
    page.arrivals.recv().await.unwrap();
    handle.send(SpeakCommand::Enqueue(next)).await.unwrap();
    handle.send(SpeakCommand::Skip).await.unwrap();
    assert_eq!(page.arrivals.recv().await.as_deref(), Some("clip-1"));
    wait_for(
        &mut stream,
        |event| matches!(event, SpeakEvent::Progress { request_id, .. } if *request_id == next_id),
    )
    .await;

    open_gate.send(()).unwrap();
    (page, handle, stream, next_id)
}

mod remote_start {
    use super::*;

    #[rstest]
    #[case::skip(StopMidStart::Skip)]
    #[case::cancel_active(StopMidStart::CancelActive)]
    #[case::clear(StopMidStart::Clear)]
    #[case::play_now_queued(StopMidStart::PlayNowQueued)]
    #[tokio::test(start_paused = true)]
    async fn stop_mid_start_stops_clip_on_page_once(#[case] stop: StopMidStart) {
        let (open_gate, gate) = oneshot::channel();
        let mut page = page_with(vec![Some(gate)]);
        let (handle, mut stream) = spawn_queue(Arc::clone(&page.sink));
        let active = request("troll", "a clip caught while it starts");
        let active_id = active.request_id.clone();
        let queued = request("viewer", "waiting behind it");
        let queued_id = queued.request_id.clone();

        handle.send(SpeakCommand::Enqueue(active)).await.unwrap();
        assert_eq!(page.arrivals.recv().await.as_deref(), Some("clip-0"));
        handle.send(SpeakCommand::Enqueue(queued)).await.unwrap();
        handle
            .send(stop.command(active_id.clone(), queued_id))
            .await
            .unwrap();
        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Skipped { request_id, .. } if *request_id == active_id),
        )
        .await;
        open_gate.send(()).unwrap();

        assert_eq!(
            next_command(&mut page.commands).await,
            Some(("clip-0".to_owned(), RemoteCommand::Stop))
        );
        let second_stop = tokio::time::timeout(PAST_ONE_CONTROL_POLL, page.commands.recv()).await;
        assert!(
            second_stop.is_err(),
            "the page must get one command, got {second_stop:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn pause_during_start_pauses_clip_once_it_lands() {
        let (mut page, _handle, _stream) = pause_while_start_is_gated().await;

        assert_eq!(
            next_command(&mut page.commands).await,
            Some(("clip-0".to_owned(), RemoteCommand::Pause))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn resume_after_pause_during_start_resumes_clip() {
        let (mut page, handle, _stream) = pause_while_start_is_gated().await;
        next_command(&mut page.commands).await;

        handle.send(SpeakCommand::Resume).await.unwrap();

        assert_eq!(
            next_command(&mut page.commands).await,
            Some(("clip-0".to_owned(), RemoteCommand::Resume))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn pause_undone_during_start_leaves_clip_playing() {
        let (open_gate, gate) = oneshot::channel();
        let mut page = page_with(vec![Some(gate)]);
        let (handle, mut stream) = spawn_queue(Arc::clone(&page.sink));

        handle
            .send(SpeakCommand::Enqueue(request(
                "viewer",
                "paused then resumed",
            )))
            .await
            .unwrap();
        page.arrivals.recv().await.unwrap();
        handle.send(SpeakCommand::Pause).await.unwrap();
        handle.send(SpeakCommand::Resume).await.unwrap();
        wait_for(&mut stream, |event| matches!(event, SpeakEvent::Resumed)).await;
        open_gate.send(()).unwrap();
        wait_for(&mut stream, |event| {
            matches!(event, SpeakEvent::Progress { .. })
        })
        .await;
        handle.send(SpeakCommand::Skip).await.unwrap();

        assert_eq!(
            next_command(&mut page.commands).await,
            Some(("clip-0".to_owned(), RemoteCommand::Stop)),
            "a stop must be the only command the page sees"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn skipped_start_landing_late_stops_skipped_clip() {
        let (mut page, _handle, _stream, _next_id) = skip_start_that_lands_during_next_clip().await;

        assert_eq!(
            next_command(&mut page.commands).await,
            Some(("clip-0".to_owned(), RemoteCommand::Stop))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn skipped_start_landing_late_leaves_next_clip_uncommanded() {
        let (mut page, _handle, mut stream, next_id) =
            skip_start_that_lands_during_next_clip().await;
        next_command(&mut page.commands).await;

        page.page.settle.notify_one();
        wait_for(
            &mut stream,
            |event| matches!(event, SpeakEvent::Finished { request_id } if *request_id == next_id),
        )
        .await;

        let stray = page.commands.try_recv();
        assert!(
            stray.is_err(),
            "the playing clip must get no command, got {stray:?}"
        );
    }
}
