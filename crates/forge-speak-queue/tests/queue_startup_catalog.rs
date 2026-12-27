#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use forge_speak_queue::{
    EngineRegistration, QueueConfig, RequestId, SpeakCommand, SpeakError, SpeakEvent,
    SpeakEventStream, SpeakQueueHandle,
};
use forge_speech_types::AssignmentStrategy;
use forge_speech_types::PcmBuffer;
use forge_speech_types::{EngineId, TtsVoice};
use forge_tts_core::{SynthesisRequest, TtsEngine, TtsEngineFactory, TtsError, TtsRegistry};
use rstest::rstest;
use tokio::sync::Semaphore;

use crate::common::{
    alias, make_deps, recording_sink, request, request_with_overrides, voice, wait_for,
};

const QUIESCENCE: Duration = Duration::from_secs(10);
const SLOW_CATALOG: Duration = Duration::from_secs(15);
const NEVER_ANSWERING_PATIENCE: Duration = Duration::from_secs(300);
const ENGINE_CATALOG_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
enum Listing {
    Ready,
    GatedOnce(Arc<Semaphore>),
    GatedAfterFirst(Arc<Semaphore>),
    Calls(Arc<[Listing]>),
    Empty,
    Slow(Duration),
    Never,
    Fails,
    Panics,
    CreateFails,
}

struct ScriptedEngine {
    id: EngineId,
    listing: Listing,
    listings: Arc<AtomicUsize>,
}

#[async_trait]
impl TtsEngine for ScriptedEngine {
    fn engine_id(&self) -> &EngineId {
        &self.id
    }
    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        let call = self.listings.fetch_add(1, Ordering::SeqCst);
        let step = match &self.listing {
            Listing::Calls(steps) => steps[call.min(steps.len() - 1)].clone(),
            other => other.clone(),
        };
        match &step {
            Listing::GatedOnce(gate) if call == 0 => {
                drop(gate.acquire().await.expect("gate open"));
            }
            Listing::GatedAfterFirst(gate) if call > 0 => {
                drop(gate.acquire().await.expect("gate open"));
            }
            Listing::Slow(wait) => tokio::time::sleep(*wait).await,
            Listing::Never => std::future::pending::<()>().await,
            Listing::Fails => return Err(TtsError::NetworkFailed("catalog down".into())),
            Listing::Panics => panic!("catalog listing panicked"),
            Listing::Empty => return Ok(Vec::new()),
            _ => {}
        }
        let edition = match &self.listing {
            Listing::GatedOnce(_) | Listing::GatedAfterFirst(_) | Listing::Calls(_) => call + 1,
            _ => 1,
        };
        Ok(vec![voice(&format!("{}-{edition}", self.id.0), &self.id.0)])
    }
    async fn synthesize(&self, _req: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        Ok(PcmBuffer::new(vec![0i16; 8], 22_050, 1))
    }
}

struct ScriptedFactory {
    id: EngineId,
    listing: Listing,
    listings: Arc<AtomicUsize>,
}

impl TtsEngineFactory for ScriptedFactory {
    fn engine_id(&self) -> EngineId {
        self.id.clone()
    }

    fn class(&self) -> forge_tts_core::EngineClass {
        forge_tts_core::EngineClass::Local
    }

    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
        if matches!(self.listing, Listing::CreateFails) {
            return Err(TtsError::EngineUnavailable {
                id: self.id.clone(),
                detail: "not installed".into(),
            });
        }
        Ok(Box::new(ScriptedEngine {
            id: self.id.clone(),
            listing: self.listing.clone(),
            listings: Arc::clone(&self.listings),
        }))
    }
}

struct Started {
    started_at: tokio::time::Instant,
    handle: SpeakQueueHandle,
    stream: SpeakEventStream,
    plays: Arc<std::sync::Mutex<usize>>,
    listings: Vec<Arc<AtomicUsize>>,
}

fn start(engines: &[(&str, Listing)]) -> Started {
    start_with(engines, vec![])
}

