use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use forge_events::{
    ActionDone, ActionSkipped, ActionStarted, ChatSendFailed, CommandMatched, EventSource,
    TypedEvent,
};
use forge_net::TaskOwner;
use forge_storage::DATABASE_FILE_NAME;
use serde::Serialize;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _};
use tokio::time::Instant;

use super::load::{Delivery, FloodMix, delivery, due};
use super::probe::{ProcessProbe, ProcessReading, database_bytes, load_average};
use super::profile::{KneeRule, StressProfile};
use super::tracker::Tracker;
use crate::EmulatorError;
use crate::fakes::twitch::FakeTwitch;
use crate::fixture::{SeedReport, TwitchAccount};
use crate::harness::control::{ControlClient, EventFilter, EventStream, Observation};
use crate::harness::launch::{
    ForgeCommand, GameGuard, LaunchOptions, LaunchedForge, LivePaths, launch_forge,
};
use crate::harness::overlay::{OverlayPage, OverlayPages};
use crate::harness::run::{LogRecord, LogTail};

const READY_TIMEOUT: Duration = Duration::from_secs(120);
const SUBSCRIBED_TIMEOUT: Duration = Duration::from_secs(60);
const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
const PACING_TICK: Duration = Duration::from_millis(1);
const FRAME_POLL: Duration = Duration::from_millis(20);
const MAX_INJECTS_PER_TICK: u64 = 2_000;
const SETTLE_MARGIN_MS: u64 = 200;
const OBSERVED_KINDS: [&str; 5] = [
    ActionStarted::KIND,
    ActionDone::KIND,
    ActionSkipped::KIND,
    CommandMatched::KIND,
    ChatSendFailed::KIND,
];

pub struct StressOptions {
    pub emulator: PathBuf,
    pub forge: ForgeCommand,
    pub run_root: PathBuf,
    pub log_directives: String,
    pub guard: GameGuard,
    pub live: LivePaths,
    pub max_attempts: u32,
    pub shutdown_grace: Duration,
}

#[derive(Debug, Clone, Serialize)]
pub struct Phase {
    pub label: String,
    pub flood_per_sec: f64,
    pub secs: u64,
    pub loaded: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PhaseResult {
    pub phase: Phase,
    pub started_ms: u64,
    pub ended_ms: u64,
    pub sent: u64,
    pub owed: u64,
    pub verdict: PhaseVerdict,
    pub tables: BTreeMap<String, u64>,
    pub tables_error: Option<String>,
    pub observer_dropped: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum PhaseVerdict {
    Ok,
    Degraded(String),
    Unjudged(String),
}

impl fmt::Display for PhaseVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ok => f.write_str("ok"),
            Self::Degraded(why) => f.write_str(why),
            Self::Unjudged(why) => write!(f, "unjudged: {why}"),
        }
    }
}

