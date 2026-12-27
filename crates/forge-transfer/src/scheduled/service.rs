use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration as StdDuration;

use forge_storage::DataProvider;
use time::OffsetDateTime;
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

use crate::bundle::blocking::run_blocking;
use crate::bundle::exclusivity::TransferExclusivity;
use crate::scheduled::clock::BackupClock;
use crate::scheduled::due::next_due;
use crate::scheduled::settings::{Progress, ScheduleSettings};
use crate::scheduled::status::{FailureStreak, ScheduleState, ScheduledBackupStatus};
use crate::scheduled::usage::{StorageUsed, measure};

const CLOCK_RECHECK_INTERVAL: StdDuration = StdDuration::from_secs(60);

pub struct ScheduledBackupParts {
    pub provider: Arc<dyn DataProvider>,
    pub data_dir: PathBuf,
    pub exclusivity: TransferExclusivity,
    pub clock: Arc<dyn BackupClock>,
}

pub(crate) struct Signals {
    pub(crate) settings_changed: Notify,
    pub(crate) storage_changed: Notify,
    pub(crate) run_now: Notify,
    pub(crate) cancel_in_flight: Notify,
    pub(crate) suspended: watch::Receiver<bool>,
    pub(crate) shutdown: CancellationToken,
}

#[derive(Clone)]
pub struct ScheduledBackupStatusWatch(watch::Receiver<ScheduledBackupStatus>);

impl ScheduledBackupStatusWatch {
    pub fn current(&self) -> ScheduledBackupStatus {
        self.0.borrow().clone()
    }

    pub fn latest(&mut self) -> ScheduledBackupStatus {
        self.0.borrow_and_update().clone()
    }

    pub async fn changed(&mut self) -> Option<ScheduledBackupStatus> {
        self.0.changed().await.ok()?;
        Some(self.0.borrow_and_update().clone())
    }

    pub async fn wait_for(
        &mut self,
        ready: impl FnMut(&ScheduledBackupStatus) -> bool,
    ) -> Option<ScheduledBackupStatus> {
        self.0
            .wait_for(ready)
            .await
            .ok()
            .map(|status| status.clone())
    }
}

pub struct ScheduledBackupStatusFeed(watch::Sender<ScheduledBackupStatus>);

impl ScheduledBackupStatusFeed {
    pub fn new(initial: ScheduledBackupStatus) -> (Self, ScheduledBackupStatusWatch) {
        let (sender, receiver) = watch::channel(initial);
        (Self(sender), ScheduledBackupStatusWatch(receiver))
    }

    pub fn publish(&self, status: ScheduledBackupStatus) {
        self.0.send_replace(status);
    }
}

#[derive(Clone)]
pub struct ScheduledBackupHandle {
    signals: Arc<Signals>,
    stopped: CancellationToken,
    suspended: Arc<watch::Sender<bool>>,
    status: ScheduledBackupStatusWatch,
}

impl ScheduledBackupHandle {
    pub fn status(&self) -> ScheduledBackupStatusWatch {
        self.status.clone()
    }

    pub fn settings_changed(&self) {
        self.signals.settings_changed.notify_one();
    }

    pub fn storage_changed(&self) {
        self.signals.storage_changed.notify_one();
    }

    pub fn run_now(&self) {
        self.signals.run_now.notify_one();
    }

    pub fn cancel_in_flight(&self) {
        self.signals.cancel_in_flight.notify_waiters();
    }

    pub fn set_suspended(&self, suspended: bool) {
        self.suspended.send_replace(suspended);
        if suspended {
            self.cancel_in_flight();
        }
    }

    pub fn shutdown(&self) {
        self.signals.shutdown.cancel();
    }

    pub async fn stopped(&self) {
        self.stopped.cancelled().await;
    }
}

pub fn spawn_scheduled_backups(parts: ScheduledBackupParts) -> ScheduledBackupHandle {
    let (status_tx, status_rx) = watch::channel(ScheduledBackupStatus::initial());
    let (suspended_tx, suspended_rx) = watch::channel(false);
    let signals = Arc::new(Signals {
        settings_changed: Notify::new(),
        storage_changed: Notify::new(),
        run_now: Notify::new(),
        cancel_in_flight: Notify::new(),
        suspended: suspended_rx.clone(),
        shutdown: CancellationToken::new(),
    });
    let service = Service {
        parts,
        signals: Arc::clone(&signals),
        status: status_tx,
        settings: ScheduleSettings::default(),
        progress: Progress::default(),
        retry_after: None,
        streak: None,
        prune_failures: 0,
        storage_used: None,
        suspended: false,
        running: false,
    };
    let stopped = CancellationToken::new();
    let marks_stopped = stopped.clone().drop_guard();
    tokio::spawn(async move {
        let _marks_stopped = marks_stopped;
        service.drive(suspended_rx).await;
    });
    ScheduledBackupHandle {
        signals,
        stopped,
        suspended: Arc::new(suspended_tx),
        status: ScheduledBackupStatusWatch(status_rx),
    }
}

