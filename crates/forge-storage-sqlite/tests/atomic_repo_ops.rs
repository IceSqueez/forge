#![expect(clippy::expect_used, reason = "test fixtures")]
use std::sync::Arc;

use forge_storage::{DataProvider, GlobalsRepo, StorageError, UserGlobalKey, UserGlobalsRepo};
use forge_storage_sqlite::SqliteBackend;
use forge_types::{Action, SubActionConfig, SubActionStep, Variant};
use rstest::rstest;

use crate::common;
use common::{Sandboxed, TEST_KEY};

const WRITERS: usize = 40;

async fn file_backed() -> (tempfile::TempDir, Sandboxed<Arc<SqliteBackend>>) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let url = common::sqlite_url(&dir.path().join("atomic.sqlite"));
    let backend = common::sandboxed_backend_at(&url, TEST_KEY)
        .await
        .map(Arc::new);
    (dir, backend)
}

fn globals(backend: &SqliteBackend) -> Arc<dyn GlobalsRepo> {
    backend.globals_repo()
}

fn users(backend: &SqliteBackend) -> Arc<dyn UserGlobalsRepo> {
    backend.user_globals_repo()
}

fn ints(values: &[i64]) -> Variant {
    Variant::Array(values.iter().copied().map(Variant::Int).collect())
}