impl PhaseResult {
    async fn read_tables(&mut self, data_dir: &std::path::Path) {
        match table_rows(data_dir).await {
            Ok(tables) => self.tables = tables,
            Err(e) => self.tables_error = Some(e.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ActionSnapshot {
    pub started: u64,
    pub done: u64,
    pub skipped: u64,
    pub unstarted: u64,
    pub in_flight: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub at_ms: u64,
    pub phase: usize,
    pub injected: u64,
    pub process: ProcessReading,
    pub cpu_percent: Option<f64>,
    pub main_thread_percent: Option<f64>,
    pub database_bytes: Option<u64>,
    pub load_average: Option<f64>,
    pub twitch_events: u64,
    pub observer_dropped: u64,
    pub uncorrelated: u64,
    pub frames: Vec<u64>,
    pub page_dropped: Vec<u64>,
    pub replies: u64,
    pub other_kinds: BTreeMap<String, u64>,
    pub actions: BTreeMap<String, ActionSnapshot>,
    pub warnings: BTreeMap<String, u64>,
    pub log_error: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct ShutdownReport {
    pub ms: u64,
    pub forced: bool,
}

pub struct StressOutcome {
    pub phases: Vec<PhaseResult>,
    pub samples: Vec<Sample>,
    pub tracker: Tracker,
    pub actions: Vec<String>,
    pub pages: Vec<String>,
    pub forge_exited: bool,
    pub interrupted: bool,
    pub shutdown: Result<ShutdownReport, EmulatorError>,
    pub warnings_total: BTreeMap<String, u64>,
    pub data_dir: PathBuf,
    pub version: Result<String, EmulatorError>,
}

type Shared<T> = Arc<Mutex<T>>;

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub async fn run_stress(
    profile: &StressProfile,
    options: StressOptions,
    stop: impl Future<Output = ()>,
) -> Result<StressOutcome, EmulatorError> {
    let account = profile
        .fixture
        .twitch
        .clone()
        .ok_or_else(|| EmulatorError::InvalidLaunch {
            reason: "the stress profile seeds no Twitch account".to_owned(),
        })?;
    let fake = FakeTwitch::start(profile.fakes.config_for(&account)).await?;
    let launch = LaunchOptions {
        emulator: options.emulator,
        forge: options.forge,
        run_root: options.run_root.clone(),
        fixture: profile.fixture.clone(),
        endpoint_overrides: fake.endpoint_overrides().to_vec(),
        log_directives: options.log_directives,
        guard: options.guard,
        live: options.live,
        ready_timeout: READY_TIMEOUT,
        max_attempts: options.max_attempts,
        shutdown_grace: options.shutdown_grace,
    };
    let launched = match launch_forge(&launch).await {
        Ok(launched) => launched,
        Err(e) => {
            fake.shutdown().await;
            return Err(e);
        }
    };
    let result = drive(
        profile,
        &account,
        &fake,
        launched,
        options.shutdown_grace,
        stop,
    )
    .await;
    fake.shutdown().await;
    result
}

async fn drive(
    profile: &StressProfile,
    account: &TwitchAccount,
    fake: &FakeTwitch,
    launched: LaunchedForge,
    shutdown_grace: Duration,
    stop: impl Future<Output = ()>,
) -> Result<StressOutcome, EmulatorError> {
    let LaunchedForge {
        process,
        client,
        events,
        seed,
        ..
    } = launched;
    let clock = Instant::now();
    let data_dir = process.data_dir().to_owned();
    let version = client.forge_version().await;

    subscribe_observer(&client).await?;
    let actions = measured_actions(profile);
    let tracker = seeded_tracker(profile, &actions, &seed);
    for (name, value) in &profile.globals {
        client.set_global(name, value, true).await?;
    }
    await_subscriptions(fake, &profile.subscription_types()).await?;
    let pages = OverlayPages::for_seed(&seed)?;
    let opened = open_pages(&pages, &profile.pages).await?;

    let measurement = Measurement {
        tracker: Arc::clone(&tracker),
        phase_now: Arc::new(Mutex::new(0)),
        samples: Arc::new(Mutex::new(Vec::new())),
        warnings_total: Arc::new(Mutex::new(BTreeMap::new())),
    };
    let background = TaskOwner::new();
    spawn_measurement(
        &background,
        &measurement,
        events,
        opened.clone(),
        fake,
        SampleLoopSetup {
            every: Duration::from_millis(profile.sample_ms),
            probe: ProcessProbe::new(process.pid()),
            data_dir: data_dir.clone(),
            log: LogTail::from_start(&process.log_dir()),
            clock,
            actions: actions.clone(),
        },
    );

    let generator = Generator {
        profile,
        account,
        fake,
        tracker: &tracker,
        samples: &measurement.samples,
        mix: FloodMix::new(&profile.stimuli),
        clock,
    };
    let mut phases = Vec::new();
    let ran = tokio::select! {
        ran = generator.run_all(&mut phases, &measurement.phase_now, &data_dir) => ran.map(|()| false),
        () = stop => Ok(true),
    };
    background.shutdown(Duration::ZERO).await;
    let interrupted = ran?;
    pages.close();
    drop(opened);
    let mut process = process;
    let forge_exited = !process.is_running();
    drop(client);
    let shutdown_started = Instant::now();
    let shutdown = process
        .shutdown(shutdown_grace)
        .await
        .map(|exit| ShutdownReport {
            ms: u64::try_from(shutdown_started.elapsed().as_millis()).unwrap_or(u64::MAX),
            forced: exit.forced,
        });

    let Measurement {
        tracker: measured,
        samples,
        warnings_total,
        ..
    } = measurement;
    drop(measured);
    let tracker = Arc::try_unwrap(tracker)
        .map(|mutex| mutex.into_inner().unwrap_or_else(PoisonError::into_inner))
        .map_err(|_| EmulatorError::InvalidLaunch {
            reason: "a measurement task outlived the run".to_owned(),
        })?;
    let samples = std::mem::take(&mut *lock(&samples));
    let warnings_total = std::mem::take(&mut *lock(&warnings_total));
    Ok(StressOutcome {
        phases,
        samples,
        tracker,
        actions,
        pages: profile.pages.clone(),
        forge_exited,
        interrupted,
        shutdown,
        warnings_total,
        data_dir,
        version,
    })
}

async fn subscribe_observer(client: &ControlClient) -> Result<(), EmulatorError> {
    let mut filters = vec![EventFilter {
        source: Some(EventSource::Twitch),
        kind: None,
    }];
    filters.extend(OBSERVED_KINDS.iter().map(|kind| EventFilter {
        source: None,
        kind: Some((*kind).to_owned()),
    }));
    client.subscribe(&filters).await
}

fn seeded_tracker(
    profile: &StressProfile,
    actions: &[String],
    seed: &SeedReport,
) -> Shared<Tracker> {
    let runs = profile
        .stimuli
        .iter()
        .map(|stimulus| {
            stimulus
                .runs
                .iter()
                .filter_map(|name| actions.iter().position(|action| action == name))
                .collect()
        })
        .collect();
    let mut tracker = Tracker::new(actions.to_vec(), runs, profile.pages.len());
    for command in &seed.chat_commands {
        tracker.learn_action_id(command.action_id.to_string(), &command.action_name);
    }
    for trigger in &seed.event_triggers {
        tracker.learn_action_id(trigger.action_id.to_string(), &trigger.action_name);
    }
    Arc::new(Mutex::new(tracker))
}

async fn open_pages(
    pages: &OverlayPages,
    names: &[String],
) -> Result<Vec<Arc<OverlayPage>>, EmulatorError> {
    let mut opened = Vec::new();
    for name in names {
        pages.open_page(name, PAGE_TIMEOUT).await?;
        if let Some(page) = pages.page(name) {
            page.take_frames();
            opened.push(page);
        }
    }
    Ok(opened)
}

struct Measurement {
    tracker: Shared<Tracker>,
    phase_now: Shared<usize>,
    samples: Shared<Vec<Sample>>,
    warnings_total: Shared<BTreeMap<String, u64>>,
}

struct SampleLoopSetup {
    every: Duration,
    probe: ProcessProbe,
    data_dir: PathBuf,
    log: LogTail,
    clock: Instant,
    actions: Vec<String>,
}

fn spawn_measurement(
    background: &TaskOwner,
    measurement: &Measurement,
    mut events: EventStream,
    opened: Vec<Arc<OverlayPage>>,
    fake: &FakeTwitch,
    setup: SampleLoopSetup,
) {
    let pump_tracker = Arc::clone(&measurement.tracker);
    background.spawn(async move {
        while let Some(observation) = events.next().await {
            let arrived = Instant::now();
            let mut tracker = lock(&pump_tracker);
            match observation {
                Observation::Event(event) => tracker.on_event(&event, arrived),
                Observation::Dropped(count) => tracker.observer_dropped += count,
                Observation::Undecodable { .. } => tracker.uncorrelated += 1,
            }
        }
    });
    let frame_tracker = Arc::clone(&measurement.tracker);
    background.spawn(async move {
        loop {
            tokio::time::sleep(FRAME_POLL).await;
            for (index, page) in opened.iter().enumerate() {
                let frames = page.take_frames();
                if frames.is_empty() {
                    continue;
                }
                let mut tracker = lock(&frame_tracker);
                for frame in &frames {
                    tracker.on_frame(index, &frame.raw, frame.arrived);
                }
            }
        }
    });
    let mut replies = fake.tap_requests();
    let reply_tracker = Arc::clone(&measurement.tracker);
    background.spawn(async move {
        while let Some(tapped) = replies.recv().await {
            if tapped.request.path.ends_with("/chat/messages") {
                lock(&reply_tracker).on_reply(tapped.request.body.as_ref(), tapped.arrived);
            }
        }
    });
    background.spawn(sample_loop(SampleLoop {
        every: setup.every,
        probe: setup.probe,
        data_dir: setup.data_dir,
        log: setup.log,
        clock: setup.clock,
        tracker: Arc::clone(&measurement.tracker),
        phase: Arc::clone(&measurement.phase_now),
        samples: Arc::clone(&measurement.samples),
        warnings_total: Arc::clone(&measurement.warnings_total),
        actions: setup.actions,
    }));
}

fn measured_actions(profile: &StressProfile) -> Vec<String> {
    let mut actions: Vec<String> = Vec::new();
    for stimulus in &profile.stimuli {
        for action in &stimulus.runs {
            if !actions.contains(action) {
                actions.push(action.clone());
            }
        }
    }
    actions
}

async fn await_subscriptions(fake: &FakeTwitch, types: &[&str]) -> Result<(), EmulatorError> {
    let what = format!("live subscriptions of type {}", types.join(", "));
    fake.wait_for(&what, SUBSCRIBED_TIMEOUT, |ledger| {
        types
            .iter()
            .all(|kind| {
                ledger.subscriptions.iter().any(|subscription| {
                    subscription.subscription_type == *kind
                        && ledger
                            .live_sessions()
                            .any(|session| session.id == subscription.session_id)
                })
            })
            .then_some(())
    })
    .await
}

#[derive(Debug, Default, PartialEq)]
struct RampProgress {
    last_stable: Option<f64>,
    knee_found: bool,
}

impl RampProgress {
    fn advance(&mut self, rate: u32, verdict: &PhaseVerdict) -> bool {
        match verdict {
            PhaseVerdict::Ok => self.last_stable = Some(f64::from(rate)),
            PhaseVerdict::Degraded(_) => self.knee_found = true,
            PhaseVerdict::Unjudged(_) => {}
        }
        !self.knee_found
    }

    fn burst_base(&self, rates: &[u32]) -> f64 {
        self.last_stable
            .or_else(|| rates.first().map(|rate| f64::from(*rate)))
            .unwrap_or(1.0)
    }
}

struct Generator<'a> {
    profile: &'a StressProfile,
    account: &'a TwitchAccount,
    fake: &'a FakeTwitch,
    tracker: &'a Shared<Tracker>,
    samples: &'a Shared<Vec<Sample>>,
    mix: FloodMix,
    clock: Instant,
}

impl Generator<'_> {
    async fn run_all(
        mut self,
        results: &mut Vec<PhaseResult>,
        phase_now: &Shared<usize>,
        data_dir: &std::path::Path,
    ) -> Result<(), EmulatorError> {
        let profile = self.profile;
        let mut ramp = RampProgress::default();
        for rate in &profile.ramp.rates {
            let phase = Phase {
                label: format!("ramp {rate}/s"),
                flood_per_sec: f64::from(*rate),
                secs: profile.ramp.hold_secs,
                loaded: true,
            };
            let index = results.len();
            let mut result = self.run_phase(index, phase, phase_now).await?;
            self.settle().await;
            result.verdict = self.judge(index, &result);
            result.read_tables(data_dir).await;
            eprintln!(
                "forge-emulator: {} sent {} of {} owed - {}",
                result.phase.label, result.sent, result.owed, result.verdict
            );
            let carries_on = ramp.advance(*rate, &result.verdict);
            results.push(result);
            if !carries_on {
                break;
            }
        }
        let recovery = |label: &str| Phase {
            label: label.to_owned(),
            flood_per_sec: 0.0,
            secs: profile.recovery_secs,
            loaded: false,
        };
        let mut result = self
            .run_phase(results.len(), recovery("recovery after ramp"), phase_now)
            .await?;
        result.read_tables(data_dir).await;
        results.push(result);

        let base = ramp.burst_base(&profile.ramp.rates);
        let burst = Phase {
            label: format!(
                "burst {:.0}/s ({}x last stable)",
                base * profile.burst.multiplier,
                profile.burst.multiplier
            ),
            flood_per_sec: base * profile.burst.multiplier,
            secs: profile.burst.secs,
            loaded: true,
        };
        let index = results.len();
        let mut result = self.run_phase(index, burst, phase_now).await?;
        self.settle().await;
        result.verdict = self.judge(index, &result);
        result.read_tables(data_dir).await;
        results.push(result);
        let mut result = self
            .run_phase(results.len(), recovery("recovery after burst"), phase_now)
            .await?;
        result.read_tables(data_dir).await;
        results.push(result);
        if !ramp.knee_found {
            eprintln!("forge-emulator: the ramp ended without reaching a knee");
        }
        Ok(())
    }

    async fn run_phase(
        &mut self,
        index: usize,
        phase: Phase,
        phase_now: &Shared<usize>,
    ) -> Result<PhaseResult, EmulatorError> {
        *lock(phase_now) = index;
        let dropped_before = lock(self.tracker).observer_dropped;
        let started = Instant::now();
        let length_ms = phase.secs * 1_000;
        let steady: Vec<(usize, f64)> = self
            .profile
            .stimuli
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                s.per_minute
                    .map(|per_minute| (i, f64::from(per_minute) / 60.0))
            })
            .collect();
        let mut steady_sent = vec![0u64; steady.len()];
        let mut sent = 0u64;
        let mut owed = 0u64;
        loop {
            let elapsed = elapsed_ms(started);
            if elapsed >= length_ms {
                break;
            }
            owed = due(phase.flood_per_sec, elapsed);
            let mut budget = MAX_INJECTS_PER_TICK;
            while sent < owed && budget > 0 {
                let Some(stimulus) = self.mix.next_pick() else {
                    break;
                };
                self.inject(stimulus, index).await?;
                sent += 1;
                budget -= 1;
            }
            if phase.loaded {
                for (slot, (stimulus, per_sec)) in steady.iter().enumerate() {
                    while steady_sent[slot] < due(*per_sec, elapsed) {
                        self.inject(*stimulus, index).await?;
                        steady_sent[slot] += 1;
                    }
                }
            }
            tokio::time::sleep(PACING_TICK).await;
        }
        Ok(PhaseResult {
            phase,
            started_ms: millis_since(self.clock, started),
            ended_ms: elapsed_ms(self.clock),
            sent,
            owed: owed.max(sent),
            verdict: PhaseVerdict::Ok,
            tables: BTreeMap::new(),
            tables_error: None,
            observer_dropped: lock(self.tracker).observer_dropped - dropped_before,
        })
    }

    async fn settle(&self) {
        tokio::time::sleep(Duration::from_millis(
            self.profile.sample_ms + SETTLE_MARGIN_MS,
        ))
        .await;
    }

    async fn inject(&self, stimulus: usize, phase: usize) -> Result<(), EmulatorError> {
        let Some(definition) = self.profile.stimuli.get(stimulus) else {
            return Ok(());
        };
        let seq = {
            let mut tracker = lock(self.tracker);
            let seq = tracker.injected_total();
            tracker.injected(seq, stimulus, phase, Instant::now());
            seq
        };
        match delivery(definition, seq, self.profile.senders, self.account) {
            Delivery::Chat { viewer, text } => {
                self.fake.inject_chat_message(&viewer, &text).await?;
            }
            Delivery::Notification {
                subscription_type,
                event,
            } => {
                self.fake
                    .inject_notification(subscription_type, event)
                    .await?;
            }
        }
        Ok(())
    }

    fn judge(&self, index: usize, result: &PhaseResult) -> PhaseVerdict {
        judge_phase(
            &self.profile.knee,
            &lock(self.samples),
            &lock(self.tracker),
            index,
            result,
        )
    }
}

fn judge_phase(
    knee: &KneeRule,
    samples: &[Sample],
    tracker: &Tracker,
    index: usize,
    result: &PhaseResult,
) -> PhaseVerdict {
    let achieved = if result.owed == 0 {
        1.0
    } else {
        result.sent as f64 / result.owed as f64
    };
    if achieved < knee.min_achieved_share {
        return PhaseVerdict::Degraded(format!(
            "the generator delivered only {:.0}% of the target rate: forge stopped reading its EventSub socket fast enough",
            achieved * 100.0
        ));
    }
    let phase_samples = || samples.iter().filter(|sample| sample.phase == index);
    let lost: BTreeMap<String, u64> = phase_samples()
        .flat_map(|sample| sample.warnings.iter())
        .filter(|(key, _)| {
            knee.fatal_warnings
                .iter()
                .any(|fatal| key.contains(fatal.as_str()))
        })
        .fold(BTreeMap::new(), |mut acc, (key, count)| {
            *acc.entry(key.clone()).or_default() += count;
            acc
        });
    if let Some((key, count)) = lost.iter().next() {
        return PhaseVerdict::Degraded(format!("forge logged `{key}` {count} times"));
    }
    if let Some(why) = phase_samples().find_map(|sample| sample.log_error.as_ref()) {
        return PhaseVerdict::Unjudged(format!("the forge log could not be read: {why}"));
    }
    if result.observer_dropped > 0 {
        return PhaseVerdict::Unjudged(format!(
            "the observer dropped {} events, so the backlog cannot be trusted",
            result.observer_dropped
        ));
    }
    let allowed = result.phase.flood_per_sec * knee.max_backlog_secs;
    for name in &knee.watch {
        let Some(action) = tracker.action_index(name) else {
            continue;
        };
        let backlog = tracker.unstarted(action) + tracker.in_flight(action);
        if backlog as f64 > allowed {
            return PhaseVerdict::Degraded(format!(
                "`{name}` has {backlog} events unfinished at step end, more than {:.0} ({}s of this rate)",
                allowed, knee.max_backlog_secs
            ));
        }
        let skipped = tracker.counts(action).skipped_total();
        if skipped > 0 {
            return PhaseVerdict::Degraded(format!("`{name}` had {skipped} executions skipped"));
        }
    }
    PhaseVerdict::Ok
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn millis_since(origin: Instant, at: Instant) -> u64 {
    u64::try_from(at.saturating_duration_since(origin).as_millis()).unwrap_or(u64::MAX)
}

async fn table_rows(data_dir: &std::path::Path) -> Result<BTreeMap<String, u64>, sqlx::Error> {
    let options = SqliteConnectOptions::new()
        .filename(data_dir.join(DATABASE_FILE_NAME))
        .read_only(true);
    let mut connection = options.connect().await?;
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx%'",
    )
    .fetch_all(&mut connection)
    .await?;
    let mut rows = BTreeMap::new();
    for name in names {
        let quoted = name.replace('"', "\"\"");
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM \"{quoted}\""
        )))
        .fetch_one(&mut connection)
        .await?;
        rows.insert(name, u64::try_from(count).unwrap_or_default());
    }
    connection.close().await?;
    Ok(rows)
}