fn start_with(
    engines: &[(&str, Listing)],
    aliases: Vec<forge_speech_types::VoiceAlias>,
) -> Started {
    let mut registry = TtsRegistry::new();
    let mut listings = Vec::new();
    for (id, listing) in engines {
        let counter = Arc::new(AtomicUsize::new(0));
        listings.push(Arc::clone(&counter));
        registry.register(Arc::new(ScriptedFactory {
            id: EngineId((*id).into()),
            listing: listing.clone(),
            listings: counter,
        }));
    }
    let (sink, plays) = recording_sink();
    let deps = make_deps(
        registry,
        sink,
        AssignmentStrategy::DeterministicByName,
        aliases,
    );
    let (handle, stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);
    Started {
        started_at: tokio::time::Instant::now(),
        handle,
        stream,
        plays,
        listings,
    }
}

fn gate() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(0))
}

fn finished(id: &RequestId) -> impl Fn(&SpeakEvent) -> bool + '_ {
    move |e| matches!(e, SpeakEvent::Finished { request_id } if request_id == id)
}

fn voice_ids(handle: &SpeakQueueHandle) -> Vec<String> {
    handle
        .available_voices()
        .iter()
        .map(|v| v.id.0.clone())
        .collect()
}

async fn round_trip(q: &mut Started) -> Vec<SpeakEvent> {
    q.handle.send(SpeakCommand::Pause).await.unwrap();
    q.handle.send(SpeakCommand::Resume).await.unwrap();
    let mut seen = Vec::new();
    loop {
        let event = q.stream.recv().await.unwrap();
        let resumed = matches!(event, SpeakEvent::Resumed);
        seen.push(event);
        if resumed {
            return seen;
        }
    }
}

fn starts_anything(events: &[SpeakEvent]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            SpeakEvent::Started { .. } | SpeakEvent::Failed { .. } | SpeakEvent::Skipped { .. }
        )
    })
}

async fn first_terminal(
    stream: &mut SpeakEventStream,
    id: &RequestId,
    within: Duration,
) -> Option<SpeakEvent> {
    tokio::time::timeout(within, async {
        loop {
            match stream.recv().await.unwrap() {
                e @ (SpeakEvent::Finished { .. }
                | SpeakEvent::Failed { .. }
                | SpeakEvent::Skipped { .. })
                    if terminal_id(&e) == Some(id) =>
                {
                    return e;
                }
                _ => {}
            }
        }
    })
    .await
    .ok()
}

fn terminal_id(event: &SpeakEvent) -> Option<&RequestId> {
    match event {
        SpeakEvent::Finished { request_id }
        | SpeakEvent::Failed { request_id, .. }
        | SpeakEvent::Skipped { request_id, .. } => Some(request_id),
        _ => None,
    }
}

fn calls(steps: &[Listing]) -> Listing {
    Listing::Calls(steps.to_vec().into())
}

async fn register(q: &Started, id: &str, listing: Listing) {
    q.handle
        .send(SpeakCommand::RegisterEngine(EngineRegistration(Arc::new(
            ScriptedFactory {
                id: EngineId(id.into()),
                listing,
                listings: Arc::new(AtomicUsize::new(0)),
            },
        ))))
        .await
        .unwrap();
}

async fn settled_after(
    q: &mut Started,
    req: forge_speak_queue::SpeakRequest,
) -> (Duration, SpeakEvent) {
    let id = req.request_id.clone();
    let asked_at = tokio::time::Instant::now();
    q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    let outcome = first_terminal(&mut q.stream, &id, NEVER_ANSWERING_PATIENCE)
        .await
        .expect("request never settled");
    (asked_at.elapsed(), outcome)
}

async fn served_after(q: &mut Started, req: forge_speak_queue::SpeakRequest) -> Duration {
    let (waited, outcome) = settled_after(q, req).await;
    assert!(
        matches!(outcome, SpeakEvent::Finished { .. }),
        "{outcome:?}"
    );
    waited
}

const OVERLAP_ROUNDS: usize = 16;

