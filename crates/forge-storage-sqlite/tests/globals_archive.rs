#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{GlobalsRepo, StorageError};
use forge_storage_sqlite::SqliteGlobalsRepo;
use forge_types::Variant;
use rstest::rstest;

use crate::common;

const NAME: &str = "counter";

async fn setup() -> common::Sandboxed<SqliteGlobalsRepo> {
    let pools = common::migrated_pools().await;
    pools.map(SqliteGlobalsRepo::new)
}

#[derive(Clone, Copy)]
enum Prior {
    Unknown,
    Live,
    Archived,
    Restored,
}

async fn global_in(prior: Prior) -> common::Sandboxed<SqliteGlobalsRepo> {
    let repo = setup().await;
    if let Prior::Unknown = prior {
        return repo;
    }
    repo.set(NAME, Variant::Int(1), true).await.expect("set");
    if matches!(prior, Prior::Archived | Prior::Restored) {
        repo.archive(NAME).await.expect("archive");
    }
    if let Prior::Restored = prior {
        repo.restore(NAME).await.expect("restore");
    }
    repo
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Surface {
    Get,
    Persisted,
    List,
}

async fn visible(repo: &SqliteGlobalsRepo, surface: Surface) -> bool {
    match surface {
        Surface::Get => repo.get(NAME).await.expect("get").is_some(),
        Surface::Persisted => repo.persisted(NAME).await.expect("persisted").is_some(),
        Surface::List => repo
            .list()
            .await
            .expect("list")
            .iter()
            .any(|entry| entry.name == NAME),
    }
}

mod archive {
    use super::*;

    #[rstest]
    #[case::unknown(Prior::Unknown, false)]
    #[case::live(Prior::Live, true)]
    #[case::already_archived(Prior::Archived, false)]
    #[tokio::test]
    async fn returns_whether_global_was_live(#[case] prior: Prior, #[case] expected: bool) {
        let repo = global_in(prior).await;

        assert_eq!(repo.archive(NAME).await.expect("archive"), expected);
    }

    #[tokio::test]
    async fn hides_global_from() {
        let repo = global_in(Prior::Archived).await;

        let mut seen = Vec::new();
        for surface in [Surface::Get, Surface::Persisted, Surface::List] {
            seen.push((surface, visible(&repo, surface).await));
        }

        assert_eq!(
            seen,
            [Surface::Get, Surface::Persisted, Surface::List].map(|surface| (surface, false))
        );
    }

    #[tokio::test]
    async fn lists_global_in_archived() {
        let repo = global_in(Prior::Archived).await;

        let archived = repo.list_archived().await.expect("list_archived");

        assert_eq!(
            archived.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec![NAME]
        );
    }
}

mod restore {
    use super::*;

    #[rstest]
    #[case::unknown(Prior::Unknown, false)]
    #[case::never_archived(Prior::Live, false)]
    #[case::archived(Prior::Archived, true)]
    #[case::already_restored(Prior::Restored, false)]
    #[tokio::test]
    async fn returns_whether_global_was_archived(#[case] prior: Prior, #[case] expected: bool) {
        let repo = global_in(prior).await;

        assert_eq!(repo.restore(NAME).await.expect("restore"), expected);
    }

    #[tokio::test]
    async fn shows_global_in() {
        let repo = global_in(Prior::Restored).await;

        let mut seen = Vec::new();
        for surface in [Surface::Get, Surface::List] {
            seen.push((surface, visible(&repo, surface).await));
        }

        assert_eq!(
            seen,
            [Surface::Get, Surface::List].map(|surface| (surface, true))
        );
    }
}

#[tokio::test]
async fn set_restores_archived_global_with_new_value() {
    let repo = global_in(Prior::Archived).await;

    repo.set(NAME, Variant::Int(99), true)
        .await
        .expect("set on archived name");

    assert_eq!(
        (
            repo.get(NAME).await.expect("get"),
            visible(&repo, Surface::List).await,
        ),
        (Some(Variant::Int(99)), true)
    );
}

#[tokio::test]
async fn incr_returns_not_found_when_archived() {
    let repo = global_in(Prior::Archived).await;

    let err = repo.incr(NAME, 5).await.expect_err("must fail");

    assert!(matches!(err, StorageError::NotFound { .. }), "{err:?}");
}
