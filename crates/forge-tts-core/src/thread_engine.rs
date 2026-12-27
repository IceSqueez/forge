use std::sync::mpsc as blocking_mpsc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use forge_speech_types::{EngineId, PcmBuffer, TtsVoice};
use tokio::sync::{mpsc, oneshot};

use crate::{SynthesisRequest, TtsEngine, TtsError};

pub const ABANDON_POLL_INTERVAL: Duration = Duration::from_millis(100);

const QUEUED_REQUEST_LIMIT: usize = 16;
const THREAD_STOPPED_DETAIL: &str = "engine worker thread stopped";

type SynthesisOutcome = Result<PcmBuffer, TtsError>;

#[derive(Debug, Clone)]
pub struct ThreadEngineSpec {
    pub engine_id: EngineId,
    pub thread_name: &'static str,
    pub synthesis_budget: Duration,
}

pub struct AbandonWatch<'a> {
    deadline: Option<Instant>,
    requester_left: &'a dyn Fn() -> bool,
}

impl AbandonWatch<'_> {
    pub fn is_abandoned(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
            || (self.requester_left)()
    }
}

struct QueuedSynthesis {
    request: SynthesisRequest,
    deadline: Option<Instant>,
    reply: oneshot::Sender<Option<SynthesisOutcome>>,
}

pub struct ThreadEngine {
    id: EngineId,
    synthesis_budget: Duration,
    voice_catalog: Vec<TtsVoice>,
    queued: mpsc::Sender<QueuedSynthesis>,
}

impl ThreadEngine {
    pub fn spawn<State, Open, Synthesize>(
        spec: ThreadEngineSpec,
        open: Open,
        mut synthesize: Synthesize,
    ) -> Result<Self, TtsError>
    where
        State: 'static,
        Open: FnOnce() -> Result<(State, Vec<TtsVoice>), TtsError> + Send + 'static,
        Synthesize: FnMut(&mut State, SynthesisRequest, &AbandonWatch<'_>) -> SynthesisOutcome
            + Send
            + 'static,
    {
        let ThreadEngineSpec {
            engine_id,
            thread_name,
            synthesis_budget,
        } = spec;
        let (queued, received) = mpsc::channel(QUEUED_REQUEST_LIMIT);
        let (opened_tx, opened_rx) = blocking_mpsc::sync_channel(1);

        std::thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let (catalog, state) = match open() {
                    Ok((state, catalog)) => (Ok(catalog), Some(state)),
                    Err(error) => (Err(error), None),
                };
                if opened_tx.send(catalog).is_ok()
                    && let Some(state) = state
                {
                    serve_queue(state, received, &mut synthesize);
                }
            })?;

        let voice_catalog = opened_rx.recv().map_err(|_| thread_stopped(&engine_id))??;
        Ok(Self {
            id: engine_id,
            synthesis_budget,
            voice_catalog,
            queued,
        })
    }

    async fn run_on_thread(&self, request: SynthesisRequest) -> SynthesisOutcome {
        let budget = self.synthesis_budget;
        let (reply, reply_rx) = oneshot::channel();
        let queued = QueuedSynthesis {
            request,
            deadline: Instant::now().checked_add(budget),
            reply,
        };
        let exchange = async {
            self.queued
                .send(queued)
                .await
                .map_err(|_| thread_stopped(&self.id))?;
            reply_rx.await.map_err(|_| thread_stopped(&self.id))
        };

        tokio::time::timeout(budget, exchange)
            .await
            .map_err(|_| TtsError::timeout_after(budget))??
            .unwrap_or_else(|| Err(TtsError::timeout_after(budget)))
    }
}