async fn refresh_overlapping_the_startup_listing() -> (bool, Result<(), SpeakError>) {
    let startup_gate = gate();
    let refresh_gate = gate();
    let q = start(&[(
        "gamma",
        Listing::Calls(Arc::from([
            Listing::GatedOnce(Arc::clone(&startup_gate)),
            Listing::GatedAfterFirst(Arc::clone(&refresh_gate)),
        ])),
    )]);
    tokio::time::sleep(QUIESCENCE).await;
    let handle = q.handle.clone();

    startup_gate.add_permits(1);
    let refresh = tokio::spawn(async move { handle.refresh_voice_catalog().await });
    tokio::time::sleep(QUIESCENCE).await;
    let returned_on_the_startup_answer = refresh.is_finished();

    refresh_gate.add_permits(1);
    let result = tokio::time::timeout(QUIESCENCE, refresh)
        .await
        .expect("the refresh never returned")
        .unwrap();
    (returned_on_the_startup_answer, result)
}

#[derive(Clone, Copy)]
enum Control {
    Pause,
    Resume,
    Clear,
}

impl Control {
    fn command(self) -> SpeakCommand {
        match self {
            Self::Pause => SpeakCommand::Pause,
            Self::Resume => SpeakCommand::Resume,
            Self::Clear => SpeakCommand::Clear,
        }
    }

    fn acknowledged_by(self, event: &SpeakEvent) -> bool {
        match self {
            Self::Pause => matches!(event, SpeakEvent::Paused),
            Self::Resume => matches!(event, SpeakEvent::Resumed),
            Self::Clear => matches!(event, SpeakEvent::Cleared),
        }
    }
}

#[derive(Clone, Copy)]
enum StaleTrigger {
    DisableOtherEngine,
    RefreshCatalog,
}

impl StaleTrigger {
    fn command(self) -> SpeakCommand {
        match self {
            Self::DisableOtherEngine => {
                SpeakCommand::SetEngineEnabled(EngineId("beta".into()), false)
            }
            Self::RefreshCatalog => SpeakCommand::RefreshVoiceCatalog,
        }
    }
}

#[derive(Clone, Copy)]
enum Rebuild {
    Refresh,
    ReEnable,
    NewEngine,
}

impl Rebuild {
    async fn apply(self, q: &Started) {
        match self {
            Self::Refresh => {
                q.handle
                    .send(SpeakCommand::RefreshVoiceCatalog)
                    .await
                    .unwrap();
            }
            Self::ReEnable => {
                for enabled in [false, true] {
                    q.handle
                        .send(SpeakCommand::SetEngineEnabled(
                            EngineId("cloud".into()),
                            enabled,
                        ))
                        .await
                        .unwrap();
                }
            }
            Self::NewEngine => {
                register(q, "zeta", Listing::Never).await;
                q.handle
                    .send(SpeakCommand::RefreshVoiceCatalog)
                    .await
                    .unwrap();
            }
        }
    }
}

fn blocked_alias() -> forge_speech_types::VoiceAlias {
    let mut blocked = alias("viewer", "alpha", "alpha-1");
    blocked.state = forge_speech_types::AliasState::Blocked;
    blocked
}

fn start_beta_and_relisting_gamma() -> (Started, Arc<Semaphore>) {
    let gate = gate();
    let q = start(&[
        ("beta", Listing::Ready),
        ("gamma", Listing::GatedAfterFirst(Arc::clone(&gate))),
    ]);
    (q, gate)
}

async fn enqueue_before_catalog() -> (Started, Arc<Semaphore>, RequestId) {
    let gate = gate();
    let q = start(&[("alpha", Listing::GatedOnce(Arc::clone(&gate)))]);
    let req = request("viewer", "hello");
    let id = req.request_id.clone();
    q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    (q, gate, id)
}

fn roster(handle: &SpeakQueueHandle) -> Vec<String> {
    handle
        .engine_roster()
        .into_iter()
        .map(|engine| engine.id.0)
        .collect()
}

mod first_catalog_building {
    use super::*;

