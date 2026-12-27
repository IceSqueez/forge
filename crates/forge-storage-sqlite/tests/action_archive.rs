#![expect(clippy::expect_used, reason = "test fixtures")]

use forge_storage::DataProvider;
use forge_storage_sqlite::SqliteBackend;
use forge_types::ActionId;
use rstest::rstest;

use crate::common;
use common::{insert_action, setup};

#[derive(Clone, Copy)]
enum Prior {
    Unknown,
    Live,
    Archived,
    Restored,
}

async fn action_in(backend: &SqliteBackend, prior: Prior) -> ActionId {
    if let Prior::Unknown = prior {
        return ActionId::new();
    }
    let repo = backend.action_repo();
    let id = insert_action(backend, "greet").await;
    if matches!(prior, Prior::Archived | Prior::Restored) {
        repo.archive(id).await.expect("archive");
    }
    if let Prior::Restored = prior {
        repo.restore(id).await.expect("restore");
    }
    id
}

mod archive {
    use super::*;

    #[rstest]
    #[case::unknown(Prior::Unknown, false)]
    #[case::live(Prior::Live, true)]
    #[case::already_archived(Prior::Archived, false)]
    #[tokio::test]
    async fn returns_whether_action_was_live(#[case] prior: Prior, #[case] expected: bool) {
        let backend = setup().await;
        let repo = backend.action_repo();
        let id = action_in(&backend, prior).await;

        assert_eq!(repo.archive(id).await.expect("archive"), expected);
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
    async fn returns_whether_action_was_archived(#[case] prior: Prior, #[case] expected: bool) {
        let backend = setup().await;
        let repo = backend.action_repo();
        let id = action_in(&backend, prior).await;

        assert_eq!(repo.restore(id).await.expect("restore"), expected);
    }

    #[tokio::test]
    async fn shows_action_in_get() {
        let backend = setup().await;
        let repo = backend.action_repo();
        let id = action_in(&backend, Prior::Restored).await;

        assert!(repo.get(id).await.expect("get").is_some());
    }

    #[tokio::test]
    async fn shows_action_in_list() {
        let backend = setup().await;
        let repo = backend.action_repo();
        let id = action_in(&backend, Prior::Restored).await;

        assert!(repo.list().await.expect("list").iter().any(|a| a.id == id));
    }
}