struct SampleLoop {
    every: Duration,
    probe: ProcessProbe,
    data_dir: PathBuf,
    log: LogTail,
    clock: Instant,
    tracker: Shared<Tracker>,
    phase: Shared<usize>,
    samples: Shared<Vec<Sample>>,
    warnings_total: Shared<BTreeMap<String, u64>>,
    actions: Vec<String>,
}

async fn sample_loop(mut state: SampleLoop) {
    let mut previous: Option<(Instant, ProcessReading)> = None;
    loop {
        tokio::time::sleep(state.every).await;
        let now = Instant::now();
        let reading = state.probe.read();
        let (cpu_percent, main_thread_percent) = match previous {
            Some((at, before)) => {
                let elapsed = millis_since(at, now);
                (
                    super::probe::cpu_percent(before.cpu_ticks, reading.cpu_ticks, elapsed),
                    super::probe::cpu_percent(
                        before.main_thread_ticks,
                        reading.main_thread_ticks,
                        elapsed,
                    ),
                )
            }
            None => (None, None),
        };
        previous = Some((now, reading));
        let mut warnings: BTreeMap<String, u64> = BTreeMap::new();
        let mut log_error = None;
        match state.log.poll() {
            Ok(records) => {
                for record in records {
                    if record.level == "WARN" || record.level == "ERROR" {
                        *warnings.entry(warning_key(&record)).or_default() += 1;
                    }
                }
            }
            Err(e) => log_error = Some(e.to_string()),
        }
        {
            let mut total = lock(&state.warnings_total);
            for (key, count) in &warnings {
                *total.entry(key.clone()).or_default() += count;
            }
        }
        let sample = {
            let tracker = lock(&state.tracker);
            Sample {
                at_ms: millis_since(state.clock, now),
                phase: *lock(&state.phase),
                injected: tracker.injected_total(),
                process: reading,
                cpu_percent,
                main_thread_percent,
                database_bytes: database_bytes(&state.data_dir),
                load_average: load_average(),
                twitch_events: tracker.twitch_events,
                observer_dropped: tracker.observer_dropped,
                uncorrelated: tracker.uncorrelated,
                frames: tracker.frames.clone(),
                page_dropped: tracker.page_dropped.clone(),
                replies: tracker.replies,
                other_kinds: tracker.other_kinds.clone(),
                actions: state
                    .actions
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        let counts = tracker.counts(index);
                        (
                            name.clone(),
                            ActionSnapshot {
                                started: counts.started,
                                done: counts.done,
                                skipped: counts.skipped_total(),
                                unstarted: tracker.unstarted(index),
                                in_flight: tracker.in_flight(index),
                            },
                        )
                    })
                    .collect(),
                warnings,
                log_error,
            }
        };
        lock(&state.samples).push(sample);
    }
}

