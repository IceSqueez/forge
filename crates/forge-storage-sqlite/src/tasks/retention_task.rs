use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_storage::settings::core_settings;
use forge_storage::{
    ActionRepo, DEFAULT_EVENT_LOG_RETENTION_DAYS, PLATFORM_DATA_RETENTION_DAYS, RowClasses,
    RowGate, ScheduledRunRepo, ScriptRepo, SettingRow, SettingsRepo, StorageError,
    action_history_retention_days, clamp_action_history_retention_days, event_log_retention_days,
};
use time::OffsetDateTime;
use tokio::sync::{Notify, watch};

use crate::platform_age_out::{PlatformAgeOut, PlatformStore};
use crate::repos::{SqliteEventLogRepo, SqliteHistoryRepo, SqliteSettingsRepo};

const FIRST_SWEEP_DELAY: Duration = Duration::from_secs(30);
const PRUNE_CHUNK_ROWS: u32 = 1_000;
const PRUNE_CHUNK_GAP: Duration = Duration::from_millis(100);

pub(crate) struct RetentionSignals {
    pub(crate) window_changed: Arc<Notify>,
    pub(crate) shutdown: Arc<Notify>,
}

pub(crate) struct RetentionTargets {
    pub(crate) event_log: Arc<SqliteEventLogRepo>,
    pub(crate) history: Arc<SqliteHistoryRepo>,
    pub(crate) action: Arc<dyn ActionRepo>,
    pub(crate) script: Arc<dyn ScriptRepo>,
    pub(crate) settings: Arc<dyn SettingsRepo>,
    pub(crate) scheduled_run: Arc<dyn ScheduledRunRepo>,
    pub(crate) platform_data: PlatformAgeOut,
}

#[derive(Clone, Copy)]
struct RetentionWindows {
    event_log_days: u32,
    action_history_days: u32,
}

enum Interrupt {
    WindowChanged,
    Shutdown,
}

pub(crate) fn spawn_retention_task(
    targets: RetentionTargets,
    interval: Duration,
    signals: RetentionSignals,
    alive: watch::Sender<()>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let _alive_until_this_task_ends = alive;
        tokio::select! {
            _ = tokio::time::sleep(interval.min(FIRST_SWEEP_DELAY)) => {}
            _ = signals.shutdown.notified() => return,
        }
        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut windows = retention_windows(targets.settings.as_ref()).await;

        loop {
            match sweep(&targets, windows, &signals).await {
                Ok(()) => {}
                Err(Interrupt::WindowChanged) => {
                    windows = retention_windows(targets.settings.as_ref()).await;
                    continue;
                }
                Err(Interrupt::Shutdown) => break,
            }
            tokio::select! {
                _ = ticker.tick() => {}
                _ = signals.window_changed.notified() => {
                    windows = retention_windows(targets.settings.as_ref()).await;
                }
                _ = signals.shutdown.notified() => break,
            }
        }
        tracing::info!("retention pruner stopped");
    })
}

async fn retention_windows(settings: &dyn SettingsRepo) -> RetentionWindows {
    let event_log_days = event_log_retention_days(settings)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not read the event history retention; using the default");
            DEFAULT_EVENT_LOG_RETENTION_DAYS
        });
    let action_history_days = action_history_retention_days(settings)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not read the action history retention; using the event history retention");
            clamp_action_history_retention_days(event_log_days)
        });
    RetentionWindows {
        event_log_days,
        action_history_days,
    }
}

async fn sweep(
    targets: &RetentionTargets,
    windows: RetentionWindows,
    signals: &RetentionSignals,
) -> Result<(), Interrupt> {
    let now = OffsetDateTime::now_utc();
    let cutoff = now - time::Duration::days(i64::from(windows.event_log_days));
    let history_cutoff = now - time::Duration::days(i64::from(windows.action_history_days));

    prune_in_chunks("event_log", signals, |chunk_rows| {
        targets.event_log.prune_chunk_before(cutoff, chunk_rows)
    })
    .await?;
    prune_in_chunks("action_history", signals, |chunk_rows| {
        targets
            .history
            .prune_chunk_before(history_cutoff, chunk_rows)
    })
    .await?;

    prune_in_chunks("action_executions", signals, |chunk_rows| async move {
        targets
            .action
            .prune_executions_before(history_cutoff, chunk_rows)
            .await
    })
    .await?;
    prune_in_chunks("script_executions", signals, |chunk_rows| async move {
        targets
            .script
            .prune_executions_before(history_cutoff, chunk_rows)
            .await
    })
    .await?;
    prune_in_chunks("scheduled_runs", signals, |chunk_rows| async move {
        targets
            .scheduled_run
            .prune_resolved_before(cutoff, chunk_rows)
            .await
    })
    .await?;

    prune_platform_data(&targets.platform_data, platform_data_cutoff(now), signals).await
}

