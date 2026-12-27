#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use forge_paths::MEDIA_DIR_NAME;
use forge_storage::DataProvider;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use forge_storage::DATABASE_FILE_NAME;
use forge_storage_sqlite::SqliteBackend;
use forge_transfer::{
    RESTORE_STAGING_DIR_NAME, SafetyCopyMode, SafetyCopyReport, SafetyCopySettings,
    SafetyCopyUsage, TransferExclusivity, backup_file_stem, backups_dir,
    change_safety_copy_settings, clean_up_safety_copies, prune_safety_copies, safety_copy_usage,
};
use forge_update::APPLY_STATE_FILE;
use rstest::rstest;
use tempfile::TempDir;
use time::{Duration, OffsetDateTime};

const STEM_PREFIX: &str = "forge-backup";
const PRE_PACK: &str = "forge-pre-pack";
const PRE_SETUP: &str = "forge-pre-setup";
const PRE_RESTORE: &str = "forge-pre-restore";
const ARCHIVE: &str = "tar.gz";
const PRE_UPDATE: &str = "pre-update.db";
const COPY_BYTES: usize = 64;
const KEEP: u32 = 2;
const DAYS: u32 = 30;

struct Store {
    dir: TempDir,
    repo: SqliteBackend,
    exclusivity: TransferExclusivity,
}

impl Store {
    async fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = common::open_backend(dir.path()).await;
        std::fs::create_dir_all(backups_dir(dir.path())).unwrap();
        Self {
            dir,
            repo,
            exclusivity: TransferExclusivity::new(),
        }
    }

    fn data_dir(&self) -> &Path {
        self.dir.path()
    }

    fn backups(&self) -> PathBuf {
        backups_dir(self.data_dir())
    }

    async fn policy(&self, mode: SafetyCopyMode) {
        SafetyCopySettings {
            mode,
            keep_newest: KEEP,
            delete_after_days: DAYS,
        }
        .save(self.repo.settings_repo().as_ref())
        .await
        .unwrap();
    }

    async fn prune(&self) -> SafetyCopyReport {
        prune_safety_copies(
            self.repo.settings_repo().as_ref(),
            self.data_dir(),
            &self.exclusivity,
        )
        .await
        .unwrap()
    }

    async fn clean_up(&self) -> SafetyCopyReport {
        clean_up_safety_copies(self.data_dir(), &self.exclusivity)
            .await
            .unwrap()
    }

    fn file(&self, name: &str) -> String {
        std::fs::write(self.backups().join(name), vec![0_u8; COPY_BYTES]).unwrap();
        name.to_owned()
    }

    fn dir_copy(&self, name: &str) -> String {
        let dir = self.backups().join(name);
        std::fs::create_dir_all(dir.join(MEDIA_DIR_NAME)).unwrap();
        std::fs::write(dir.join(DATABASE_FILE_NAME), vec![0_u8; COPY_BYTES]).unwrap();
        std::fs::write(
            dir.join(MEDIA_DIR_NAME).join("clip"),
            vec![0_u8; COPY_BYTES],
        )
        .unwrap();
        name.to_owned()
    }

    fn pre_pack(&self, age: Duration, suffix: &str) -> String {
        self.file(&format!("{}.{ARCHIVE}", stamped(PRE_PACK, age, suffix)))
    }

    fn pre_setup(&self, age: Duration, suffix: &str) -> String {
        self.file(&format!("{}.{ARCHIVE}", stamped(PRE_SETUP, age, suffix)))
    }

    fn pre_update(&self, age: Duration, suffix: &str) -> String {
        self.file(&format!(
            "{}.{PRE_UPDATE}",
            stamped(STEM_PREFIX, age, suffix)
        ))
    }

    fn pre_restore(&self, age: Duration, suffix: &str) -> String {
        self.dir_copy(&stamped(PRE_RESTORE, age, suffix))
    }

    fn remaining(&self) -> BTreeSet<String> {
        std::fs::read_dir(self.backups())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }
}

fn stamped(prefix: &str, age: Duration, suffix: &str) -> String {
    let stem = backup_file_stem(OffsetDateTime::now_utc() - age, suffix);
    format!("{prefix}{}", stem.strip_prefix(STEM_PREFIX).unwrap())
}

fn hours(n: i64) -> Duration {
    Duration::hours(n)
}

fn days(n: i64) -> Duration {
    Duration::days(n)
}

fn names<const N: usize>(items: [&String; N]) -> BTreeSet<String> {
    items.into_iter().cloned().collect()
}

fn keep_one_newest() -> SafetyCopySettings {
    SafetyCopySettings {
        mode: SafetyCopyMode::KeepNewest,
        keep_newest: 1,
        delete_after_days: DAYS,
    }
}