    #[rstest]
    #[case::pause(Control::Pause)]
    #[case::resume(Control::Resume)]
    #[case::clear(Control::Clear)]
    #[tokio::test]
    async fn control_command_takes_effect(#[case] control: Control) {
        let mut q = start(&[("alpha", Listing::GatedOnce(gate()))]);

        q.handle.send(control.command()).await.unwrap();

        wait_for(&mut q.stream, |e| control.acknowledged_by(e)).await;
    }

    #[tokio::test]
    async fn volume_change_applies() {
        let mut q = start(&[("alpha", Listing::GatedOnce(gate()))]);

        q.handle.send(SpeakCommand::SetVolume(0.25)).await.unwrap();
        round_trip(&mut q).await;

        assert!((q.handle.master_volume() - 0.25).abs() < f32::EPSILON);
    }

    #[tokio::test]
    async fn early_enqueue_is_held() {
        let (mut q, _gate, _id) = enqueue_before_catalog().await;

        let before = round_trip(&mut q).await;

        assert!(
            !starts_anything(&before) && *q.plays.lock().unwrap() == 0,
            "dequeued before the catalog: {before:?}"
        );
    }

    #[tokio::test]
    async fn early_enqueue_plays_once_catalog_settles() {
        let (mut q, gate, id) = enqueue_before_catalog().await;
        round_trip(&mut q).await;

        gate.add_permits(1);
        wait_for(&mut q.stream, finished(&id)).await;

        assert_eq!(*q.plays.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn skip_leaves_waiting_request_queued() {
        let (mut q, gate, id) = enqueue_before_catalog().await;

        q.handle.send(SpeakCommand::Skip).await.unwrap();
        round_trip(&mut q).await;
        assert_eq!(q.handle.queue_depth(), 1);

        gate.add_permits(1);
        wait_for(&mut q.stream, finished(&id)).await;
    }

    #[tokio::test]
    async fn clear_drops_waiting_requests() {
        let gate = gate();
        let mut q = start(&[("alpha", Listing::GatedOnce(Arc::clone(&gate)))]);
        for text in ["one", "two"] {
            q.handle
                .send(SpeakCommand::Enqueue(request("viewer", text)))
                .await
                .unwrap();
        }
        q.handle.send(SpeakCommand::Clear).await.unwrap();
        wait_for(&mut q.stream, |e| matches!(e, SpeakEvent::Cleared)).await;
        gate.add_permits(1);

        let later = request("viewer", "after");
        let later_id = later.request_id.clone();
        q.handle.send(SpeakCommand::Enqueue(later)).await.unwrap();
        let mut seen = Vec::new();
        loop {
            let event = q.stream.recv().await.unwrap();
            let done = finished(&later_id)(&event);
            seen.push(event);
            if done {
                break;
            }
        }
        let started: Vec<&RequestId> = seen
            .iter()
            .filter_map(|e| match e {
                SpeakEvent::Started { request_id, .. } => Some(request_id),
                _ => None,
            })
            .collect();
        assert!(started.iter().all(|id| **id == later_id), "{seen:?}");
    }

    #[rstest]
    #[case::create_fails(Listing::CreateFails)]
    #[case::listing_fails(Listing::Fails)]
    #[case::listing_panics(Listing::Panics)]
    #[tokio::test]
    async fn failing_engine_still_lets_catalog_complete(#[case] failing: Listing) {
        let mut q = start(&[("alpha", Listing::Ready), ("broken", failing)]);
        let req = request("viewer", "hello");
        let id = req.request_id.clone();

        q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
        wait_for(&mut q.stream, finished(&id)).await;

        assert_eq!(voice_ids(&q.handle), vec!["alpha-1".to_owned()]);
    }

    #[tokio::test]
    async fn empty_catalog_settles_early_request_instead_of_holding_it() {
        let mut q = start(&[("broken", Listing::Fails)]);
        let req = request("viewer", "hello");
        let id = req.request_id.clone();

        q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
        let outcome = first_terminal(&mut q.stream, &id, Duration::from_secs(30)).await;

        assert!(
            matches!(
                outcome,
                Some(SpeakEvent::Skipped { .. } | SpeakEvent::Failed { .. })
            ),
            "{outcome:?}"
        );
    }

    #[rstest]
    #[case::before_slow_engines(Duration::from_millis(500), vec!["beta-1"])]
    #[case::after_one_second_engine(Duration::from_secs(2), vec!["beta-1", "gamma-1"])]
    #[case::after_every_engine(QUIESCENCE, vec!["alpha-1", "beta-1", "gamma-1"])]
    #[tokio::test(start_paused = true)]
    async fn publishes_each_settled_engine_at_once_in_engine_id_order(
        #[case] at: Duration,
        #[case] expected: Vec<&str>,
    ) {
        let q = start(&[
            ("alpha", Listing::Slow(Duration::from_secs(3))),
            ("beta", Listing::Ready),
            ("gamma", Listing::Slow(Duration::from_secs(1))),
        ]);

        tokio::time::sleep_until(q.started_at + at).await;

        assert_eq!(voice_ids(&q.handle), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_head_request_keeps_override_behind_it_in_order() {
        let mut q = start(&[
            ("alpha", Listing::Ready),
            ("cloud", Listing::Slow(SLOW_CATALOG)),
        ]);
        let head = request("first", "waits for every catalog");
        let behind = request_with_overrides("second", Some("alpha"), Some("alpha-1"));
        let order = [head.request_id.clone(), behind.request_id.clone()];
        for req in [head, behind] {
            q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
        }

        let mut finished_order = Vec::new();
        while finished_order.len() < order.len() {
            if let SpeakEvent::Finished { request_id } = q.stream.recv().await.unwrap() {
                finished_order.push((request_id, q.started_at.elapsed()));
            }
        }

        assert_eq!(
            finished_order,
            vec![
                (order[0].clone(), SLOW_CATALOG),
                (order[1].clone(), SLOW_CATALOG)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn disabling_slow_engine_releases_waiting_requests() {
        let mut q = start(&[("alpha", Listing::Ready), ("cloud", Listing::Never)]);
        let req = request("viewer", "hi");
        let id = req.request_id.clone();
        q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
        q.handle
            .send(SpeakCommand::SetEngineEnabled(
                EngineId("cloud".into()),
                false,
            ))
            .await
            .unwrap();
        let outcome = first_terminal(&mut q.stream, &id, Duration::from_secs(1)).await;
        assert!(
            matches!(outcome, Some(SpeakEvent::Finished { .. })),
            "{outcome:?}"
        );
    }

    #[rstest]
    #[case::override_on_settled_engine(
        request_with_overrides("viewer", Some("alpha"), Some("alpha-1")),
        vec![],
        Duration::ZERO
    )]
    #[case::alias_on_settled_engine(
        request("viewer", "hi"),
        vec![alias("viewer", "alpha", "alpha-1")],
        Duration::ZERO
    )]
    #[case::alias_on_slow_engine(
        request("viewer", "hi"),
        vec![alias("viewer", "cloud", "cloud-1")],
        SLOW_CATALOG
    )]
    #[case::override_on_slow_engine(
        request_with_overrides("viewer", Some("cloud"), Some("cloud-1")),
        vec![],
        SLOW_CATALOG
    )]
    #[case::alias_for_another_viewer(
        request("viewer", "hi"),
        vec![alias("someone", "alpha", "alpha-1")],
        SLOW_CATALOG
    )]
    #[case::blocked_alias(request("viewer", "hi"), vec![blocked_alias()], SLOW_CATALOG)]
    #[case::no_alias(request("viewer", "hi"), vec![], SLOW_CATALOG)]
    #[tokio::test(start_paused = true)]
    async fn serves_request_once_its_engine_settles(
        #[case] req: forge_speak_queue::SpeakRequest,
        #[case] aliases: Vec<forge_speech_types::VoiceAlias>,
        #[case] expected_wait: Duration,
    ) {
        let mut q = start_with(
            &[
                ("alpha", Listing::Ready),
                ("cloud", Listing::Slow(SLOW_CATALOG)),
            ],
            aliases,
        );

        let (waited, _) = settled_after(&mut q, req).await;

        assert_eq!(waited, expected_wait);
    }
}