fn serve_queue<State>(
    mut state: State,
    mut received: mpsc::Receiver<QueuedSynthesis>,
    synthesize: &mut impl FnMut(&mut State, SynthesisRequest, &AbandonWatch<'_>) -> SynthesisOutcome,
) {
    while let Some(queued) = received.blocking_recv() {
        let QueuedSynthesis {
            request,
            deadline,
            reply,
        } = queued;
        let requester_left = || reply.is_closed();
        let watch = AbandonWatch {
            deadline,
            requester_left: &requester_left,
        };
        let outcome = (!watch.is_abandoned()).then(|| synthesize(&mut state, request, &watch));
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the requester may stop waiting for the reply"
        )]
        let _ = reply.send(outcome);
    }
}

fn thread_stopped(id: &EngineId) -> TtsError {
    TtsError::EngineUnavailable {
        id: id.clone(),
        detail: THREAD_STOPPED_DETAIL.into(),
    }
}

#[async_trait]
impl TtsEngine for ThreadEngine {
    fn engine_id(&self) -> &EngineId {
        &self.id
    }

    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        Ok(self.voice_catalog.clone())
    }

    async fn synthesize(&self, request: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        if !self
            .voice_catalog
            .iter()
            .any(|voice| voice.id == request.voice_id)
        {
            return Err(TtsError::InvalidVoice {
                id: request.voice_id,
            });
        }
        self.run_on_thread(request).await
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::Future;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Waker};

    use forge_speech_types::{VoiceGender, VoiceId};
    use rstest::rstest;

    use super::*;

    const WORKER_THREAD: &str = "thread-engine-test";
    const ENGINE: &str = "fake";
    const KNOWN_VOICE: &str = "known";
    const BUSY: &str = "busy";
    const LONG_BUDGET: Duration = Duration::from_secs(3600);
    const SHORT_BUDGET: Duration = Duration::from_millis(20);
    const HANG_GUARD: Duration = Duration::from_secs(120);
    const GATE_STOPS: usize = 2;

    fn engine_id() -> EngineId {
        EngineId(ENGINE.into())
    }

    fn spec(synthesis_budget: Duration) -> ThreadEngineSpec {
        ThreadEngineSpec {
            engine_id: engine_id(),
            thread_name: WORKER_THREAD,
            synthesis_budget,
        }
    }

    fn voice(id: &str) -> TtsVoice {
        TtsVoice {
            id: VoiceId(id.into()),
            name: id.into(),
            locale: "en-US".into(),
            gender: VoiceGender::Neutral,
            engine_id: engine_id(),
            is_neural: false,
            sample_rate_hint: 22_050,
        }
    }

    fn pcm_of_len(len: usize) -> PcmBuffer {
        PcmBuffer::new(vec![0; len], 22_050, 1)
    }

    fn plain(text: &str) -> SynthesisRequest {
        SynthesisRequest::new(text.into(), VoiceId(KNOWN_VOICE.into()), 0.0, 1.0)
    }

    fn current_thread_name() -> String {
        std::thread::current().name().unwrap_or_default().to_owned()
    }

    fn budget_ms(budget: Duration) -> u64 {
        u64::try_from(budget.as_millis()).expect("test budgets fit in u64")
    }

    async fn guarded<F: Future>(future: F) -> F::Output {
        tokio::time::timeout(HANG_GUARD, future)
            .await
            .expect("the engine answered instead of hanging")
    }

    fn poll_once<F: Future + Unpin>(future: &mut F) -> bool {
        let mut context = Context::from_waker(Waker::noop());
        std::pin::Pin::new(future).poll(&mut context).is_pending()
    }

    struct GatedState {
        released: Option<oneshot::Sender<String>>,
    }

    impl Drop for GatedState {
        fn drop(&mut self) {
            if let Some(released) = self.released.take() {
                released.send(current_thread_name()).ok();
            }
        }
    }

    struct GatedWorker {
        entered: mpsc::UnboundedReceiver<String>,
        permits: blocking_mpsc::Sender<()>,
        abandoned_seen: mpsc::UnboundedReceiver<bool>,
        served: Arc<Mutex<Vec<String>>>,
        released: oneshot::Receiver<String>,
    }

    fn spawn_gated(budget: Duration) -> (ThreadEngine, GatedWorker) {
        let (entered_tx, entered) = mpsc::unbounded_channel();
        let (permits, gate) = blocking_mpsc::channel::<()>();
        let (abandoned_tx, abandoned_seen) = mpsc::unbounded_channel();
        let (released_tx, released) = oneshot::channel();
        let served = Arc::new(Mutex::new(Vec::new()));
        let served_by_worker = Arc::clone(&served);

        let engine = ThreadEngine::spawn(
            spec(budget),
            move || {
                let state = GatedState {
                    released: Some(released_tx),
                };
                Ok((state, vec![voice(KNOWN_VOICE)]))
            },
            move |_state, request, watch| {
                let text = request.text;
                served_by_worker
                    .lock()
                    .expect("served log")
                    .push(text.clone());
                entered_tx.send(text.clone()).ok();
                for _ in 0..GATE_STOPS {
                    gate.recv().ok();
                    abandoned_tx.send(watch.is_abandoned()).ok();
                }
                Ok(pcm_of_len(text.len()))
            },
        )
        .expect("the worker opens");

        (
            engine,
            GatedWorker {
                entered,
                permits,
                abandoned_seen,
                served,
                released,
            },
        )
    }

    async fn engine_with_busy_worker() -> (ThreadEngine, GatedWorker, Duration) {
        let mut budget = SHORT_BUDGET;
        loop {
            let (engine, mut worker) = spawn_gated(budget);
            let mut busy = engine.synthesize(plain(BUSY));
            let worker_entered = tokio::select! {
                biased;
                entered = worker.entered.recv() => entered.is_some(),
                _ = &mut busy => false,
            };
            drop(busy);
            if worker_entered {
                return (engine, worker, budget);
            }
            budget *= 2;
        }
    }

    async fn served_after_worker_exit(engine: ThreadEngine, worker: GatedWorker) -> Vec<String> {
        let GatedWorker {
            permits,
            served,
            released,
            ..
        } = worker;
        drop(permits);
        drop(engine);
        guarded(released).await.expect("state released");
        served.lock().expect("served log").clone()
    }

    struct AbortedCaller {
        engine: Arc<ThreadEngine>,
        worker: GatedWorker,
        abandoned_before_abort: Option<bool>,
        abandoned_after_abort: Option<bool>,
    }

    async fn abort_running_caller() -> AbortedCaller {
        let (engine, mut worker) = spawn_gated(LONG_BUDGET);
        let engine = Arc::new(engine);
        let caller = tokio::spawn({
            let engine = Arc::clone(&engine);
            async move { engine.synthesize(plain("aborted")).await }
        });
        guarded(worker.entered.recv())
            .await
            .expect("worker entered");
        worker.permits.send(()).expect("worker at the gate");
        let abandoned_before_abort = guarded(worker.abandoned_seen.recv()).await;

        caller.abort();
        assert!(guarded(caller).await.expect_err("aborted").is_cancelled());
        worker.permits.send(()).expect("worker at the gate");
        let abandoned_after_abort = guarded(worker.abandoned_seen.recv()).await;
        AbortedCaller {
            engine,
            worker,
            abandoned_before_abort,
            abandoned_after_abort,
        }
    }

    fn queued_outcome(deadline: Option<Instant>) -> (usize, Option<SynthesisOutcome>) {
        let (queue, received) = mpsc::channel(1);
        let (reply, mut reply_rx) = oneshot::channel();
        queue
            .try_send(QueuedSynthesis {
                request: plain("queued"),
                deadline,
                reply,
            })
            .expect("room in the queue");
        drop(queue);
        let mut synthesized = 0;

        serve_queue((), received, &mut |_state, _request, _watch| {
            synthesized += 1;
            Ok(pcm_of_len(1))
        });

        let answered = reply_rx.try_recv().expect("the worker replied");
        (synthesized, answered)
    }

    mod spawn {
        use super::*;

        #[tokio::test]
        async fn shares_non_send_state_between_open_and_synthesize_on_named_thread() {
            let threads = Arc::new(Mutex::new(Vec::new()));
            let threads_at_open = Arc::clone(&threads);
            let threads_at_synthesis = Arc::clone(&threads);
            let engine = ThreadEngine::spawn(
                spec(LONG_BUDGET),
                move || {
                    threads_at_open
                        .lock()
                        .expect("thread log")
                        .push(current_thread_name());
                    Ok((Rc::new(Cell::new(0_usize)), vec![voice(KNOWN_VOICE)]))
                },
                move |calls: &mut Rc<Cell<usize>>, _request, _watch| {
                    threads_at_synthesis
                        .lock()
                        .expect("thread log")
                        .push(current_thread_name());
                    calls.set(calls.get() + 1);
                    Ok(pcm_of_len(calls.get()))
                },
            )
            .expect("the worker opens");

            let first = guarded(engine.synthesize(plain("one"))).await.expect("pcm");
            let second = guarded(engine.synthesize(plain("two"))).await.expect("pcm");

            assert_eq!((first.samples.len(), second.samples.len()), (1, 2));
            assert_eq!(*threads.lock().expect("thread log"), [WORKER_THREAD; 3]);
        }

        #[test]
        fn propagates_error_from_open() {
            let spawned = ThreadEngine::spawn(
                spec(LONG_BUDGET),
                || -> Result<((), Vec<TtsVoice>), TtsError> {
                    Err(TtsError::AuthFailed {
                        reason: "no licence".into(),
                    })
                },
                |_state, _request, _watch| Ok(pcm_of_len(0)),
            );

            assert!(
                matches!(&spawned, Err(TtsError::AuthFailed { reason }) if reason == "no licence"),
                "expected the error from open"
            );
        }

        #[test]
        fn reports_engine_unavailable_when_open_panics() {
            let spawned = ThreadEngine::spawn(
                spec(LONG_BUDGET),
                || -> Result<((), Vec<TtsVoice>), TtsError> { panic!("voice list crashed") },
                |_state, _request, _watch| Ok(pcm_of_len(0)),
            );

            assert!(
                matches!(&spawned, Err(TtsError::EngineUnavailable { id, .. }) if *id == engine_id()),
                "expected EngineUnavailable for the fake engine"
            );
        }
    }

    mod budget {
        use super::*;

        #[tokio::test]
        async fn overrun_times_out_with_budget_in_ms() {
            let (engine, _worker) = spawn_gated(SHORT_BUDGET);

            let outcome = guarded(engine.synthesize(plain("stuck"))).await;

            assert!(
                matches!(outcome, Err(TtsError::Timeout { ms }) if ms == budget_ms(SHORT_BUDGET)),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn zero_budget_times_out_without_reaching_synthesize() {
            let (engine, worker) = spawn_gated(Duration::ZERO);

            let outcome = guarded(engine.synthesize(plain("late"))).await;

            assert!(
                matches!(outcome, Err(TtsError::Timeout { ms: 0 })),
                "{outcome:?}"
            );
            assert!(served_after_worker_exit(engine, worker).await.is_empty());
        }

        #[tokio::test]
        async fn budget_past_clock_range_still_serves_request() {
            let (engine, worker) = spawn_gated(Duration::MAX);
            drop(worker.permits);

            let outcome = guarded(engine.synthesize(plain("abc"))).await;

            assert_eq!(outcome.expect("pcm").samples.len(), "abc".len());
        }
    }

    mod abandon_watch {
        use super::*;

        #[derive(Clone, Copy)]
        enum Deadline {
            Unset,
            Live,
            Expired,
        }

        impl Deadline {
            fn instant(self) -> Option<Instant> {
                match self {
                    Self::Unset => None,
                    Self::Live => Instant::now().checked_add(LONG_BUDGET),
                    Self::Expired => Some(Instant::now()),
                }
            }
        }

        #[rstest]
        #[case::no_deadline_requester_waiting(Deadline::Unset, false, false)]
        #[case::live_deadline_requester_waiting(Deadline::Live, false, false)]
        #[case::expired_deadline(Deadline::Expired, false, true)]
        #[case::no_deadline_requester_left(Deadline::Unset, true, true)]
        #[case::live_deadline_requester_left(Deadline::Live, true, true)]
        fn trips_on_expired_deadline_or_departed_requester(
            #[case] deadline: Deadline,
            #[case] requester_left: bool,
            #[case] abandoned: bool,
        ) {
            let left = || requester_left;
            let watch = AbandonWatch {
                deadline: deadline.instant(),
                requester_left: &left,
            };

            assert_eq!(watch.is_abandoned(), abandoned);
        }
    }

    mod worker_queue {
        use super::*;

        #[test]
        fn synthesizes_live_request() {
            let (synthesized, answered) = queued_outcome(Instant::now().checked_add(LONG_BUDGET));

            assert_eq!((synthesized, answered.is_some()), (1, true));
        }

        #[test]
        fn skips_abandoned_request_without_synthesizing() {
            let (synthesized, answered) = queued_outcome(Some(Instant::now()));

            assert_eq!((synthesized, answered.is_some()), (0, false));
        }

        #[tokio::test]
        async fn dropped_request_never_reaches_synthesize() {
            let (engine, mut worker) = spawn_gated(LONG_BUDGET);
            let mut busy = engine.synthesize(plain(BUSY));
            assert!(poll_once(&mut busy));
            guarded(worker.entered.recv())
                .await
                .expect("worker entered");
            let mut dropped = engine.synthesize(plain("dropped"));
            assert!(poll_once(&mut dropped));

            drop(dropped);
            drop(busy);

            assert_eq!(served_after_worker_exit(engine, worker).await, [BUSY]);
        }

        #[tokio::test]
        async fn request_timed_out_in_queue_never_reaches_synthesize() {
            let (engine, worker, budget) = guarded(engine_with_busy_worker()).await;

            let outcome = guarded(engine.synthesize(plain("expired"))).await;

            assert!(
                matches!(outcome, Err(TtsError::Timeout { ms }) if ms == budget_ms(budget)),
                "{outcome:?}"
            );
            assert_eq!(served_after_worker_exit(engine, worker).await, [BUSY]);
        }

        #[tokio::test]
        async fn serves_requests_past_limit_in_arrival_order_once_room_opens() {
            let (engine, mut worker) = spawn_gated(LONG_BUDGET);
            let texts: Vec<String> = (1..=QUEUED_REQUEST_LIMIT + 2)
                .map(|len| "x".repeat(len))
                .collect();
            let mut callers: Vec<_> = texts
                .iter()
                .map(|text| engine.synthesize(plain(text)))
                .collect();
            let Some((over_limit, within_limit)) = callers.split_last_mut() else {
                panic!("callers were built above");
            };

            assert!(poll_once(&mut within_limit[0]));
            guarded(worker.entered.recv())
                .await
                .expect("worker entered");
            assert!(within_limit[1..].iter_mut().all(poll_once));
            assert_eq!(engine.queued.capacity(), 0);
            assert!(poll_once(over_limit), "the request past the limit waits");
            drop(worker.permits);

            let mut replied_lens = Vec::new();
            for caller in callers {
                replied_lens.push(guarded(caller).await.expect("pcm").samples.len());
            }

            assert_eq!(replied_lens, (1..=texts.len()).collect::<Vec<_>>());
            assert_eq!(*worker.served.lock().expect("served log"), texts);
        }

        #[tokio::test]
        async fn request_stuck_behind_full_queue_times_out_within_budget() {
            let (engine, _worker, budget) = guarded(engine_with_busy_worker()).await;
            let mut queued: Vec<_> = (0..QUEUED_REQUEST_LIMIT)
                .map(|_| engine.synthesize(plain("queued")))
                .collect();
            for caller in &mut queued {
                poll_once(caller);
            }
            assert_eq!(engine.queued.capacity(), 0);

            let outcome = guarded(engine.synthesize(plain("overflow"))).await;

            assert!(
                matches!(outcome, Err(TtsError::Timeout { ms }) if ms == budget_ms(budget)),
                "{outcome:?}"
            );
        }
    }

    mod abort {
        use super::*;

        #[tokio::test]
        async fn aborting_caller_abandons_running_synthesis() {
            let aborted = abort_running_caller().await;

            assert_eq!(
                (
                    aborted.abandoned_before_abort,
                    aborted.abandoned_after_abort
                ),
                (Some(false), Some(true))
            );
        }

        #[tokio::test]
        async fn next_request_succeeds_after_aborted_caller() {
            let AbortedCaller { engine, worker, .. } = abort_running_caller().await;
            drop(worker.permits);

            let next = guarded(engine.synthesize(plain("next"))).await;

            assert_eq!(next.expect("pcm").samples.len(), "next".len());
        }
    }

    mod synthesize_panic {
        use super::*;

        fn crashing_engine() -> ThreadEngine {
            ThreadEngine::spawn(
                spec(LONG_BUDGET),
                || Ok(((), vec![voice(KNOWN_VOICE)])),
                |_state, _request, _watch| -> SynthesisOutcome { panic!("speech driver crashed") },
            )
            .expect("the worker opens")
        }

        fn is_unavailable(outcome: &SynthesisOutcome) -> bool {
            matches!(outcome, Err(TtsError::EngineUnavailable { id, .. }) if *id == engine_id())
        }

        #[tokio::test]
        async fn reports_engine_unavailable_to_crashing_request() {
            let engine = crashing_engine();

            let outcome = guarded(engine.synthesize(plain("crashing"))).await;

            assert!(is_unavailable(&outcome), "{outcome:?}");
        }

        #[tokio::test]
        async fn reports_engine_unavailable_to_every_later_request() {
            let engine = crashing_engine();
            guarded(engine.synthesize(plain("crashing")))
                .await
                .expect_err("the first request crashes the worker");

            let outcome = guarded(engine.synthesize(plain("after the crash"))).await;

            assert!(is_unavailable(&outcome), "{outcome:?}");
        }
    }

    mod drop_engine {
        use super::*;

        #[tokio::test]
        async fn idle_engine_releases_state_on_worker_thread() {
            let (engine, worker) = spawn_gated(LONG_BUDGET);

            drop(engine);
            let released_on = guarded(worker.released).await;

            assert_eq!(released_on.as_deref(), Ok(WORKER_THREAD));
        }

        #[tokio::test]
        async fn mid_synthesis_releases_state_only_after_synthesis_returns() {
            let (engine, mut worker) = spawn_gated(LONG_BUDGET);
            let mut running = engine.synthesize(plain("running"));
            poll_once(&mut running);
            guarded(worker.entered.recv())
                .await
                .expect("worker entered");
            drop(running);
            drop(engine);

            assert!(worker.released.try_recv().is_err());
            drop(worker.permits);
            assert!(guarded(worker.released).await.is_ok());
        }
    }

    mod voice_check {
        use super::*;

        #[tokio::test]
        async fn refuses_unknown_voice_before_reaching_thread() {
            const UNKNOWN_VOICE: &str = "unknown";
            let (engine, worker) = spawn_gated(LONG_BUDGET);
            let request =
                SynthesisRequest::new("hi".into(), VoiceId(UNKNOWN_VOICE.into()), 0.0, 1.0);

            let outcome = guarded(engine.synthesize(request)).await;

            assert!(
                matches!(&outcome, Err(TtsError::InvalidVoice { id }) if id.0 == UNKNOWN_VOICE),
                "{outcome:?}"
            );
            assert!(served_after_worker_exit(engine, worker).await.is_empty());
        }
    }
}
