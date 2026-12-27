#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;
use common::{Tree, files_under, write_file};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_paths::CREDENTIALS_KEY_FILE_NAME;
use forge_storage::{
    DATABASE_FILE_NAME, DatabaseFileSchema, EXPECTED_SCHEMA_VERSION,
    RESTORE_AGE_OUT_MARKER_FILE_NAME, StorageError, StoredDatabase, StoredSchema,
    database_unit_file_names,
};
use forge_transfer::{
    ARCHIVE_ROOT, INCLUDED_DIRS, RESTORE_JOURNAL_FILE, RESTORE_MARKER_FILE, RestoreDeferral,
    RestoreOutcome, RestoreRollback, StageRequest, StagedRestore, TransferError, UpdateActivity,
    apply_pending_restore, record_pending_restore, restore_pending, restore_staging_root,
    stage_full_restore,
};
use forge_update::APPLY_STATE_FILE;
use rstest::rstest;
use serde_json::{Value, json};
use tempfile::TempDir;

const STAGE_NAME: &str = "forge-backup-20261019-120000Z-abcdef";
const SNAPSHOT_NAME: &str = "forge-pre-restore-20261019-120000Z-abcdef";
const SNAPSHOT_REL: &str = "backups/forge-pre-restore-20261019-120000Z-abcdef";

const ORIGINAL: &[(&str, &[u8])] = &[
    ("forge.db", b"original database"),
    ("forge.db-wal", b"original write-ahead log"),
    ("credentials-key", b"original credentials key"),
    ("media/a.ogg", b"original media"),
    ("overlays/o.html", b"original overlay"),
];

const RESTORED: &[(&str, &[u8])] = &[
    ("forge.db", b"restored database"),
    ("credentials-key", b"restored credentials key"),
    ("media/b.ogg", b"restored media"),
    ("tts/voice.onnx", b"restored voice"),
];

const STAGED_ENTRIES: [&str; 3] = ["forge.db", "media", "tts"];

const UNTOUCHED: &[(&str, &[u8])] = &[
    ("logs/forge.log", b"log line"),
    ("crashes/crash.txt", b"crash dump"),
    ("reports/report.json", b"problem report"),
    ("backups/forge-backup-old.forgebundle", b"older bundle"),
    ("forge.lock", b""),
];

type CrashState = fn(&Data);
const ALL: usize = usize::MAX;

fn plant(root: &Path, files: &[(&str, &[u8])]) {
    for (path, bytes) in files {
        write_file(&root.join(path), bytes);
    }
}

fn tree(groups: &[&[(&str, &[u8])]]) -> Tree {
    groups
        .iter()
        .flat_map(|group| group.iter())
        .map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec()))
        .collect()
}

fn under(prefix: &str, files: &[(&str, &[u8])]) -> Tree {
    files
        .iter()
        .map(|(path, bytes)| (format!("{prefix}/{path}"), bytes.to_vec()))
        .collect()
}

fn scope_entries() -> Vec<String> {
    database_unit_file_names()
        .into_iter()
        .chain(INCLUDED_DIRS.iter().map(|dir| (*dir).to_owned()))
        .collect()
}

struct Data {
    dir: TempDir,
}

impl Data {
    fn new() -> Self {
        let data = Self {
            dir: TempDir::new().unwrap(),
        };
        plant(data.path(), ORIGINAL);
        plant(data.path(), UNTOUCHED);
        data
    }