mod never_answering_engine {
    use super::*;

    async fn enqueue_and_settle() -> Started {
        let mut q = start(&[("alpha", Listing::Ready), ("cloud", Listing::Never)]);
        let req = request("viewer", "hello");
        let id = req.request_id.clone();
        q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
        let outcome = first_terminal(&mut q.stream, &id, NEVER_ANSWERING_PATIENCE).await;
        assert!(
            matches!(outcome, Some(SpeakEvent::Finished { .. })),
            "{outcome:?}"
        );
        q
    }

    #[tokio::test(start_paused = true)]
    async fn releases_waiting_request_at_catalog_timeout() {
        let q = enqueue_and_settle().await;

        assert_eq!(q.started_at.elapsed(), ENGINE_CATALOG_TIMEOUT);
    }

    #[tokio::test(start_paused = true)]
    async fn settles_with_no_voices() {
        let q = enqueue_and_settle().await;

        assert_eq!(voice_ids(&q.handle), vec!["alpha-1"]);
    }
}

#[rstest]
#[case::just_inside(ENGINE_CATALOG_TIMEOUT - Duration::from_millis(1), true)]
#[case::just_outside(ENGINE_CATALOG_TIMEOUT + Duration::from_millis(1), false)]
#[tokio::test(start_paused = true)]
async fn listing_is_kept_only_inside_catalog_timeout(
    #[case] listing_takes: Duration,
    #[case] kept: bool,
) {
    let q = start(&[
        ("alpha", Listing::Ready),
        ("cloud", Listing::Slow(listing_takes)),
    ]);

    tokio::time::sleep(ENGINE_CATALOG_TIMEOUT + QUIESCENCE).await;

    assert_eq!(voice_ids(&q.handle).contains(&"cloud-1".to_owned()), kept);
}