pub(crate) struct Service {
    pub(crate) parts: ScheduledBackupParts,
    pub(crate) signals: Arc<Signals>,
    pub(crate) status: watch::Sender<ScheduledBackupStatus>,
    pub(crate) settings: ScheduleSettings,
    pub(crate) progress: Progress,
    pub(crate) retry_after: Option<OffsetDateTime>,
    pub(crate) streak: Option<FailureStreak>,
    pub(crate) prune_failures: u32,
    pub(crate) storage_used: Option<StorageUsed>,
    pub(crate) suspended: bool,
    pub(crate) running: bool,
}

pub(crate) enum Trigger {
    Due,
    Manual,
}

impl Service {
    async fn drive(mut self, mut suspended_rx: watch::Receiver<bool>) {
        self.reload_settings().await;
        self.reload_progress().await;
        self.refresh_storage().await;
        self.publish();
        let signals = Arc::clone(&self.signals);
        loop {
            let nap = self.nap();
            tokio::select! {
                () = signals.shutdown.cancelled() => break,
                () = signals.settings_changed.notified() => self.on_settings_changed().await,
                () = signals.storage_changed.notified() => {
                    self.refresh_storage().await;
                    self.publish();
                }
                () = signals.run_now.notified() => {
                    if self.runnable() {
                        self.attempt(Trigger::Manual).await;
                    }
                }
                changed = suspended_rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    self.suspended = *suspended_rx.borrow_and_update();
                    self.publish();
                }
                () = tokio::time::sleep(nap), if self.runnable() => {
                    let now = self.parts.clock.now();
                    if self.is_due(now) {
                        self.attempt(Trigger::Due).await;
                    }
                }
            }
        }
    }

    pub(crate) fn runnable(&self) -> bool {
        self.settings.enabled && !self.suspended
    }

    pub(crate) fn due_at(&self) -> OffsetDateTime {
        self.due_at_from(self.parts.clock.now())
    }

    fn is_due(&self, now: OffsetDateTime) -> bool {
        self.due_at_from(now) <= now
    }

    fn due_at_from(&self, now: OffsetDateTime) -> OffsetDateTime {
        let scheduled = next_due(self.progress.last_success_at, self.settings.interval(), now);
        self.retry_after
            .map_or(scheduled, |retry| retry.max(scheduled))
    }

    fn nap(&self) -> StdDuration {
        let now = self.parts.clock.now();
        let remaining = self.due_at_from(now) - now;
        StdDuration::try_from(remaining)
            .unwrap_or(StdDuration::ZERO)
            .min(CLOCK_RECHECK_INTERVAL)
    }

    pub(crate) fn defer(&mut self) {
        self.retry_after = Some(self.parts.clock.now() + self.settings.interval());
        self.publish();
    }

    async fn on_settings_changed(&mut self) {
        self.reload_settings().await;
        self.retry_after = None;
        self.refresh_storage().await;
        self.publish();
    }

    async fn reload_settings(&mut self) {
        match ScheduleSettings::load(self.parts.provider.settings_repo().as_ref()).await {
            Ok(loaded) => self.settings = loaded,
            Err(error) => tracing::warn!(%error, "backup schedule settings could not be reloaded"),
        }
    }

    async fn reload_progress(&mut self) {
        match Progress::load(self.parts.provider.settings_repo().as_ref()).await {
            Ok(loaded) => self.progress = loaded,
            Err(error) => tracing::warn!(%error, "backup schedule progress could not be reloaded"),
        }
    }

    pub(crate) async fn refresh_storage(&mut self) {
        let data_dir = self.parts.data_dir.clone();
        let destination = self.settings.destination.clone();
        self.storage_used =
            run_blocking((), move |()| Ok(measure(&data_dir, destination.as_deref())))
                .await
                .inspect_err(|error| tracing::warn!(%error, "backup storage could not be measured"))
                .ok();
    }

    pub(crate) fn publish(&self) {
        let state = if !self.settings.enabled {
            ScheduleState::Disabled
        } else if self.suspended {
            ScheduleState::Suspended
        } else if self.running {
            ScheduleState::Running
        } else {
            ScheduleState::Idle
        };
        let next = ScheduledBackupStatus {
            state,
            last_success_at: self.progress.last_success_at,
            failure: self.streak,
            next_due: self.runnable().then(|| self.due_at()),
            prune_failures: self.prune_failures,
            storage_used: self.storage_used,
        };
        self.status.send_if_modified(|current| {
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::DataProvider;
    use std::sync::Arc;

    use forge_storage::DATABASE_FILE_NAME;
    use forge_storage_sqlite::SqliteBackend;
    use time::{Date, Month, OffsetDateTime, UtcOffset};
    use tokio::sync::{Notify, watch};
    use tokio_util::sync::CancellationToken;

    use super::{ScheduledBackupParts, Service, Signals, Trigger};
    use crate::bundle::exclusivity::TransferExclusivity;
    use crate::bundle::passphrase::Passphrase;
    use crate::bundle::schedule_key::create_schedule_key;
    use crate::scheduled::clock::BackupClock;
    use crate::scheduled::settings::{Progress, ScheduleSettings, StoredScheduleKey};
    use crate::scheduled::status::{ScheduleState, ScheduledBackupStatus};

    struct FixedClock;

    impl BackupClock for FixedClock {
        fn now(&self) -> OffsetDateTime {
            Date::from_calendar_date(2026, Month::October, 21)
                .unwrap()
                .with_hms(12, 0, 0)
                .unwrap()
                .assume_utc()
        }

        fn offset_at(&self, _instant: OffsetDateTime) -> UtcOffset {
            UtcOffset::UTC
        }
    }

    async fn service() -> (
        tempfile::TempDir,
        Service,
        watch::Receiver<ScheduledBackupStatus>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join(DATABASE_FILE_NAME).display());
        let backend = SqliteBackend::open(forge_storage_sqlite::OpenConfig::fixed_key(
            &url,
            [7; 32],
            dir.path().join("media"),
        ))
        .await
        .unwrap();
        let (status, receiver) = watch::channel(ScheduledBackupStatus::initial());
        let service = Service {
            parts: ScheduledBackupParts {
                provider: Arc::new(backend),
                data_dir: dir.path().to_path_buf(),
                exclusivity: TransferExclusivity::new(),
                clock: Arc::new(FixedClock),
            },
            signals: Arc::new(Signals {
                settings_changed: Notify::new(),
                storage_changed: Notify::new(),
                run_now: Notify::new(),
                cancel_in_flight: Notify::new(),
                suspended: watch::channel(false).1,
                shutdown: CancellationToken::new(),
            }),
            status,
            settings: ScheduleSettings::default(),
            progress: Progress::default(),
            retry_after: None,
            streak: None,
            prune_failures: 0,
            storage_used: None,
            suspended: false,
            running: false,
        };
        (dir, service, receiver)
    }

    fn readable_key() -> StoredScheduleKey {
        StoredScheduleKey::Readable(
            create_schedule_key(&Passphrase::new("correct horse battery staple".to_owned()))
                .unwrap(),
        )
    }

    fn backups_written(dir: &tempfile::TempDir) -> usize {
        std::fs::read_dir(dir.path().join(forge_paths::BACKUPS_DIR_NAME))
            .map(|entries| entries.count())
            .unwrap_or(0)
    }

    mod publish {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::disabled_wins(false, true, true, ScheduleState::Disabled)]
        #[case::suspended_over_running(true, true, true, ScheduleState::Suspended)]
        #[case::running_over_idle(true, false, true, ScheduleState::Running)]
        #[case::idle(true, false, false, ScheduleState::Idle)]
        #[tokio::test]
        async fn ranks_state(
            #[case] enabled: bool,
            #[case] suspended: bool,
            #[case] running: bool,
            #[case] expected: ScheduleState,
        ) {
            let (_dir, mut service, status) = service().await;
            service.settings.enabled = enabled;
            service.suspended = suspended;
            service.running = running;

            service.publish();

            let published = status.borrow().state;
            service.parts.provider.shutdown().await;
            assert_eq!(published, expected);
        }

        #[rstest]
        #[case::enabled_publishes(true, false, true)]
        #[case::suspended_hides(true, true, false)]
        #[case::disabled_hides(false, false, false)]
        #[tokio::test]
        async fn next_due_presence(
            #[case] enabled: bool,
            #[case] suspended: bool,
            #[case] expected: bool,
        ) {
            let (_dir, mut service, status) = service().await;
            service.settings.enabled = enabled;
            service.suspended = suspended;

            service.publish();

            let published = status.borrow().next_due.is_some();
            service.parts.provider.shutdown().await;
            assert_eq!(published, expected);
        }
    }

    mod attempt {
        use super::*;

        async fn cancelled_by_shutdown() -> (tempfile::TempDir, Service, std::path::PathBuf) {
            let (dir, mut service, _status) = service().await;
            let folder = dir.path().join("out");
            std::fs::create_dir_all(&folder).unwrap();
            service.settings.enabled = true;
            service.settings.destination = Some(folder.clone());
            service.settings.key = readable_key();
            service.signals.shutdown.cancel();

            service.attempt(Trigger::Due).await;

            service.parts.provider.shutdown().await;
            (dir, service, folder)
        }

        #[tokio::test]
        async fn releases_guard_when_cancelled_by_shutdown() {
            let (_dir, service, _folder) = cancelled_by_shutdown().await;

            assert!(!service.parts.exclusivity.is_held());
        }

        #[tokio::test]
        async fn writes_nothing_when_cancelled_by_shutdown() {
            let (dir, _service, folder) = cancelled_by_shutdown().await;

            assert_eq!(
                (
                    std::fs::read_dir(&folder).unwrap().count(),
                    backups_written(&dir)
                ),
                (0, 0)
            );
        }

        #[tokio::test]
        async fn schedules_retry_without_success_when_cancelled_by_shutdown() {
            let (_dir, service, _folder) = cancelled_by_shutdown().await;

            assert_eq!(
                (
                    service.streak,
                    service.progress.last_success_at,
                    service.retry_after.is_some()
                ),
                (None, None, true)
            );
        }

        #[tokio::test]
        async fn writes_nothing_when_started_while_suspended() {
            let (dir, mut service, _status) = service().await;
            let folder = dir.path().join("out");
            std::fs::create_dir_all(&folder).unwrap();
            service.settings.enabled = true;
            service.settings.destination = Some(folder.clone());
            service.settings.key = readable_key();
            service.signals = Arc::new(Signals {
                settings_changed: Notify::new(),
                storage_changed: Notify::new(),
                run_now: Notify::new(),
                cancel_in_flight: Notify::new(),
                suspended: watch::channel(true).1,
                shutdown: CancellationToken::new(),
            });

            service.attempt(Trigger::Due).await;

            let outcome = (
                service.parts.exclusivity.is_held(),
                std::fs::read_dir(&folder).unwrap().count(),
                backups_written(&dir),
                service.progress.last_success_at,
            );
            service.parts.provider.shutdown().await;
            assert_eq!(outcome, (false, 0, 0, None));
        }
    }

    struct TickingClock {
        calls: std::sync::atomic::AtomicI64,
    }

    impl BackupClock for TickingClock {
        fn now(&self) -> OffsetDateTime {
            let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            FixedClock.now() + time::Duration::microseconds(call)
        }

        fn offset_at(&self, _instant: OffsetDateTime) -> UtcOffset {
            UtcOffset::UTC
        }
    }

    mod spawn {
        use super::*;

        #[tokio::test]
        async fn starts_first_backup_when_never_backed_up_on_moving_clock() {
            use forge_storage::settings::core_settings::{
                BACKUP_SCHEDULE_ENABLED, BACKUP_SCHEDULE_KEY,
            };
            use forge_storage::write_setting;
            let dir = tempfile::tempdir().unwrap();
            let url = format!("sqlite://{}", dir.path().join(DATABASE_FILE_NAME).display());
            let backend = SqliteBackend::open(forge_storage_sqlite::OpenConfig::fixed_key(
                &url,
                [7; 32],
                dir.path().join("media"),
            ))
            .await
            .unwrap();
            let key =
                create_schedule_key(&Passphrase::new("correct horse battery staple".to_owned()))
                    .unwrap();
            write_setting(
                backend.settings_repo().as_ref(),
                &BACKUP_SCHEDULE_ENABLED,
                &true,
            )
            .await
            .unwrap();
            write_setting(
                backend.settings_repo().as_ref(),
                &BACKUP_SCHEDULE_KEY,
                &Some(key.encode().unwrap()),
            )
            .await
            .unwrap();
            let handle = super::super::spawn_scheduled_backups(ScheduledBackupParts {
                provider: Arc::new(backend),
                data_dir: dir.path().to_path_buf(),
                exclusivity: TransferExclusivity::new(),
                clock: Arc::new(TickingClock {
                    calls: std::sync::atomic::AtomicI64::new(0),
                }),
            });
            let mut status = handle.status();

            let first_run_started = status
                .wait_for(|status| status.state == ScheduleState::Running)
                .await
                .is_some();

            handle.shutdown();
            assert!(first_run_started, "the first backup never started");
        }
    }
}