    fn with_update_state() -> Self {
        let data = Self::new();
        write_file(&data.path().join(APPLY_STATE_FILE), b"{}");
        data
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn staging_dir(&self) -> PathBuf {
        restore_staging_root(self.path()).join(STAGE_NAME)
    }

    fn payload(&self) -> PathBuf {
        self.staging_dir().join(ARCHIVE_ROOT)
    }

    fn snapshot_dir(&self) -> PathBuf {
        self.path().join(SNAPSHOT_REL)
    }

    fn key(&self) -> PathBuf {
        self.path().join(CREDENTIALS_KEY_FILE_NAME)
    }

    fn stage(&self, files: &[(&str, &[u8])]) {
        plant(&self.payload(), files);
    }

    fn mark_pending(&self) {
        self.mark_pending_raw(&json!({ "format": 1, "staging": STAGE_NAME }).to_string());
    }

    fn mark_pending_raw(&self, contents: &str) {
        write_file(&self.path().join(RESTORE_MARKER_FILE), contents.as_bytes());
    }

    fn journal(&self, phase: Value, original_key: bool, staged_key: bool) {
        let journal = json!({
            "format": 1,
            "phase": phase,
            "staging_dir": self.staging_dir(),
            "snapshot_dir": self.snapshot_dir(),
            "credentials_key": self.key(),
            "original_key": original_key,
            "staged_entries": STAGED_ENTRIES,
            "staged_key": staged_key,
        });
        write_file(
            &self.path().join(RESTORE_JOURNAL_FILE),
            journal.to_string().as_bytes(),
        );
    }

    fn snapshot_first(&self, count: usize) {
        std::fs::create_dir_all(self.snapshot_dir()).unwrap();
        for name in scope_entries().into_iter().take(count) {
            let live = self.path().join(&name);
            if live.exists() {
                std::fs::rename(&live, self.snapshot_dir().join(&name)).unwrap();
            }
        }
    }

    fn snapshot_key(&self) {
        std::fs::copy(
            self.key(),
            self.snapshot_dir().join(CREDENTIALS_KEY_FILE_NAME),
        )
        .unwrap();
    }

    fn snapshot_all(&self) {
        self.snapshot_first(scope_entries().len());
        self.snapshot_key();
    }

    fn place_first(&self, count: usize) {
        for name in STAGED_ENTRIES.into_iter().take(count) {
            std::fs::rename(self.payload().join(name), self.path().join(name)).unwrap();
        }
    }

    fn place_key(&self) {
        std::fs::copy(self.payload().join(CREDENTIALS_KEY_FILE_NAME), self.key()).unwrap();
    }

    fn unsnapshot_first(&self, count: usize) {
        for name in scope_entries().into_iter().take(count) {
            let kept = self.snapshot_dir().join(&name);
            if kept.exists() {
                std::fs::rename(&kept, self.path().join(&name)).unwrap();
            }
        }
    }

    fn apply(&self) -> RestoreOutcome {
        apply_pending_restore(self.path()).unwrap()
    }

    fn tree(&self) -> Tree {
        files_under(self.path())
    }
}

fn snapshotting() -> Value {
    json!({ "phase": "snapshotting_current" })
}

fn placing() -> Value {
    json!({ "phase": "placing_staged" })
}

fn committed() -> Value {
    json!({ "phase": "committed" })
}

fn rolling_back(reason: Value) -> Value {
    json!({ "phase": "rolling_back", "reason": reason })
}

fn failure_reason() -> Value {
    json!({ "kind": "failed", "error": "simulated placement failure" })
}

fn update_state() -> &'static [(&'static str, &'static [u8])] {
    &[(APPLY_STATE_FILE, b"{}")]
}

fn original_tree(with_update_state: bool) -> Tree {
    let extra: &[(&str, &[u8])] = if with_update_state {
        update_state()
    } else {
        &[]
    };
    tree(&[ORIGINAL, UNTOUCHED, extra])
}

fn snapshot_of_original() -> Tree {
    under(SNAPSHOT_REL, ORIGINAL)
}

fn age_out_requested_for(pre_restore_name: &str) -> Tree {
    Tree::from([(
        RESTORE_AGE_OUT_MARKER_FILE_NAME.to_owned(),
        pre_restore_name.as_bytes().to_vec(),
    )])
}

fn restored_tree(with_update_state: bool) -> Tree {
    let mut expected = tree(&[RESTORED, UNTOUCHED, update_state()]);
    if !with_update_state {
        expected.remove(APPLY_STATE_FILE);
    }
    expected.extend(snapshot_of_original());
    expected.extend(age_out_requested_for(SNAPSHOT_NAME));
    expected
}

fn applied_at_snapshot(data: &Data) -> RestoreOutcome {
    RestoreOutcome::Applied {
        pre_restore_snapshot: data.snapshot_dir(),
    }
}