mod rebuild {
    use super::*;

    #[rstest]
    #[case::disable_other_engine(StaleTrigger::DisableOtherEngine, vec!["gamma-2"])]
    #[case::refresh_catalog(StaleTrigger::RefreshCatalog, vec!["beta-1", "gamma-2"])]
    #[tokio::test(start_paused = true)]
    async fn drops_listing_from_older_generation(
        #[case] trigger: StaleTrigger,
        #[case] expected: Vec<&str>,
    ) {
        let gate = gate();
        let q = start(&[
            ("beta", Listing::Ready),
            ("gamma", Listing::GatedOnce(Arc::clone(&gate))),
        ]);
        while q.listings[1].load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        q.handle.send(trigger.command()).await.unwrap();
        tokio::time::sleep(QUIESCENCE).await;
        assert_eq!(voice_ids(&q.handle), expected);

        gate.add_permits(1);
        tokio::time::sleep(QUIESCENCE).await;

        assert_eq!(
            voice_ids(&q.handle),
            expected,
            "a stale listing was applied"
        );
    }

    #[rstest]
    #[case::disable_other_engine(StaleTrigger::DisableOtherEngine, vec!["gamma-1"])]
    #[case::refresh_catalog(StaleTrigger::RefreshCatalog, vec!["beta-1", "gamma-1"])]
    #[tokio::test(start_paused = true)]
    async fn keeps_settled_lists_while_relisting(
        #[case] trigger: StaleTrigger,
        #[case] while_listing: Vec<&str>,
    ) {
        let (mut q, _gate) = start_beta_and_relisting_gamma();
        tokio::time::sleep(QUIESCENCE).await;
        assert_eq!(voice_ids(&q.handle), vec!["beta-1", "gamma-1"]);

        q.handle.send(trigger.command()).await.unwrap();
        round_trip(&mut q).await;

        assert_eq!(voice_ids(&q.handle), while_listing);
    }