pub fn warning_key(record: &LogRecord) -> String {
    format!("{}: {}", record.target, record.message)
}

#[cfg(test)]
pub(super) mod tests {
    use forge_events::Event;
    use serde_json::json;

    use super::*;
    use rstest::rstest;

    const WATCHED: &str = "Chat";
    const WATCHED_STIMULUS: usize = 0;
    const WATCHED_ACTION_ID: &str = "01CHAT";

    fn ramp_over(verdicts: &[(u32, PhaseVerdict)]) -> (RampProgress, usize) {
        let mut ramp = RampProgress::default();
        let walked = verdicts
            .iter()
            .take_while(|(rate, verdict)| ramp.advance(*rate, verdict))
            .count();
        (ramp, walked)
    }

    fn knee() -> KneeRule {
        KneeRule {
            watch: Vec::new(),
            max_backlog_secs: 1.0,
            min_achieved_share: 0.5,
            fatal_warnings: vec!["lagged".to_owned()],
        }
    }

    pub(in crate::harness::stress) fn phase_result(
        sent: u64,
        owed: u64,
        observer_dropped: u64,
    ) -> PhaseResult {
        PhaseResult {
            phase: Phase {
                label: "ramp".to_owned(),
                flood_per_sec: 1.0,
                secs: 1,
                loaded: true,
            },
            started_ms: 0,
            ended_ms: 0,
            sent,
            owed,
            verdict: PhaseVerdict::Ok,
            tables: BTreeMap::new(),
            tables_error: None,
            observer_dropped,
        }
    }