fn type_mismatch_of(err: &StorageError) -> Option<&str> {
    match err {
        StorageError::TypeMismatch { actual, .. } => Some(actual.as_str()),
        _ => None,
    }
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

mod array_append {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn keeps_every_item_under_concurrency() {
        let (_dir, backend) = file_backed().await;
        let handles: Vec<_> = (0..WRITERS as i64)
            .map(|i| {
                let b = Arc::clone(&backend);
                tokio::spawn(async move {
                    globals(&b)
                        .array_append("queue", Variant::Int(i), None)
                        .await
                        .expect("append")
                })
            })
            .collect();
        let mut lengths = Vec::new();
        for h in handles {
            lengths.push(h.await.expect("task"));
        }

        lengths.sort_unstable();
        assert_eq!(lengths, (1..=WRITERS).collect::<Vec<_>>());
        let Some(Variant::Array(items)) = globals(&backend).get("queue").await.expect("get") else {
            panic!("queue must be an array");
        };
        let mut got: Vec<i64> = items
            .iter()
            .map(|v| match v {
                Variant::Int(i) => *i,
                other => panic!("unexpected item {other:?}"),
            })
            .collect();
        got.sort_unstable();
        assert_eq!(got, (0..WRITERS as i64).collect::<Vec<_>>());
    }

    #[rstest]
    #[case::at_limit(Some(4), vec![1, 2, 3, 4])]
    #[case::one_over_limit(Some(3), vec![2, 3, 4])]
    #[case::limit_of_one(Some(1), vec![4])]
    #[case::unbounded(None, vec![1, 2, 3, 4])]
    #[tokio::test]
    async fn drops_oldest_items_past_limit(
        #[case] max_len: Option<usize>,
        #[case] expected: Vec<i64>,
    ) {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .set("q", ints(&[1, 2, 3]), false)
            .await
            .expect("seed");

        let len = globals(&backend)
            .array_append("q", Variant::Int(4), max_len)
            .await
            .expect("append");

        assert_eq!(
            (len, globals(&backend).get("q").await.expect("get")),
            (expected.len(), Some(ints(&expected)))
        );
    }

    #[tokio::test]
    async fn creates_session_array_when_absent() {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .array_append("fresh", Variant::Int(1), None)
            .await
            .expect("append fresh");

        assert_eq!(
            (
                globals(&backend).get("fresh").await.expect("get"),
                globals(&backend).persisted("fresh").await.expect("flag"),
            ),
            (Some(ints(&[1])), Some(false))
        );
    }

    #[tokio::test]
    async fn keeps_persisted_flag_of_existing_global() {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .set("kept", ints(&[1]), true)
            .await
            .expect("seed");
        globals(&backend)
            .array_append("kept", Variant::Int(2), None)
            .await
            .expect("append kept");

        assert_eq!(
            globals(&backend).persisted("kept").await.expect("flag"),
            Some(true)
        );
    }
}

mod array_ops {
    use super::*;

    #[derive(Clone, Copy)]
    enum ArrayOp {
        Append,
        Remove,
    }

    #[rstest]
    #[case::append(ArrayOp::Append)]
    #[case::remove(ArrayOp::Remove)]
    #[tokio::test]
    async fn reject_non_array_global_without_touching_it(#[case] op: ArrayOp) {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .set("s", text("text"), false)
            .await
            .expect("seed");
        let expected_tag = text("").type_tag().to_string();

        let err = match op {
            ArrayOp::Append => globals(&backend)
                .array_append("s", Variant::Int(1), None)
                .await
                .map(|_| ()),
            ArrayOp::Remove => globals(&backend)
                .array_remove("s", &Variant::Int(1), false)
                .await
                .map(|_| ()),
        }
        .unwrap_err();

        assert_eq!(
            (
                type_mismatch_of(&err),
                globals(&backend).get("s").await.expect("get"),
            ),
            (Some(expected_tag.as_str()), Some(text("text")))
        );
    }

    #[derive(Clone, Copy)]
    enum AbsentOp {
        ArrayRemove,
        Toggle,
    }

    #[rstest]
    #[case::array_remove(AbsentOp::ArrayRemove)]
    #[case::toggle(AbsentOp::Toggle)]
    #[tokio::test]
    async fn return_not_found_for_absent_global(#[case] op: AbsentOp) {
        let (_dir, backend) = file_backed().await;

        let err = match op {
            AbsentOp::ArrayRemove => globals(&backend)
                .array_remove("ghost", &Variant::Int(1), false)
                .await
                .map(|_| ()),
            AbsentOp::Toggle => globals(&backend).toggle("ghost").await.map(|_| ()),
        }
        .unwrap_err();

        assert!(matches!(err, StorageError::NotFound { .. }), "{err:?}");
    }
}

mod array_remove {
    use super::*;

    #[rstest]
    #[case::first_only(false, vec![2, 1, 1])]
    #[case::every_match(true, vec![2])]
    #[tokio::test]
    async fn drops_matches(#[case] remove_all: bool, #[case] expected: Vec<i64>) {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .set("a", ints(&[1, 2, 1, 1]), false)
            .await
            .expect("seed");

        let len = globals(&backend)
            .array_remove("a", &Variant::Int(1), remove_all)
            .await
            .expect("remove");

        assert_eq!(
            (len, globals(&backend).get("a").await.expect("get")),
            (expected.len(), Some(ints(&expected)))
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn removes_each_item_once_under_concurrency() {
        let (_dir, backend) = file_backed().await;
        let all: Vec<i64> = (0..WRITERS as i64).collect();
        globals(&backend)
            .set("pool", ints(&all), false)
            .await
            .expect("seed");

        let handles: Vec<_> = all
            .iter()
            .map(|i| {
                let b = Arc::clone(&backend);
                let item = Variant::Int(*i);
                tokio::spawn(async move {
                    globals(&b)
                        .array_remove("pool", &item, false)
                        .await
                        .expect("remove")
                })
            })
            .collect();
        for h in handles {
            h.await.expect("task");
        }

        assert_eq!(
            globals(&backend).get("pool").await.expect("get"),
            Some(ints(&[]))
        );
    }
}

mod toggle {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serializes_concurrent_toggles() {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .set("flag", Variant::Bool(false), true)
            .await
            .expect("seed");

        let handles: Vec<_> = (0..WRITERS)
            .map(|_| {
                let b = Arc::clone(&backend);
                tokio::spawn(async move { globals(&b).toggle("flag").await.expect("toggle") })
            })
            .collect();
        let mut turned_on = 0;
        for h in handles {
            if h.await.expect("task") {
                turned_on += 1;
            }
        }

        assert_eq!(
            (turned_on, globals(&backend).get("flag").await.expect("get")),
            (WRITERS / 2, Some(Variant::Bool(false)))
        );
    }

    #[tokio::test]
    async fn keeps_persisted_flag() {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .set("flag", Variant::Bool(false), true)
            .await
            .expect("seed");
        globals(&backend).toggle("flag").await.expect("toggle");

        assert_eq!(
            globals(&backend).persisted("flag").await.expect("flag"),
            Some(true)
        );
    }

    #[tokio::test]
    async fn rejects_non_bool_global_naming_type() {
        let (_dir, backend) = file_backed().await;
        globals(&backend)
            .set("n", Variant::Int(1), false)
            .await
            .expect("seed");
        let expected_tag = Variant::Int(0).type_tag().to_string();

        let err = globals(&backend).toggle("n").await.unwrap_err();

        assert_eq!(
            (
                type_mismatch_of(&err),
                globals(&backend).get("n").await.expect("get"),
            ),
            (Some(expected_tag.as_str()), Some(Variant::Int(1)))
        );
    }
}

mod user_globals_incr {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sums_concurrent_increments_exactly() {
        let (_dir, backend) = file_backed().await;
        let handles: Vec<_> = (0..WRITERS)
            .map(|_| {
                let b = Arc::clone(&backend);
                tokio::spawn(async move {
                    users(&b)
                        .incr(&UserGlobalKey::for_login("bc", "viewer", "points"), 5)
                        .await
                        .expect("incr")
                })
            })
            .collect();
        for h in handles {
            h.await.expect("task");
        }

        let got = users(&backend)
            .get(&UserGlobalKey::for_login("bc", "viewer", "points"))
            .await
            .expect("get");
        assert_eq!(got, Some(Variant::Int(5 * WRITERS as i64)));
    }

    #[rstest]
    #[case::absent(None, 3, Variant::Int(3))]
    #[case::saturates_at_max(Some(Variant::Int(i64::MAX - 1)), 5, Variant::Int(i64::MAX))]
    #[case::saturates_at_min(Some(Variant::Int(i64::MIN + 1)), -5, Variant::Int(i64::MIN))]
    #[case::float(Some(Variant::Float(1.5)), 2, Variant::Float(3.5))]
    #[tokio::test]
    async fn stores_sum_by_stored_kind(
        #[case] seed: Option<Variant>,
        #[case] amount: i64,
        #[case] expected: Variant,
    ) {
        let (_dir, backend) = file_backed().await;
        let key = UserGlobalKey::for_login("bc", "u", "v");
        if let Some(seed) = seed {
            users(&backend).set(&key, seed).await.expect("seed");
        }
        users(&backend).incr(&key, amount).await.expect("incr");

        assert_eq!(
            users(&backend).get(&key).await.expect("get"),
            Some(expected)
        );
    }

    #[tokio::test]
    async fn rejects_non_numeric_value_with_type_mismatch() {
        let (_dir, backend) = file_backed().await;
        let key = UserGlobalKey::for_login("bc", "u", "rank");
        users(&backend).set(&key, text("gold")).await.expect("seed");

        let err = users(&backend).incr(&key, 1).await.unwrap_err();

        assert!(type_mismatch_of(&err).is_some(), "{err:?}");
    }
}

mod action_enabled {
    use super::*;

    async fn seeded_action(backend: &SqliteBackend) -> Action {
        let action = common::action_named("original", common::default_queue_id(backend).await);
        backend.action_repo().save(&action).await.expect("save");
        action
    }

    fn edited(action: &Action, round: usize) -> Action {
        let mut next = action.clone();
        next.name = format!("edited {round}");
        next.sub_actions = vec![SubActionStep {
            kind_id: format!("core.log.write.{round}"),
            config: SubActionConfig::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }];
        next
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn keeps_concurrent_editor_save() {
        let (_dir, backend) = file_backed().await;
        let action = seeded_action(&backend).await;
        let repo = backend.action_repo();

        for round in 0..WRITERS {
            let edit = edited(&action, round);
            let (toggle_repo, set_repo, save_repo) = (repo.clone(), repo.clone(), repo.clone());
            let id = action.id;
            let (toggled, set, saved) = tokio::join!(
                tokio::spawn(async move { toggle_repo.toggle_enabled(id).await }),
                tokio::spawn(async move { set_repo.set_enabled(id, round % 2 == 0).await }),
                tokio::spawn(async move { save_repo.save(&edit).await }),
            );
            toggled.expect("task").expect("toggle");
            set.expect("task").expect("set");
            saved.expect("task").expect("save");

            let stored = repo.get(action.id).await.expect("get").expect("row");
            assert_eq!(stored.name, format!("edited {round}"), "round {round}");
            assert_eq!(
                stored.sub_actions[0].kind_id,
                format!("core.log.write.{round}"),
                "round {round}"
            );
        }
    }

    #[tokio::test]
    async fn toggle_returns_none_for_archived_action() {
        let (_dir, backend) = file_backed().await;
        let repo = backend.action_repo();
        let archived = seeded_action(&backend).await;
        repo.archive(archived.id).await.expect("archive");

        assert_eq!(
            repo.toggle_enabled(archived.id).await.expect("toggle"),
            None
        );
    }

    #[tokio::test]
    async fn toggle_stores_new_state() {
        let (_dir, backend) = file_backed().await;
        let repo = backend.action_repo();
        let action = seeded_action(&backend).await;
        repo.toggle_enabled(action.id).await.expect("toggle");

        assert!(
            !repo
                .get(action.id)
                .await
                .expect("get")
                .expect("row")
                .enabled
        );
    }

    #[tokio::test]
    async fn set_returns_true_when_state_already_matches() {
        let (_dir, backend) = file_backed().await;
        let repo = backend.action_repo();
        let action = seeded_action(&backend).await;
        repo.set_enabled(action.id, false).await.expect("set");

        assert!(repo.set_enabled(action.id, false).await.expect("set again"));
    }

    #[tokio::test]
    async fn set_stores_requested_state() {
        let (_dir, backend) = file_backed().await;
        let repo = backend.action_repo();
        let action = seeded_action(&backend).await;
        repo.set_enabled(action.id, false).await.expect("set");

        assert!(
            !repo
                .get(action.id)
                .await
                .expect("get")
                .expect("row")
                .enabled
        );
    }
}