pub(crate) fn platform_data_cutoff(now: OffsetDateTime) -> OffsetDateTime {
    now - time::Duration::days(i64::from(PLATFORM_DATA_RETENTION_DAYS))
}

async fn prune_platform_data(
    platform_data: &PlatformAgeOut,
    cutoff: OffsetDateTime,
    signals: &RetentionSignals,
) -> Result<(), Interrupt> {
    for store in PlatformStore::ALL {
        prune_in_chunks(store.table(), signals, |chunk_rows| {
            platform_data.prune_chunk_before(store, cutoff, chunk_rows)
        })
        .await?;
    }
    Ok(())
}

async fn prune_in_chunks<F, Fut, E>(
    table: &'static str,
    signals: &RetentionSignals,
    prune_chunk: F,
) -> Result<(), Interrupt>
where
    F: Fn(u32) -> Fut,
    Fut: Future<Output = Result<u64, E>>,
    E: std::fmt::Display,
{
    let mut pruned = 0u64;
    loop {
        match prune_chunk(PRUNE_CHUNK_ROWS).await {
            Ok(rows) => {
                pruned += rows;
                if rows < u64::from(PRUNE_CHUNK_ROWS) {
                    break;
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, table, pruned_rows = pruned, "pruning failed; will retry on next cycle");
                return Ok(());
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(PRUNE_CHUNK_GAP) => {}
            _ = signals.window_changed.notified() => return Err(Interrupt::WindowChanged),
            _ = signals.shutdown.notified() => return Err(Interrupt::Shutdown),
        }
    }
    log_pruned(table, pruned);
    Ok(())
}

fn log_pruned(table: &'static str, pruned: u64) {
    if pruned == 0 {
        tracing::debug!(table, "nothing to prune");
    } else {
        tracing::info!(table, pruned_rows = pruned, "pruning complete");
    }
}

pub(crate) struct RetentionAwareSettings {
    inner: SqliteSettingsRepo,
    window_changed: Arc<Notify>,
}

impl RetentionAwareSettings {
    pub(crate) fn new(inner: SqliteSettingsRepo, window_changed: Arc<Notify>) -> Self {
        Self {
            inner,
            window_changed,
        }
    }

    #[cfg(test)]
    pub(crate) fn window_changed(&self) -> &Notify {
        &self.window_changed
    }

    pub(crate) fn signal_if_retention(&self, key: &str) {
        if key == core_settings::EVENT_LOG_RETENTION_DAYS.name()
            || key == core_settings::ACTION_HISTORY_RETENTION_DAYS.name()
        {
            self.window_changed.notify_one();
        }
    }
}

#[async_trait]
impl SettingsRepo for RetentionAwareSettings {
    async fn get_raw(&self, gate: RowGate, key: &str) -> Result<Option<String>, StorageError> {
        self.inner.get_raw(gate, key).await
    }

    async fn put_row(
        &self,
        gate: RowGate,
        key: &str,
        value: &str,
        classes: RowClasses,
    ) -> Result<(), StorageError> {
        self.inner.put_row(gate, key, value, classes).await?;
        self.signal_if_retention(key);
        Ok(())
    }

    async fn load_rows(&self, gate: RowGate) -> Result<Vec<SettingRow>, StorageError> {
        self.inner.load_rows(gate).await
    }

    async fn delete_raw(&self, gate: RowGate, key: &str) -> Result<bool, StorageError> {
        let deleted = self.inner.delete_raw(gate, key).await?;
        self.signal_if_retention(key);
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, VecDeque};

    use forge_storage::HistoryRepo;
    use forge_types::{ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome};

    use super::*;
    use crate::codec::epoch::to_epoch_ms;
    use crate::error::SqliteStorageError;
    use crate::pool::connect;
    use crate::schema::migrations::apply as apply_migrations;

    const FULL: u64 = PRUNE_CHUNK_ROWS as u64;

    fn signals() -> RetentionSignals {
        RetentionSignals {
            window_changed: Arc::new(Notify::new()),
            shutdown: Arc::new(Notify::new()),
        }
    }

    fn cutoff() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap()
    }

    struct ScriptedChunks {
        replies: RefCell<VecDeque<Result<u64, SqliteStorageError>>>,
        calls: Cell<usize>,
    }

    impl ScriptedChunks {
        fn new(replies: impl IntoIterator<Item = Result<u64, SqliteStorageError>>) -> Self {
            Self {
                replies: RefCell::new(replies.into_iter().collect()),
                calls: Cell::new(0),
            }
        }

        fn next(&self) -> impl Future<Output = Result<u64, SqliteStorageError>> + use<> {
            self.calls.set(self.calls.get() + 1);
            let reply = self.replies.borrow_mut().pop_front().unwrap_or(Ok(0));
            async move { reply }
        }
    }

    async fn run(script: &ScriptedChunks, signals: &RetentionSignals) -> Result<(), Interrupt> {
        prune_in_chunks("action_history", signals, |_| script.next()).await
    }

    fn run_started_at(started_at: OffsetDateTime) -> ExecutionContext {
        ExecutionContext {
            action_id: ActionId::new(),
            metadata: ExecutionMetadata::Trigger {
                event_id: EventId::new(),
                trigger_kind: None,
            },
            arg_stack_snapshot: BTreeMap::new(),
            started_at,
            completed_at: Some(started_at),
            telemetry: vec![],
            outcome: ExecutionOutcome::Success,
            data_origin: forge_types::DataOrigin::Unattributed,
        }
    }

    const SIGNAL_WAIT: Duration = Duration::from_millis(50);

    async fn aware_settings() -> RetentionAwareSettings {
        let pool = connect(":memory:").await.unwrap();
        apply_migrations(&pool).await.unwrap();
        RetentionAwareSettings::new(
            SqliteSettingsRepo::new(crate::pool::pools_sharing(pool)),
            Arc::new(Notify::new()),
        )
    }

    async fn signalled(settings: &RetentionAwareSettings) -> bool {
        tokio::time::timeout(SIGNAL_WAIT, settings.window_changed().notified())
            .await
            .is_ok()
    }

    fn sweep_now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap()
    }

    fn age_basis(table: &str) -> (&'static str, &'static str) {
        match table {
            "chat_history" => (
                "INSERT INTO chat_history (id, event_id, source, received_at, author)
                 VALUES (?1, ?1, 'twitch', ?2, 'viewer')",
                "SELECT received_at FROM chat_history",
            ),
            "viewers" => (
                "INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
                 VALUES ('twitch', ?1, 'viewer', ?2, ?2)",
                "SELECT last_seen_at FROM viewers",
            ),
            "ban_ledger" => (
                "INSERT INTO ban_ledger
                     (platform, channel_id, viewer_id, viewer_name, banned_at, origin, last_reported_at)
                 VALUES ('twitch', 'channel', ?1, 'viewer', ?2, 'observed', ?2)",
                "SELECT last_reported_at FROM ban_ledger",
            ),
            "latest_values" => (
                "INSERT INTO latest_values (slot, platform, payload, occurred_at, updated_at)
                 VALUES (?1, 'twitch', '{}', ?2, ?2)",
                "SELECT occurred_at FROM latest_values",
            ),
            "follow_knowledge" => (
                "INSERT INTO follow_knowledge (platform, viewer_id, status, observed_at, fresh_until)
                 VALUES ('twitch', ?1, 'not_following', ?2, ?2)",
                "SELECT observed_at FROM follow_knowledge",
            ),
            "event_log" => (
                "INSERT INTO event_log (id, source, kind, timestamp, data_origin)
                 VALUES (?1, 'twitch', 'chat.message', ?2, 'unattributed')",
                "SELECT timestamp FROM event_log",
            ),
            "action_history" => (
                "INSERT INTO action_history
                     (action_id, started_at, duration_ms, outcome, context, data_origin)
                 VALUES (?1, ?2, 0, 'success', '{}', 'unattributed')",
                "SELECT started_at FROM action_history",
            ),
            "scheduled_runs" => (
                "INSERT INTO scheduled_runs
                     (target_action_id, due_at, missed_policy, args, scheduled_at, label, data_origin)
                 VALUES (?1, ?2, 'run_late_once', '{}', ?2, 'run', 'unattributed')",
                "SELECT scheduled_at FROM scheduled_runs",
            ),
            "user_globals" => (
                "INSERT INTO user_globals
                     (broadcaster_id, platform, user_id, name, value, type_tag, last_modified,
                      unmapped_since)
                 VALUES ('broadcaster', '', ?1, 'points', '1', 'int', ?2, ?2)",
                "SELECT unmapped_since FROM user_globals",
            ),
            "voice_aliases" => (
                "INSERT INTO voice_aliases (id, alias_key, engine_id, voice_id, unmapped_since)
                 VALUES (?1, ?1, 'piper', 'voice', ?2)",
                "SELECT unmapped_since FROM voice_aliases",
            ),
            other => panic!("no age-out fixture for table {other}"),
        }
    }

    mod prune_in_chunks {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::empty(&[0], 1)]
        #[case::short(&[FULL - 1], 1)]
        #[case::full_then_short(&[FULL, FULL - 1], 2)]
        #[case::two_full_then_empty(&[FULL, FULL, 0], 3)]
        #[case::three_full_then_one(&[FULL, FULL, FULL, 1], 4)]
        #[tokio::test(start_paused = true)]
        async fn stops_on_first_short_chunk(
            #[case] replies: &[u64],
            #[case] expected_calls: usize,
        ) {
            let script = ScriptedChunks::new(replies.iter().copied().map(Ok));

            let outcome = run(&script, &signals()).await;

            assert_eq!(
                (outcome.is_ok(), script.calls.get()),
                (true, expected_calls)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn waits_chunk_gap_between_chunks() {
            let script = ScriptedChunks::new([Ok(FULL), Ok(FULL), Ok(0)]);
            let started = tokio::time::Instant::now();

            assert!(run(&script, &signals()).await.is_ok());

            assert_eq!(started.elapsed(), PRUNE_CHUNK_GAP * 2);
        }

        fn endless_full_chunks() -> ScriptedChunks {
            ScriptedChunks::new([Ok(FULL), Ok(FULL), Ok(FULL), Ok(0)])
        }

        #[tokio::test(start_paused = true)]
        async fn stops_after_current_chunk_on_shutdown() {
            let signals = signals();
            signals.shutdown.notify_one();
            let script = endless_full_chunks();

            let outcome = run(&script, &signals).await;

            assert!(matches!(outcome, Err(Interrupt::Shutdown)));
            assert_eq!(script.calls.get(), 1);
        }

        #[tokio::test(start_paused = true)]
        async fn stops_after_current_chunk_when_window_changes() {
            let signals = signals();
            signals.window_changed.notify_one();
            let script = endless_full_chunks();

            let outcome = run(&script, &signals).await;

            assert!(matches!(outcome, Err(Interrupt::WindowChanged)));
            assert_eq!(script.calls.get(), 1);
        }

        #[rstest]
        #[case::first_chunk(0, 1)]
        #[case::after_two_full(2, 3)]
        #[tokio::test(start_paused = true)]
        async fn stops_quietly_when_chunk_fails(
            #[case] full_chunks_before_failure: usize,
            #[case] expected_calls: usize,
        ) {
            let mut replies: Vec<_> = (0..full_chunks_before_failure).map(|_| Ok(FULL)).collect();
            replies.push(Err(SqliteStorageError::Decode("disk I/O error".into())));
            replies.push(Ok(FULL));
            let script = ScriptedChunks::new(replies);

            let outcome = run(&script, &signals()).await;

            assert_eq!(
                (outcome.is_ok(), script.calls.get()),
                (true, expected_calls)
            );
        }

        #[test]
        fn removes_every_older_run_across_chunks() {
            let db_runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap();
            let older_runs = 2 * i64::from(PRUNE_CHUNK_ROWS) + 500;
            let newer = run_started_at(cutoff());
            let mut runs: Vec<_> = (1..=older_runs)
                .map(|ms| run_started_at(cutoff() - time::Duration::milliseconds(ms)))
                .collect();
            runs.push(newer.clone());
            let history = db_runtime.block_on(async {
                let pool = connect(":memory:").await.unwrap();
                apply_migrations(&pool).await.unwrap();
                let history = Arc::new(SqliteHistoryRepo::new(crate::pool::pools_sharing(pool)));
                history.save_batch(&runs).await.unwrap();
                history
            });

            let outcome =
                db_runtime.block_on(prune_in_chunks("action_history", &signals(), |rows| {
                    let history = Arc::clone(&history);
                    let chunk = db_runtime
                        .spawn(async move { history.prune_chunk_before(cutoff(), rows).await });
                    async move { chunk.await.unwrap() }
                }));

            assert!(outcome.is_ok());
            let survivors = db_runtime.block_on(history.recent(u32::MAX)).unwrap();
            assert_eq!(
                survivors
                    .iter()
                    .map(|run| run.started_at)
                    .collect::<Vec<_>>(),
                vec![newer.started_at]
            );
        }
    }

    mod retention_aware_settings {
        use forge_storage::{Count, Setting};
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::event_log_retention(&core_settings::EVENT_LOG_RETENTION_DAYS)]
        #[case::action_history_retention(&core_settings::ACTION_HISTORY_RETENTION_DAYS)]
        #[tokio::test]
        async fn write_wakes_task(#[case] setting: &'static Setting<Count>) {
            let settings = aware_settings().await;

            forge_storage::write_setting(&settings, setting, &30)
                .await
                .unwrap();

            assert!(signalled(&settings).await);
        }

        #[tokio::test]
        async fn reset_wakes_task() {
            let settings = aware_settings().await;
            forge_storage::write_setting(
                &settings.inner,
                &core_settings::EVENT_LOG_RETENTION_DAYS,
                &30,
            )
            .await
            .unwrap();

            forge_storage::reset_setting(&settings, &core_settings::EVENT_LOG_RETENTION_DAYS)
                .await
                .unwrap();

            assert!(signalled(&settings).await);
        }

        #[tokio::test]
        async fn write_of_unrelated_setting_does_not_wake_task() {
            let settings = aware_settings().await;

            forge_storage::write_setting(
                &settings,
                &core_settings::CHAT_HISTORY_DISPLAY_LIMIT,
                &50,
            )
            .await
            .unwrap();

            assert!(!signalled(&settings).await);
        }

        #[tokio::test]
        async fn reads_delegate_to_inner_repo() {
            let settings = aware_settings().await;
            forge_storage::write_setting(
                &settings.inner,
                &core_settings::EVENT_LOG_RETENTION_DAYS,
                &30,
            )
            .await
            .unwrap();

            let days =
                forge_storage::read_setting(&settings, &core_settings::EVENT_LOG_RETENTION_DAYS)
                    .await
                    .unwrap();

            assert_eq!(days, 30);
        }
    }

    mod prune_platform_data {
        use super::*;

        #[tokio::test]
        async fn visits_every_store() {
            let root = tempfile::tempdir().unwrap();
            let url = format!("sqlite://{}", root.path().join("forge.db").display());
            let pools = crate::pool::connect_pools(&url).await.unwrap();
            apply_migrations(pools.writer()).await.unwrap();
            let cutoff = platform_data_cutoff(sweep_now());
            let stale = to_epoch_ms(cutoff - time::Duration::days(1));
            let recent = to_epoch_ms(cutoff + time::Duration::days(1));
            for store in PlatformStore::ALL {
                let (insert, _) = age_basis(store.table());
                for (tag, age) in [("stale", stale), ("recent", recent)] {
                    sqlx::query(insert)
                        .bind(tag)
                        .bind(age)
                        .execute(pools.writer())
                        .await
                        .unwrap();
                }
            }
            let age_out = PlatformAgeOut::new(pools.clone(), forge_storage::CatalogRevision::new());

            let outcome = prune_platform_data(&age_out, cutoff, &signals()).await;

            assert!(outcome.is_ok());
            let mut survivors = Vec::new();
            for store in PlatformStore::ALL {
                let (_, select_ages) = age_basis(store.table());
                let ages: Vec<i64> = sqlx::query_scalar(select_ages)
                    .fetch_all(pools.writer())
                    .await
                    .unwrap();
                survivors.push((store.table(), ages));
            }
            let expected: Vec<_> = PlatformStore::ALL
                .iter()
                .map(|store| (store.table(), vec![recent]))
                .collect();
            assert_eq!(survivors, expected);
        }
    }
}