fn interrupted_restore(data: &Data) {
    data.stage(RESTORED);
    data.mark_pending();
}

struct FakeSchema;

impl DatabaseFileSchema for FakeSchema {
    fn applied_schema_version(&self, _: &Path) -> Result<Option<u32>, StorageError> {
        Ok(None)
    }

    fn inspect(&self, _: &Path) -> Result<Option<StoredDatabase>, StorageError> {
        Ok(Some(StoredDatabase {
            schema: StoredSchema::Current {
                version: EXPECTED_SCHEMA_VERSION,
            },
            holds_credentials: false,
        }))
    }
}

fn legacy_bundle(dir: &Path) -> PathBuf {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(b"restored database".len() as u64);
    header.set_mode(0o600);
    builder
        .append_data(
            &mut header,
            format!("{ARCHIVE_ROOT}/{DATABASE_FILE_NAME}"),
            &b"restored database"[..],
        )
        .unwrap();
    let bundle = dir.join("legacy.tar.gz");
    std::fs::write(&bundle, common::gzip(&builder.into_inner().unwrap())).unwrap();
    bundle
}

async fn staged_in(data_dir: &Path) -> StagedRestore {
    let bundles = TempDir::new().unwrap();
    stage_full_restore(StageRequest {
        bundle: legacy_bundle(bundles.path()),
        data_dir: data_dir.to_path_buf(),
        passphrase: None,
        database_schema: Arc::new(FakeSchema),
    })
    .await
    .unwrap()
}

fn crashed_while_snapshotting(data: &Data) {
    data.journal(snapshotting(), true, true);
    data.snapshot_first(1);
}

fn crashed_while_placing(data: &Data) {
    data.journal(placing(), true, true);
    data.snapshot_all();
    data.place_first(1);
}

fn crashed_after_commit(data: &Data) {
    data.journal(committed(), true, true);
    data.snapshot_all();
    data.place_first(STAGED_ENTRIES.len());
    data.place_key();
}

fn crashed_while_rolling_back(data: &Data) {
    data.journal(rolling_back(failure_reason()), true, true);
    data.snapshot_all();
    data.place_first(1);
}

fn rolled_back_with_keys(original_key: bool, staged_key: bool) -> Data {
    let data = Data::with_update_state();
    if !original_key {
        std::fs::remove_file(data.key()).unwrap();
    }
    interrupted_restore(&data);
    data.journal(rolling_back(failure_reason()), original_key, staged_key);
    data.snapshot_first(scope_entries().len());
    if original_key {
        data.snapshot_key();
    }
    data.place_first(STAGED_ENTRIES.len());
    if staged_key {
        data.place_key();
    } else {
        std::fs::remove_file(data.key()).unwrap();
    }
    data.apply();
    data
}

async fn refused_recording(data: &Data, activity: UpdateActivity) -> Result<(), TransferError> {
    let staged = staged_in(data.path()).await;
    record_pending_restore(data.path(), &staged, activity).await
}

mod resume {
    use super::*;