async fn change_settings(store: &Store, changed: SafetyCopySettings) -> SafetyCopyReport {
    change_safety_copy_settings(
        store.repo.settings_repo().as_ref(),
        store.data_dir(),
        &store.exclusivity,
        changed,
    )
    .await
    .unwrap()
}

async fn stored_settings(store: &Store) -> SafetyCopySettings {
    SafetyCopySettings::load(store.repo.settings_repo().as_ref())
        .await
        .unwrap()
}

mod prune {
    use super::*;

    #[tokio::test]
    async fn keeps_newest_copies_per_kind() {
        let store = Store::open().await;
        store.policy(SafetyCopyMode::KeepNewest).await;
        let pack_new = store.pre_pack(hours(1), "aaaaa1");
        let pack_mid = store.pre_pack(hours(2), "aaaaa2");
        store.pre_pack(hours(3), "aaaaa3");
        let setup_only = store.pre_setup(days(900), "bbbbb1");
        let restore_new = store.pre_restore(hours(1), "ccccc1");
        let restore_mid = store.pre_restore(hours(2), "ccccc2");
        store.pre_restore(hours(3), "ccccc3");
        let update_new = store.pre_update(hours(1), "ddddd1");
        let update_mid = store.pre_update(hours(2), "ddddd2");
        store.pre_update(hours(3), "ddddd3");

        store.prune().await;

        assert_eq!(
            store.remaining(),
            names([
                &pack_new,
                &pack_mid,
                &setup_only,
                &restore_new,
                &restore_mid,
                &update_new,
                &update_mid
            ])
        );
    }

    #[tokio::test]
    async fn reports_removed_count_with_freed_bytes() {
        let store = Store::open().await;
        store.policy(SafetyCopyMode::KeepNewest).await;
        store.pre_pack(hours(1), "aaaaa1");
        store.pre_pack(hours(2), "aaaaa2");
        store.pre_pack(hours(3), "aaaaa3");
        store.pre_restore(hours(1), "ccccc1");
        store.pre_restore(hours(2), "ccccc2");
        store.pre_restore(hours(3), "ccccc3");

        let report = store.prune().await;

        assert_eq!(
            report,
            SafetyCopyReport {
                removed: 2,
                freed_bytes: (COPY_BYTES * 3) as u64,
                failures: Vec::new(),
                deferred_by_transfer: false,
            }
        );
    }

    #[tokio::test]
    async fn runs_once_transfer_guard_released() {
        let store = Store::open().await;
        store.policy(SafetyCopyMode::KeepNewest).await;
        for n in 0..3 {
            store.pre_pack(hours(1 + n), &format!("aaaaa{n}"));
        }
        drop(store.exclusivity.try_acquire().unwrap());

        let report = store.prune().await;

        assert_eq!((report.deferred_by_transfer, report.removed), (false, 1));
    }
}

mod clean_up {
    use super::*;

