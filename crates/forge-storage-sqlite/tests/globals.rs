#![expect(clippy::expect_used, reason = "test fixtures")]
use std::sync::Arc;

use forge_storage::{DataProvider, GlobalsRepo, StorageError};
use forge_storage_sqlite::{SqliteBackend, SqliteGlobalsRepo};
use forge_types::Variant;
use rstest::rstest;

use crate::common;
use common::{Sandboxed, TEST_KEY};

async fn setup() -> Sandboxed<SqliteGlobalsRepo> {
    let pools = common::migrated_pools().await;
    pools.map(SqliteGlobalsRepo::new)
}

async fn setup_file_backed() -> (tempfile::TempDir, Sandboxed<Arc<SqliteBackend>>) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let path = dir.path().join("test.sqlite");
    let url = common::sqlite_url(&path);
    let backend = common::sandboxed_backend_at(&url, TEST_KEY)
        .await
        .map(Arc::new);
    (dir, backend)
}

async fn counters_of(repo: &dyn GlobalsRepo, name: &str) -> (u64, u64) {
    let entries = repo.list().await.expect("list");
    let entry = entries.iter().find(|e| e.name == name).expect("entry");
    (entry.reads, entry.writes)
}

mod reads {
    use super::*;

    #[derive(Clone, Copy)]
    enum Uncounted {
        Peek,
        Persisted,
        ExportAll,
    }

    #[rstest]
    #[case::peek(Uncounted::Peek)]
    #[case::persisted(Uncounted::Persisted)]
    #[case::export_all(Uncounted::ExportAll)]
    #[tokio::test]
    async fn are_not_counted_for(#[case] op: Uncounted) {
        let repo = setup().await;
        repo.set("x", Variant::Int(3), true).await.expect("set");

        match op {
            Uncounted::Peek => {
                repo.peek("x").await.expect("peek");
            }
            Uncounted::Persisted => {
                repo.persisted("x").await.expect("persisted");
            }
            Uncounted::ExportAll => {
                repo.export_all().await.expect("export_all");
            }
        }

        assert_eq!(counters_of(&*repo, "x").await.0, 0);
    }

    #[tokio::test]
    async fn counts_concurrent_reads_exactly() {
        let (_dir, backend) = setup_file_backed().await;
        backend
            .globals_repo()
            .set("x", Variant::Int(0), false)
            .await
            .expect("set");

        let mut handles = Vec::with_capacity(100);
        for _ in 0..100 {
            let b = Arc::clone(&backend);
            handles.push(tokio::spawn(async move {
                b.globals_repo().get("x").await.expect("get")
            }));
        }
        for h in handles {
            h.await.expect("task panicked");
        }

        assert_eq!(
            counters_of(backend.globals_repo().as_ref(), "x").await.0,
            100
        );
    }

    #[tokio::test]
    async fn shutdown_flushes_pending_reads() {
        let (dir, backend) = setup_file_backed().await;
        backend
            .globals_repo()
            .set("counted", Variant::Int(1), true)
            .await
            .expect("set");
        backend.globals_repo().get("counted").await.expect("get");
        backend.globals_repo().get("counted").await.expect("get");

        backend.shutdown().await;

        let url = common::sqlite_url(&dir.path().join("test.sqlite"));
        let pool = sqlx::SqlitePool::connect(&url).await.expect("reopen");
        let reads: i64 = sqlx::query_scalar("SELECT reads FROM globals WHERE name = 'counted'")
            .fetch_one(&pool)
            .await
            .expect("row");
        assert_eq!(reads, 2);
    }
}

mod peek {
    use super::*;

    #[tokio::test]
    async fn returns_stored_value() {
        let repo = setup().await;
        repo.set("x", Variant::Int(3), true).await.expect("set");

        assert_eq!(repo.peek("x").await.expect("peek"), Some(Variant::Int(3)));
    }

    #[tokio::test]
    async fn returns_none_when_missing() {
        let repo = setup().await;

        assert_eq!(repo.peek("absent").await.expect("peek"), None);
    }
}

mod set {
    use super::*;

    #[tokio::test]
    async fn set_counts_writes() {
        let repo = setup().await;
        repo.set("x", Variant::Bool(false), false)
            .await
            .expect("set 1");
        repo.set("x", Variant::Bool(true), false)
            .await
            .expect("set 2");

        assert_eq!(counters_of(&*repo, "x").await.1, 2);
    }

    #[tokio::test]
    async fn set_overwrites_existing_value() {
        let repo = setup().await;
        repo.set("key", Variant::Int(1), true).await.expect("set 1");
        repo.set("key", Variant::Int(2), true).await.expect("set 2");
        let got = repo.get("key").await.expect("get");
        assert_eq!(got, Some(Variant::Int(2)));
    }