    #[rstest]
    #[case::nothing_moved(0, false)]
    #[case::one_moved(1, false)]
    #[case::two_moved(2, false)]
    #[case::three_moved(3, false)]
    #[case::four_moved(4, false)]
    #[case::five_moved(5, false)]
    #[case::six_moved(6, false)]
    #[case::all_moved(ALL, false)]
    #[case::all_moved_key_copied(ALL, true)]
    fn snapshotting_crash_rolls_back_to_original(#[case] moved: usize, #[case] key_copied: bool) {
        let data = Data::with_update_state();
        interrupted_restore(&data);
        data.journal(snapshotting(), true, true);
        data.snapshot_first(moved);
        if key_copied {
            data.snapshot_key();
        }

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (
                RestoreOutcome::RolledBack {
                    reason: RestoreRollback::Interrupted
                },
                original_tree(true)
            )
        );
    }

    #[rstest]
    #[case::nothing_placed(0, false)]
    #[case::one_placed(1, false)]
    #[case::two_placed(2, false)]
    #[case::all_placed(ALL, false)]
    #[case::all_placed_key_placed(ALL, true)]
    fn placing_crash_completes_restore(#[case] placed: usize, #[case] key_placed: bool) {
        let data = Data::with_update_state();
        interrupted_restore(&data);
        data.journal(placing(), true, true);
        data.snapshot_all();
        data.place_first(placed);
        if key_placed {
            data.place_key();
        }

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (applied_at_snapshot(&data), restored_tree(true))
        );
    }

    #[rstest]
    #[case::marker_and_staging_left(true, true)]
    #[case::staging_left(false, true)]
    #[case::nothing_left(false, false)]
    fn committed_crash_finishes_cleanup(#[case] marker_left: bool, #[case] staging_left: bool) {
        let data = Data::with_update_state();
        interrupted_restore(&data);
        crashed_after_commit(&data);
        if !marker_left {
            std::fs::remove_file(data.path().join(RESTORE_MARKER_FILE)).unwrap();
        }
        if !staging_left {
            std::fs::remove_dir_all(data.staging_dir()).unwrap();
        }

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (applied_at_snapshot(&data), restored_tree(true))
        );
    }

    #[rstest]
    #[case::key_and_nothing_placed(0, true, 0)]
    #[case::key_and_one_placed(1, true, 0)]
    #[case::key_and_two_placed(2, true, 0)]
    #[case::key_and_all_placed(ALL, true, 0)]
    #[case::nothing_unsnapshotted(0, false, 0)]
    #[case::one_unsnapshotted(0, false, 1)]
    #[case::two_unsnapshotted(0, false, 2)]
    #[case::three_unsnapshotted(0, false, 3)]
    #[case::four_unsnapshotted(0, false, 4)]
    #[case::five_unsnapshotted(0, false, 5)]
    #[case::six_unsnapshotted(0, false, 6)]
    #[case::all_unsnapshotted(0, false, ALL)]
    fn rollback_crash_returns_to_original(
        #[case] placed: usize,
        #[case] key_placed: bool,
        #[case] restored: usize,
    ) {
        let data = Data::with_update_state();
        interrupted_restore(&data);
        data.journal(rolling_back(failure_reason()), true, true);
        data.snapshot_all();
        data.place_first(placed);
        if key_placed {
            data.place_key();
        }
        data.unsnapshot_first(restored);

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (
                RestoreOutcome::RolledBack {
                    reason: RestoreRollback::Failed {
                        error: "simulated placement failure".to_owned()
                    }
                },
                original_tree(true)
            )
        );
    }

    #[test]
    fn keeps_original_when_crashed_mid_staging_sweep() {
        let data = Data::with_update_state();
        data.journal(rolling_back(failure_reason()), true, true);
        std::fs::create_dir_all(data.payload()).unwrap();

        data.apply();

        assert_eq!(data.tree(), original_tree(true));
    }

    #[test]
    fn settles_when_crashed_after_staging_sweep() {
        let data = Data::with_update_state();
        data.journal(rolling_back(failure_reason()), true, true);

        let outcome = apply_pending_restore(data.path());

        assert!(
            matches!(
                outcome,
                Ok(RestoreOutcome::RolledBack {
                    reason: RestoreRollback::Failed { .. }
                })
            ),
            "{outcome:?}"
        );
    }

    #[rstest]
    #[case::snapshotting(crashed_while_snapshotting)]
    #[case::placing(crashed_while_placing)]
    #[case::committed(crashed_after_commit)]
    #[case::rolling_back(crashed_while_rolling_back)]
    fn second_apply_changes_nothing(#[case] crash_state: CrashState) {
        let data = Data::with_update_state();
        interrupted_restore(&data);
        crash_state(&data);
        data.apply();
        let settled = data.tree();

        let again = data.apply();

        assert_eq!((again, data.tree()), (RestoreOutcome::NonePending, settled));
    }
}

mod apply {
    use super::*;