    #[tokio::test]
    async fn leaves_non_safety_copy_entry() {
        let store = Store::open().await;
        let bundle = store.file(&format!(
            "{}.forgebundle",
            stamped(STEM_PREFIX, days(4000), "eeeee1")
        ));

        let report = store.clean_up().await;

        assert_eq!((report.removed, store.remaining()), (0, names([&bundle])));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn skips_symlink_to_file_named_like_safety_copy() {
        let store = Store::open().await;
        let outside = store.data_dir().join("precious.tar.gz");
        std::fs::write(&outside, b"keep me").unwrap();
        let link = format!("{}.{ARCHIVE}", stamped(PRE_PACK, days(400), "fffff1"));
        std::os::unix::fs::symlink(&outside, store.backups().join(&link)).unwrap();

        store.clean_up().await;

        assert_eq!(
            (store.remaining(), outside.is_file()),
            (names([&link]), true)
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn skips_symlink_to_directory_named_like_safety_copy() {
        let store = Store::open().await;
        let dir_target = store.data_dir().join("precious-dir");
        std::fs::create_dir_all(&dir_target).unwrap();
        std::fs::write(dir_target.join(DATABASE_FILE_NAME), b"keep me").unwrap();
        let dir_link = stamped(PRE_RESTORE, days(400), "fffff2");
        std::os::unix::fs::symlink(&dir_target, store.backups().join(&dir_link)).unwrap();

        store.clean_up().await;

        assert_eq!(
            (
                store.remaining(),
                dir_target.join(DATABASE_FILE_NAME).is_file()
            ),
            (names([&dir_link]), true)
        );
    }

    #[tokio::test]
    async fn removes_every_unprotected_copy_in_never_mode() {
        let store = Store::open().await;
        store.policy(SafetyCopyMode::Never).await;
        store.pre_pack(hours(1), "aaaaa1");
        store.pre_setup(hours(1), "bbbbb1");
        store.pre_restore(hours(1), "ccccc1");
        store.pre_update(hours(1), "ddddd1");

        let report = store.clean_up().await;

        assert_eq!((report.removed, store.remaining()), (4, BTreeSet::new()));
    }

    #[tokio::test]
    async fn spares_pre_update_copies_while_update_in_flight() {
        let store = Store::open().await;
        std::fs::write(store.data_dir().join(APPLY_STATE_FILE), b"{}").unwrap();
        let update_new = store.pre_update(hours(1), "ddddd1");
        let update_old = store.pre_update(days(400), "ddddd2");
        store.pre_pack(hours(1), "aaaaa1");

        store.clean_up().await;

        assert_eq!(store.remaining(), names([&update_new, &update_old]));
    }
}

mod change_safety_copy_settings {
    use super::*;

    #[tokio::test]
    async fn saves_policy() {
        let store = Store::open().await;
        store.policy(SafetyCopyMode::Never).await;

        change_settings(&store, keep_one_newest()).await;

        assert_eq!(stored_settings(&store).await, keep_one_newest());
    }

    #[tokio::test]
    async fn prunes_under_new_policy_at_once() {
        let store = Store::open().await;
        store.policy(SafetyCopyMode::Never).await;
        let newest = store.pre_pack(hours(1), "aaaaa1");
        store.pre_pack(hours(2), "aaaaa2");

        change_settings(&store, keep_one_newest()).await;

        assert_eq!(store.remaining(), names([&newest]));
    }
}

mod running_transfer {
    use super::*;

    #[derive(Clone, Copy)]
    enum Sweep {
        Prune,
        CleanUp,
        ChangeSettings,
    }

    #[rstest]
    #[case::prune(Sweep::Prune)]
    #[case::clean_up(Sweep::CleanUp)]
    #[case::change_settings(Sweep::ChangeSettings)]
    #[tokio::test]
    async fn defers_sweep(#[case] sweep: Sweep) {
        let store = Store::open().await;
        store.policy(SafetyCopyMode::KeepNewest).await;
        for n in 0..4 {
            store.pre_pack(days(400 + n), &format!("aaaaa{n}"));
        }
        let before = store.remaining();
        let _transfer = store.exclusivity.try_acquire().unwrap();

        let report = match sweep {
            Sweep::Prune => store.prune().await,
            Sweep::CleanUp => store.clean_up().await,
            Sweep::ChangeSettings => change_settings(&store, keep_one_newest()).await,
        };

        assert_eq!(
            (
                report.deferred_by_transfer,
                report.removed,
                store.remaining()
            ),
            (true, 0, before)
        );
    }

    #[tokio::test]
    async fn still_saves_policy_change() {
        let store = Store::open().await;
        let _transfer = store.exclusivity.try_acquire().unwrap();
        let changed = SafetyCopySettings {
            mode: SafetyCopyMode::DeleteAfterDays,
            keep_newest: KEEP,
            delete_after_days: DAYS,
        };

        change_settings(&store, changed).await;

        assert_eq!(stored_settings(&store).await, changed);
    }
}

mod safety_copy_usage {
    use super::*;

    #[tokio::test]
    async fn counts_only_safety_copies_with_their_bytes() {
        let store = Store::open().await;
        store.pre_pack(hours(1), "aaaaa1");
        store.pre_restore(hours(1), "ccccc1");
        store.file(&format!(
            "{}.forgebundle",
            stamped(STEM_PREFIX, hours(1), "eeeee1")
        ));
        store.dir_copy(RESTORE_STAGING_DIR_NAME);

        let usage = safety_copy_usage(store.data_dir()).await.unwrap();

        assert_eq!(
            usage,
            SafetyCopyUsage {
                count: 2,
                bytes: (COPY_BYTES * 3) as u64,
            }
        );
    }
}

mod missing_backups_folder {
    use super::*;

    async fn store_without_backups() -> Store {
        let store = Store::open().await;
        std::fs::remove_dir_all(store.backups()).unwrap();
        store
    }

    #[tokio::test]
    async fn clean_up_reports_nothing() {
        let store = store_without_backups().await;

        assert_eq!(store.clean_up().await, SafetyCopyReport::default());
    }

    #[tokio::test]
    async fn usage_counts_nothing() {
        let store = store_without_backups().await;

        assert_eq!(
            safety_copy_usage(store.data_dir()).await.unwrap(),
            SafetyCopyUsage::default()
        );
    }
}