    pub(in crate::harness::stress) fn sample(warnings: &[&str], log_error: Option<&str>) -> Sample {
        Sample {
            at_ms: 0,
            phase: 0,
            injected: 0,
            process: ProcessReading::default(),
            cpu_percent: None,
            main_thread_percent: None,
            database_bytes: None,
            load_average: None,
            twitch_events: 0,
            observer_dropped: 0,
            uncorrelated: 0,
            frames: Vec::new(),
            page_dropped: Vec::new(),
            replies: 0,
            other_kinds: BTreeMap::new(),
            actions: BTreeMap::new(),
            warnings: warnings.iter().map(|key| ((*key).to_owned(), 1)).collect(),
            log_error: log_error.map(str::to_owned),
        }
    }

    fn judged(samples: &[Sample], result: &PhaseResult) -> PhaseVerdict {
        judge_phase(
            &knee(),
            samples,
            &Tracker::new(Vec::new(), Vec::new(), 0),
            0,
            result,
        )
    }

    fn tracker_with_backlog(injected: u64) -> Tracker {
        let mut tracker = Tracker::new(vec![WATCHED.to_owned()], vec![vec![0]], 0);
        for seq in 0..injected {
            tracker.injected(seq, WATCHED_STIMULUS, 0, Instant::now());
        }
        tracker
    }