    #[rstest]
    #[case::disable_other_engine(StaleTrigger::DisableOtherEngine, vec!["gamma-2"])]
    #[case::refresh_catalog(StaleTrigger::RefreshCatalog, vec!["beta-1", "gamma-2"])]
    #[tokio::test(start_paused = true)]
    async fn publishes_new_listing_once_it_arrives(
        #[case] trigger: StaleTrigger,
        #[case] after: Vec<&str>,
    ) {
        let (mut q, gate) = start_beta_and_relisting_gamma();
        tokio::time::sleep(QUIESCENCE).await;
        q.handle.send(trigger.command()).await.unwrap();
        round_trip(&mut q).await;

        gate.add_permits(1);
        tokio::time::sleep(QUIESCENCE).await;

        assert_eq!(voice_ids(&q.handle), after);
    }

    #[tokio::test(start_paused = true)]
    async fn request_during_refresh_is_served_from_settled_lists() {
        let (mut q, _gate) = start_beta_and_relisting_gamma();
        tokio::time::sleep(QUIESCENCE).await;
        q.handle
            .send(SpeakCommand::RefreshVoiceCatalog)
            .await
            .unwrap();
        let req = request("viewer", "hello");
        let id = req.request_id.clone();
        q.handle.send(SpeakCommand::Enqueue(req)).await.unwrap();

        let outcome = first_terminal(&mut q.stream, &id, QUIESCENCE).await;

        assert!(
            matches!(outcome, Some(SpeakEvent::Finished { .. })),
            "{outcome:?}"
        );
    }

    #[rstest]
    #[case::refresh(Rebuild::Refresh)]
    #[case::re_enable(Rebuild::ReEnable)]
    #[case::new_engine(Rebuild::NewEngine)]
    #[tokio::test(start_paused = true)]
    async fn holds_no_request_back_after_startup(#[case] rebuild: Rebuild) {
        let mut q = start(&[
            ("alpha", Listing::Ready),
            ("cloud", calls(&[Listing::Ready, Listing::Never])),
        ]);
        tokio::time::sleep(QUIESCENCE).await;

        rebuild.apply(&q).await;
        let waited = served_after(&mut q, request("viewer", "hi")).await;

        assert_eq!(waited, Duration::ZERO);
    }

    #[rstest]
    #[case::listing_fails(Listing::Fails, vec!["alpha-1", "cloud-1"])]
    #[case::listing_panics(Listing::Panics, vec!["alpha-1", "cloud-1"])]
    #[case::listing_never_answers(Listing::Never, vec!["alpha-1", "cloud-1"])]
    #[case::listing_empty(Listing::Empty, vec!["alpha-1"])]
    #[case::listing_ready(Listing::Ready, vec!["alpha-1", "cloud-2"])]
    #[tokio::test(start_paused = true)]
    async fn refresh_keeps_or_replaces_engine_list_by_listing_end(
        #[case] second: Listing,
        #[case] expected: Vec<&str>,
    ) {
        let q = start(&[
            ("alpha", Listing::Ready),
            ("cloud", calls(&[Listing::Ready, second])),
        ]);
        tokio::time::sleep(QUIESCENCE).await;

        q.handle
            .send(SpeakCommand::RefreshVoiceCatalog)
            .await
            .unwrap();
        tokio::time::sleep(ENGINE_CATALOG_TIMEOUT + QUIESCENCE).await;

        assert_eq!(voice_ids(&q.handle), expected);
    }

    #[rstest]
    #[case::listing_fails(Listing::Fails)]
    #[case::listing_never_answers(Listing::Never)]
    #[tokio::test(start_paused = true)]
    async fn re_enabled_engine_has_no_voices_when_its_listing_fails(#[case] second: Listing) {
        let q = start(&[
            ("alpha", Listing::Ready),
            ("cloud", calls(&[Listing::Ready, second])),
        ]);
        tokio::time::sleep(QUIESCENCE).await;

        for enabled in [false, true] {
            q.handle
                .send(SpeakCommand::SetEngineEnabled(
                    EngineId("cloud".into()),
                    enabled,
                ))
                .await
                .unwrap();
        }
        tokio::time::sleep(ENGINE_CATALOG_TIMEOUT + QUIESCENCE).await;

        assert_eq!(voice_ids(&q.handle), vec!["alpha-1"]);
    }
}