    #[rstest]
    #[case::persisted(true)]
    #[case::ephemeral(false)]
    #[tokio::test]
    async fn lists_configured_persisted_flag(#[case] flag: bool) {
        let repo = setup().await;
        repo.set("k", Variant::Int(1), flag).await.expect("set");

        let entries = repo.list().await.expect("list");
        let entry = entries.iter().find(|e| e.name == "k").expect("entry");
        assert_eq!(entry.persisted, flag);
    }

    #[tokio::test]
    async fn promotes_persisted_flag_of_existing_global() {
        let repo = setup().await;
        repo.set("k", Variant::Int(0), false).await.expect("set 1");
        repo.set("k", Variant::Int(1), true).await.expect("set 2");

        assert_eq!(repo.persisted("k").await.expect("persisted"), Some(true));
    }
}

mod incr {
    use super::*;

    #[tokio::test]
    async fn incr_counts_writes() {
        let repo = setup().await;
        repo.set("n", Variant::Int(0), false).await.expect("set");
        repo.incr("n", 1).await.expect("incr 1");
        repo.incr("n", 1).await.expect("incr 2");
        assert_eq!(counters_of(&*repo, "n").await.1, 3);
    }

    #[tokio::test]
    async fn saturates_at_i64_max() {
        let repo = setup().await;
        repo.set("n", Variant::Int(i64::MAX - 1), false)
            .await
            .expect("set");

        let at_max = repo.incr("n", 5).await.expect("incr");
        let still_max = repo.incr("n", 1).await.expect("incr again");

        assert_eq!(
            (at_max, still_max, repo.get("n").await.expect("get")),
            (
                Variant::Int(i64::MAX),
                Variant::Int(i64::MAX),
                Some(Variant::Int(i64::MAX))
            )
        );
    }

    #[tokio::test]
    async fn loses_no_concurrent_updates() {
        let (_dir, backend) = setup_file_backed().await;
        backend
            .globals_repo()
            .set("counter", Variant::Int(0), false)
            .await
            .expect("set");

        let mut handles = Vec::with_capacity(50);
        for _ in 0..50 {
            let b = Arc::clone(&backend);
            handles.push(tokio::spawn(async move {
                b.globals_repo().incr("counter", 1).await.expect("incr")
            }));
        }
        for h in handles {
            h.await.expect("task panicked");
        }

        assert_eq!(
            backend.globals_repo().get("counter").await.expect("get"),
            Some(Variant::Int(50))
        );
    }
}

#[tokio::test]
async fn list_skips_undecodable_row() {
    let pools = common::migrated_pools().await;
    let repo = SqliteGlobalsRepo::new(pools.clone());
    repo.set("good", Variant::Int(1), true).await.expect("set");
    sqlx::query(
        "INSERT INTO globals (name, value, type_tag, persisted, created_at, last_modified)
         VALUES ('corrupt', 'not json', 'int', 1, 0, 0)",
    )
    .execute(pools.writer())
    .await
    .expect("insert corrupt row");

    let names: Vec<String> = repo
        .list()
        .await
        .expect("list survives corrupt row")
        .into_iter()
        .map(|e| e.name)
        .collect();

    assert_eq!(names, vec!["good".to_string()]);
}

mod export_all {
    use super::*;

    #[tokio::test]
    async fn returns_empty_when_no_globals() {
        let repo = setup().await;
        let result = repo.export_all().await.expect("export_all");
        assert!(result.is_empty());
    }

    #[tokio::test]
    async fn returns_globals_sorted_by_name() {
        let repo = setup().await;
        repo.set("gamma", Variant::Int(3), false)
            .await
            .expect("set gamma");
        repo.set("alpha", Variant::String("hello".into()), true)
            .await
            .expect("set alpha");
        repo.set("beta", Variant::Bool(true), true)
            .await
            .expect("set beta");

        let exported: Vec<(String, Variant, bool)> = repo
            .export_all()
            .await
            .expect("export_all")
            .into_iter()
            .map(|e| (e.name, e.value, e.persisted))
            .collect();

        assert_eq!(
            exported,
            vec![
                ("alpha".to_owned(), Variant::String("hello".into()), true),
                ("beta".to_owned(), Variant::Bool(true), true),
                ("gamma".to_owned(), Variant::Int(3), false),
            ]
        );
    }