    fn judged_watching(tracker: &Tracker, flood_per_sec: f64) -> PhaseVerdict {
        let mut rule = knee();
        rule.watch = vec![WATCHED.to_owned(), "Not in this run".to_owned()];
        let mut result = phase_result(10, 10, 0);
        result.phase.flood_per_sec = flood_per_sec;
        judge_phase(&rule, &[], tracker, 0, &result)
    }

    mod ramp {
        use super::*;

        fn ramp_to_knee() -> (RampProgress, usize) {
            ramp_over(&[
                (10, PhaseVerdict::Ok),
                (20, PhaseVerdict::Ok),
                (40, PhaseVerdict::Degraded("slow".to_owned())),
                (80, PhaseVerdict::Ok),
            ])
        }

        #[test]
        fn stops_at_knee() {
            let (ramp, walked) = ramp_to_knee();
            assert_eq!((walked, ramp.knee_found), (2, true));
        }

        #[test]
        fn keeps_last_healthy_rate() {
            let (ramp, _) = ramp_to_knee();
            assert_eq!(ramp.last_stable, Some(20.0));
        }

        #[test]
        fn continues_past_unjudged_step() {
            let (ramp, walked) = ramp_over(&[
                (10, PhaseVerdict::Ok),
                (20, PhaseVerdict::Unjudged("dropped".to_owned())),
                (40, PhaseVerdict::Ok),
            ]);
            assert_eq!((walked, ramp.knee_found), (3, false));
        }