    #[test]
    fn keeps_pre_restore_snapshot() {
        let data = Data::new();
        interrupted_restore(&data);

        let outcome = data.apply();

        let RestoreOutcome::Applied {
            pre_restore_snapshot,
        } = outcome
        else {
            panic!("expected Applied, got {outcome:?}");
        };
        let snapshot_rel = pre_restore_snapshot
            .strip_prefix(data.path())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let snapshot_name = pre_restore_snapshot.file_name().unwrap().to_str().unwrap();
        let mut expected = tree(&[RESTORED, UNTOUCHED]);
        expected.extend(under(&snapshot_rel, ORIGINAL));
        expected.extend(age_out_requested_for(snapshot_name));
        assert_eq!(data.tree(), expected);
    }

    #[test]
    fn removes_live_key_when_backup_keyless() {
        let data = Data::new();
        let keyless: Vec<_> = RESTORED
            .iter()
            .copied()
            .filter(|(path, _)| *path != CREDENTIALS_KEY_FILE_NAME)
            .collect();
        data.stage(&keyless);
        data.mark_pending();

        data.apply();

        assert!(!data.key().exists());
    }

    #[test]
    fn defers_without_changes_while_update_in_flight() {
        let data = Data::new();
        interrupted_restore(&data);
        write_file(&data.path().join(APPLY_STATE_FILE), b"{}");
        let before = data.tree();

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (
                RestoreOutcome::Deferred {
                    reason: RestoreDeferral::UpdateInProgress
                },
                before
            )
        );
    }

    #[test]
    fn sweeps_unmarked_staging_dirs() {
        let data = Data::with_update_state();
        interrupted_restore(&data);
        let leftover = restore_staging_root(data.path()).join("forge-backup-older");
        plant(&leftover, &[("forge/forge.db", b"abandoned staging")]);
        let mut expected = data.tree();
        expected.retain(|path, _| !path.contains("forge-backup-older"));

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (
                RestoreOutcome::Deferred {
                    reason: RestoreDeferral::UpdateInProgress
                },
                expected
            )
        );
    }

    #[rstest]
    #[case::not_json("not json".to_owned())]
    #[case::unknown_format(json!({ "format": 2, "staging": STAGE_NAME }).to_string())]
    #[case::escaping_staging(json!({ "format": 1, "staging": "../escape" }).to_string())]
    #[case::nested_staging(json!({ "format": 1, "staging": format!("{STAGE_NAME}/forge") }).to_string())]
    fn abandons_restore_when_marker_unreadable(#[case] marker: String) {
        let data = Data::new();
        data.stage(RESTORED);
        data.mark_pending_raw(&marker);

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (
                RestoreOutcome::RolledBack {
                    reason: RestoreRollback::MarkerUnreadable
                },
                original_tree(false)
            )
        );
    }

    #[rstest]
    #[case::empty_staging(&[])]
    #[case::media_only(&[("media/b.ogg", b"restored media".as_slice())])]
    fn abandons_restore_when_staging_lacks_database(#[case] staged: &[(&str, &[u8])]) {
        let data = Data::new();
        data.stage(staged);
        data.mark_pending();

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (
                RestoreOutcome::RolledBack {
                    reason: RestoreRollback::StagingMissing
                },
                original_tree(false)
            )
        );
    }

    #[test]
    fn sweeps_orphan_staging_without_marker() {
        let data = Data::new();
        data.stage(RESTORED);

        let outcome = data.apply();

        assert_eq!(
            (outcome, data.tree()),
            (RestoreOutcome::NonePending, original_tree(false))
        );
    }
}

mod rollback {
    use super::*;

    #[test]
    fn returns_original_key_when_restore_dropped_it() {
        let data = rolled_back_with_keys(true, false);

        assert_eq!(data.tree(), original_tree(true));
    }

    #[test]
    fn removes_placed_key_when_original_had_none() {
        let data = rolled_back_with_keys(false, true);

        let mut expected = original_tree(true);
        expected.remove(CREDENTIALS_KEY_FILE_NAME);
        assert_eq!(data.tree(), expected);
    }