    #[tokio::test]
    async fn includes_access_counts() {
        let repo = setup().await;
        repo.set("tracked", Variant::Int(0), true)
            .await
            .expect("set");
        repo.set("tracked", Variant::Int(1), true)
            .await
            .expect("set again");
        for _ in 0..3 {
            repo.get("tracked").await.expect("get");
        }

        let exports = repo.export_all().await.expect("export_all");
        let entry = exports.iter().find(|e| e.name == "tracked").expect("entry");
        assert_eq!((entry.writes, entry.reads), (2, 3));
    }
}

mod rename_and_set {
    use super::*;

    const REFUSE_VALUE_WRITES: &str =
        "CREATE TRIGGER refuse_value_write BEFORE UPDATE OF value ON globals
         BEGIN SELECT RAISE(ABORT, 'value write refused'); END";

    #[tokio::test]
    async fn moves_name_storing_new_value_with_flag() {
        let pools = common::migrated_pools().await;
        let repo = SqliteGlobalsRepo::new((*pools).clone());
        repo.set("old", Variant::Int(1), true).await.expect("set");

        repo.rename_and_set("old", "new", Variant::Int(2), false)
            .await
            .expect("rename and set");

        assert_eq!(
            (
                repo.get("old").await.expect("get old"),
                repo.get("new").await.expect("get new"),
                repo.persisted("new").await.expect("persisted")
            ),
            (None, Some(Variant::Int(2)), Some(false))
        );
    }

    #[tokio::test]
    async fn updates_value_when_name_unchanged() {
        let pools = common::migrated_pools().await;
        let repo = SqliteGlobalsRepo::new((*pools).clone());
        repo.set("same", Variant::Int(1), true).await.expect("set");

        repo.rename_and_set("same", "same", Variant::Int(2), true)
            .await
            .expect("rename and set");

        assert_eq!(repo.get("same").await.expect("get"), Some(Variant::Int(2)));
    }

    #[tokio::test]
    async fn keeps_old_global_when_value_write_fails() {
        let pools = common::migrated_pools().await;
        let repo = SqliteGlobalsRepo::new((*pools).clone());
        repo.set("old", Variant::Int(1), true).await.expect("set");
        sqlx::query(REFUSE_VALUE_WRITES)
            .execute(pools.writer())
            .await
            .expect("refusal trigger");

        let outcome = repo
            .rename_and_set("old", "new", Variant::Int(2), false)
            .await;

        assert_eq!(
            (
                outcome.is_err(),
                repo.get("old").await.expect("get old"),
                repo.persisted("old").await.expect("persisted"),
                repo.get("new").await.expect("get new")
            ),
            (true, Some(Variant::Int(1)), Some(true), None)
        );
    }

    fn is_name_collision(error: &StorageError) -> bool {
        matches!(error, StorageError::NameCollision { .. })
    }

    fn is_not_found(error: &StorageError) -> bool {
        matches!(error, StorageError::NotFound { .. })
    }

    #[rstest]
    #[case::taken_name("old", "taken", is_name_collision as fn(&StorageError) -> bool)]
    #[case::missing_source("gone", "fresh", is_not_found as fn(&StorageError) -> bool)]
    #[tokio::test]
    async fn refuses_without_writing(
        #[case] from: &str,
        #[case] to: &str,
        #[case] expected: fn(&StorageError) -> bool,
    ) {
        let pools = common::migrated_pools().await;
        let repo = SqliteGlobalsRepo::new((*pools).clone());
        repo.set("old", Variant::Int(1), true).await.expect("set");
        repo.set("taken", Variant::Int(7), true).await.expect("set");

        let refused = repo
            .rename_and_set(from, to, Variant::Int(2), true)
            .await
            .expect_err("refused");

        assert_eq!(
            (
                expected(&refused),
                repo.get("old").await.expect("get old"),
                repo.get("taken").await.expect("get taken"),
                repo.get("fresh").await.expect("get fresh")
            ),
            (true, Some(Variant::Int(1)), Some(Variant::Int(7)), None)
        );
    }

    #[tokio::test]
    async fn carries_unflushed_reads() {
        let pools = common::migrated_pools().await;
        let repo = SqliteGlobalsRepo::new((*pools).clone());
        repo.set("old", Variant::Int(1), true).await.expect("set");
        repo.get("old").await.expect("get");

        repo.rename_and_set("old", "new", Variant::Int(2), true)
            .await
            .expect("rename and set");

        let reads: Vec<(String, u64)> = repo
            .list()
            .await
            .expect("list")
            .into_iter()
            .map(|entry| (entry.name, entry.reads))
            .collect();
        assert_eq!(reads, vec![("new".to_owned(), 1)]);
    }
}