        #[test]
        fn excludes_unjudged_step_from_stable() {
            let (ramp, _) = ramp_over(&[
                (10, PhaseVerdict::Ok),
                (20, PhaseVerdict::Unjudged("dropped".to_owned())),
            ]);
            assert_eq!(ramp.last_stable, Some(10.0));
        }
    }

    mod burst {
        use super::*;

        #[rstest]
        #[case::last_stable(RampProgress { last_stable: Some(20.0), knee_found: true }, 20.0)]
        #[case::no_stable(RampProgress::default(), 10.0)]
        fn base_rate(#[case] ramp: RampProgress, #[case] expected: f64) {
            assert_eq!(ramp.burst_base(&[10, 20, 40]), expected);
        }
    }

    mod judge {
        use super::*;

        #[test]
        fn marks_unjudged_when_observer_lost_events() {
            let verdict = judged(&[], &phase_result(10, 10, 3));

            assert!(
                matches!(&verdict, PhaseVerdict::Unjudged(why) if why.contains('3')),
                "{verdict:?}"
            );
        }

        #[test]
        fn marks_unjudged_when_log_unreadable() {
            let verdict = judged(&[sample(&[], Some("denied"))], &phase_result(10, 10, 0));

            assert!(
                matches!(&verdict, PhaseVerdict::Unjudged(why) if why.contains("denied")),
                "{verdict:?}"
            );
        }

        #[test]
        fn fatal_warning_outranks_unjudged() {
            let verdict = judged(
                &[sample(&["forge: bus lagged"], Some("denied"))],
                &phase_result(10, 10, 3),
            );

            assert!(matches!(verdict, PhaseVerdict::Degraded(_)), "{verdict:?}");
        }

        #[rstest]
        #[case::clean_phase(&[])]
        #[case::non_fatal_warning(&["forge: harmless"])]
        fn is_ok_without_fatal_warning(#[case] warnings: &[&str]) {
            assert_eq!(
                judged(&[sample(warnings, None)], &phase_result(10, 10, 0)),
                PhaseVerdict::Ok
            );
        }

        #[rstest]
        #[case::at_min_share(50, 100, false)]
        #[case::one_under_min_share(49, 100, true)]
        #[case::nothing_sent(0, 100, true)]
        #[case::nothing_owed(0, 0, false)]
        #[case::over_delivery(150, 100, false)]
        fn share_boundary(#[case] sent: u64, #[case] owed: u64, #[case] degraded: bool) {
            let verdict = judged(&[], &phase_result(sent, owed, 0));
            assert_eq!(matches!(verdict, PhaseVerdict::Degraded(_)), degraded);
        }

        #[test]
        fn short_delivery_names_share() {
            let verdict = judged(&[], &phase_result(1, 10, 0));
            assert!(
                matches!(&verdict, PhaseVerdict::Degraded(why) if why.contains("10%")),
                "{verdict:?}"
            );
        }