    #[test]
    fn names_blocking_path_when_placement_blocked() {
        let data = Data::with_update_state();
        let without_tts: Vec<_> = RESTORED
            .iter()
            .copied()
            .filter(|(path, _)| !path.starts_with("tts/"))
            .collect();
        data.stage(&without_tts);
        data.mark_pending();
        data.journal(placing(), true, true);
        data.snapshot_all();

        let outcome = data.apply();

        let RestoreOutcome::RolledBack {
            reason: RestoreRollback::Failed { error },
        } = outcome
        else {
            panic!("expected a failed rollback, got {outcome:?}");
        };
        assert!(error.contains("tts"), "{error}");
        assert_eq!(data.tree(), original_tree(true));
    }

    #[test]
    fn returns_only_listed_entries_for_category_scoped_restore() {
        let data = Data::with_update_state();
        data.stage(&[("forge.db", b"restored database")]);
        data.mark_pending();
        let journal = json!({
            "format": 1,
            "phase": placing(),
            "staging_dir": data.staging_dir(),
            "snapshot_dir": data.snapshot_dir(),
            "credentials_key": data.key(),
            "original_key": true,
            "staged_entries": ["forge.db", "media"],
            "staged_key": false,
            "categories": ["database", "media"],
        });
        write_file(
            &data.path().join(RESTORE_JOURNAL_FILE),
            journal.to_string().as_bytes(),
        );
        std::fs::create_dir_all(data.snapshot_dir()).unwrap();
        for name in ["forge.db", "forge.db-wal", "media"] {
            std::fs::rename(data.path().join(name), data.snapshot_dir().join(name)).unwrap();
        }
        data.snapshot_key();

        let outcome = data.apply();

        assert!(
            matches!(
                &outcome,
                RestoreOutcome::RolledBack {
                    reason: RestoreRollback::Failed { error }
                } if error.contains("in the way")
            ),
            "{outcome:?}"
        );
        assert_eq!(data.tree(), original_tree(true));
    }
}

mod record_pending_restore {
    use super::*;

    #[tokio::test]
    async fn refuses_while_update_staged() {
        let data = Data::new();

        let recorded = refused_recording(&data, UpdateActivity::Staged).await;

        assert!(matches!(recorded, Err(TransferError::UpdateInProgress)));
        assert!(!restore_pending(data.path()).unwrap());
    }

    #[tokio::test]
    async fn refuses_while_update_in_flight() {
        let data = Data::new();
        write_file(&data.path().join(APPLY_STATE_FILE), b"{}");

        let recorded = refused_recording(&data, UpdateActivity::Idle).await;

        assert!(matches!(recorded, Err(TransferError::UpdateInProgress)));
        assert!(!restore_pending(data.path()).unwrap());
    }

    #[tokio::test]
    async fn refuses_second_restore() {
        let data = Data::new();
        let first = staged_in(data.path()).await;
        let second = staged_in(data.path()).await;
        record_pending_restore(data.path(), &first, UpdateActivity::Idle)
            .await
            .unwrap();
        let marker = std::fs::read(data.path().join(RESTORE_MARKER_FILE)).unwrap();

        let recorded = record_pending_restore(data.path(), &second, UpdateActivity::Idle).await;

        assert!(matches!(
            recorded,
            Err(TransferError::RestoreAlreadyPending)
        ));
        assert_eq!(
            std::fs::read(data.path().join(RESTORE_MARKER_FILE)).unwrap(),
            marker
        );
    }

    #[tokio::test]
    async fn refuses_foreign_staging() {
        let data = Data::new();
        let elsewhere = TempDir::new().unwrap();
        let staged = staged_in(elsewhere.path()).await;

        let recorded = record_pending_restore(data.path(), &staged, UpdateActivity::Idle).await;

        assert!(matches!(recorded, Err(TransferError::ForeignStaging)));
    }

    #[tokio::test]
    async fn applies_at_next_boot() {
        let data = Data::new();
        let staged = staged_in(data.path()).await;
        record_pending_restore(data.path(), &staged, UpdateActivity::Idle)
            .await
            .unwrap();

        let outcome = data.apply();

        assert!(matches!(outcome, RestoreOutcome::Applied { .. }));
        assert_eq!(
            std::fs::read(data.path().join(DATABASE_FILE_NAME)).unwrap(),
            b"restored database"
        );
    }
}