mod registered_engine {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn joins_catalog_when_its_list_arrives_after_refresh() {
        let q = start(&[("alpha", Listing::Ready)]);
        tokio::time::sleep(QUIESCENCE).await;
        register(&q, "zeta", Listing::Slow(Duration::from_secs(5))).await;
        q.handle
            .send(SpeakCommand::RefreshVoiceCatalog)
            .await
            .unwrap();

        tokio::time::sleep(Duration::from_secs(4)).await;
        let before = voice_ids(&q.handle);
        tokio::time::sleep(Duration::from_secs(2)).await;

        assert_eq!(
            (before, voice_ids(&q.handle)),
            (
                vec!["alpha-1".to_owned()],
                vec!["alpha-1".to_owned(), "zeta-1".to_owned()]
            )
        );
    }

    #[tokio::test(start_paused = true)]
    async fn joins_roster_without_refresh() {
        let mut q = start(&[("alpha", Listing::Ready)]);
        tokio::time::sleep(QUIESCENCE).await;

        register(&q, "zeta", Listing::Ready).await;
        round_trip(&mut q).await;

        assert_eq!(
            roster(&q.handle),
            vec!["alpha".to_owned(), "zeta".to_owned()]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn is_voiced_without_refresh() {
        let mut q = start(&[("alpha", Listing::Ready)]);
        tokio::time::sleep(QUIESCENCE).await;

        register(&q, "zeta", Listing::Ready).await;
        round_trip(&mut q).await;
        tokio::time::sleep(QUIESCENCE).await;

        assert_eq!(
            voice_ids(&q.handle),
            vec!["alpha-1".to_owned(), "zeta-1".to_owned()]
        );
    }
}

mod refresh_voice_catalog {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn does_not_return_on_startup_answer_it_overlaps() {
        for _ in 0..OVERLAP_ROUNDS {
            let (returned_on_the_startup_answer, _result) =
                refresh_overlapping_the_startup_listing().await;

            assert!(!returned_on_the_startup_answer);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn returns_ok_once_its_own_listing_lands() {
        for _ in 0..OVERLAP_ROUNDS {
            let (_returned, result) = refresh_overlapping_the_startup_listing().await;

            assert!(result.is_ok(), "{result:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn returns_at_once_with_no_engines() {
        let q = start(&[]);

        let result = tokio::time::timeout(QUIESCENCE, q.handle.refresh_voice_catalog()).await;

        assert!(matches!(result, Ok(Ok(()))), "{result:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn reports_queue_gone_after_shutdown() {
        let q = start(&[("beta", Listing::Ready)]);
        q.handle.shutdown(QUIESCENCE).await;

        let result = tokio::time::timeout(QUIESCENCE, q.handle.refresh_voice_catalog()).await;

        assert!(
            matches!(result, Ok(Err(SpeakError::ActorGone))),
            "{result:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn reports_queue_gone_when_queue_stops_mid_listing() {
        let gate = gate();
        let q = start(&[("gamma", Listing::GatedAfterFirst(Arc::clone(&gate)))]);
        tokio::time::sleep(QUIESCENCE).await;
        let handle = q.handle.clone();
        let refresh = tokio::spawn(async move { handle.refresh_voice_catalog().await });
        tokio::time::sleep(QUIESCENCE).await;
        let returned_while_listing = refresh.is_finished();

        q.handle.shutdown(QUIESCENCE).await;
        let result = tokio::time::timeout(QUIESCENCE, refresh)
            .await
            .expect("the refresh hung after the queue stopped")
            .unwrap();

        assert!(!returned_while_listing);
        assert!(matches!(result, Err(SpeakError::ActorGone)), "{result:?}");
    }
}