        #[test]
        fn short_delivery_outranks_fatal_warning() {
            let verdict = judged(
                &[sample(&["forge: bus lagged"], None)],
                &phase_result(1, 10, 0),
            );
            assert!(
                matches!(&verdict, PhaseVerdict::Degraded(why) if why.contains("10%")),
                "{verdict:?}"
            );
        }

        #[test]
        fn ignores_samples_of_other_phase() {
            let mut elsewhere = sample(&["forge: bus lagged"], Some("denied"));
            elsewhere.phase = 1;
            assert_eq!(
                judged(&[elsewhere], &phase_result(10, 10, 0)),
                PhaseVerdict::Ok
            );
        }

        #[rstest]
        #[case::at_limit(4, false)]
        #[case::one_over_limit(5, true)]
        fn backlog_boundary(#[case] backlog: u64, #[case] degraded: bool) {
            const FLOOD_PER_SEC: f64 = 4.0;
            let verdict = judged_watching(&tracker_with_backlog(backlog), FLOOD_PER_SEC);
            assert_eq!(matches!(verdict, PhaseVerdict::Degraded(_)), degraded);
        }

        #[test]
        fn degrades_on_skipped_watched_action() {
            const FLOOD_PER_SEC: f64 = 100.0;
            let mut tracker = tracker_with_backlog(1);
            tracker.learn_action_id(WATCHED_ACTION_ID.to_owned(), WATCHED);
            tracker.on_event(
                &Event::new(
                    EventSource::Core,
                    ActionSkipped::KIND,
                    json!({ "action_id": WATCHED_ACTION_ID, "reason": "queue_pending_overflow" }),
                ),
                Instant::now(),
            );

            let verdict = judged_watching(&tracker, FLOOD_PER_SEC);

            assert!(
                matches!(&verdict, PhaseVerdict::Degraded(why) if why.contains("1 executions")),
                "{verdict:?}"
            );
        }
    }

    mod warnings {
        use super::*;

        #[test]
        fn add_up_across_phase_samples() {
            let samples = [
                sample(&["forge: bus lagged"], None),
                sample(&["forge: bus lagged"], None),
            ];
            let verdict = judged(&samples, &phase_result(10, 10, 0));
            assert!(
                matches!(&verdict, PhaseVerdict::Degraded(why) if why.contains("2 times")),
                "{verdict:?}"
            );
        }
    }

    mod table_rows {
        use super::*;

        async fn rows_after(statements: &[&'static str]) -> BTreeMap<String, u64> {
            let dir = tempfile::tempdir().unwrap();
            let options = SqliteConnectOptions::new()
                .filename(dir.path().join(DATABASE_FILE_NAME))
                .create_if_missing(true);
            let mut connection = options.connect().await.unwrap();
            for statement in statements {
                sqlx::query(*statement)
                    .execute(&mut connection)
                    .await
                    .unwrap();
            }
            connection.close().await.unwrap();
            table_rows(dir.path()).await.unwrap()
        }

        #[tokio::test]
        async fn counts_every_table() {
            let rows = rows_after(&[
                "CREATE TABLE plain (id INTEGER)",
                "CREATE TABLE busy (id INTEGER)",
                "INSERT INTO busy VALUES (1), (2)",
            ])
            .await;

            assert_eq!(
                rows,
                BTreeMap::from([("busy".to_owned(), 2), ("plain".to_owned(), 0)])
            );
        }

        #[tokio::test]
        async fn quotes_awkward_names() {
            let rows = rows_after(&[
                "CREATE TABLE \"odd\"\"name\" (id INTEGER)",
                "INSERT INTO \"odd\"\"name\" VALUES (1), (2)",
            ])
            .await;

            assert_eq!(rows, BTreeMap::from([("odd\"name".to_owned(), 2)]));
        }

        #[tokio::test]
        async fn reports_unopenable_database() {
            let dir = tempfile::tempdir().unwrap();

            assert!(table_rows(dir.path()).await.is_err());
        }
    }

    mod log_lines {
        use super::*;

        #[rstest]
        #[case::trailing_field(
            "2026-09-25T10:00:00Z  WARN forge::trigger: evaluation fell behind the bus; those events fired no trigger missed=512",
            "forge::trigger: evaluation fell behind the bus; those events fired no trigger"
        )]
        #[case::quoted_field(
            "2026-09-25T10:00:00Z  WARN forge_runtime::bus: event_log flush task lagged; events may not be persisted skipped=3 extra=\"a b\"",
            "forge_runtime::bus: event_log flush task lagged; events may not be persisted"
        )]
        #[case::pair_in_prose(
            "2026-09-25T10:00:00Z ERROR forge::x: a = b is not a field",
            "forge::x: a = b is not a field"
        )]
        fn group(#[case] line: &str, #[case] expected: &str) {
            let record = LogRecord::parse(PathBuf::from("forge.log"), line).unwrap();
            assert_eq!(warning_key(&record), expected);
        }
    }
}
