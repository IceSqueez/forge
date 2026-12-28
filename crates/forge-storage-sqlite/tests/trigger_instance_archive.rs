#![expect(clippy::expect_used, reason = "test fixtures")]

use forge_storage::{DataProvider, StorageError};
use forge_storage_sqlite::SqliteBackend;
use forge_types::{ActionId, TriggerInstanceId};
use rstest::rstest;

use crate::common;
use common::{insert_action, setup, trigger_instance};

#[derive(Clone, Copy)]
enum Prior {
    Unknown,
    Live,
    Archived,
    Restored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveRead {
    Get,
    ListAll,
    ListUserDefined,
    ListForAction,
}

async fn instance_in(backend: &SqliteBackend, prior: Prior) -> TriggerInstanceId {
    if let Prior::Unknown = prior {
        return TriggerInstanceId::new();
    }
    let repo = backend.trigger_instance_repo();
    let instance = trigger_instance("twitch.chat.command", "Trigger", true);
    repo.save(&instance).await.expect("save");
    if matches!(prior, Prior::Archived | Prior::Restored) {
        repo.archive(instance.id).await.expect("archive");
    }
    if let Prior::Restored = prior {
        repo.restore(instance.id).await.expect("restore");
    }
    instance.id
}

async fn linked_instance_in(
    backend: &SqliteBackend,
    prior: Prior,
) -> (ActionId, TriggerInstanceId) {
    let repo = backend.trigger_instance_repo();
    let action_id = insert_action(backend, "host action").await;
    let instance = trigger_instance("twitch.chat.command", "Linked", true);
    repo.save(&instance).await.expect("save");
    repo.link_action_at(action_id, instance.id, 0)
        .await
        .expect("link");
    if matches!(prior, Prior::Archived | Prior::Restored) {
        repo.archive(instance.id).await.expect("archive");
    }
    if let Prior::Restored = prior {
        repo.restore(instance.id).await.expect("restore");
    }
    (action_id, instance.id)
}

async fn visible_in(
    backend: &SqliteBackend,
    read: LiveRead,
    action_id: ActionId,
    id: TriggerInstanceId,
) -> bool {
    let repo = backend.trigger_instance_repo();
    let listed = match read {
        LiveRead::Get => return repo.get(id).await.expect("get").is_some(),
        LiveRead::ListAll => repo.list_all().await.expect("list_all"),
        LiveRead::ListUserDefined => repo.list_user_defined().await.expect("list_user_defined"),
        LiveRead::ListForAction => repo
            .list_for_action(action_id)
            .await
            .expect("list_for_action"),
    };
    listed.iter().any(|instance| instance.id == id)
}

async fn archived_ids(backend: &SqliteBackend) -> Vec<TriggerInstanceId> {
    backend
        .trigger_instance_repo()
        .list_archived()
        .await
        .expect("list_archived")
        .into_iter()
        .map(|instance| instance.id)
        .collect()
}

async fn shared_by_live_and_archived_action(
    backend: &SqliteBackend,
) -> (ActionId, TriggerInstanceId) {
    let repo = backend.trigger_instance_repo();
    let live = insert_action(backend, "live user").await;
    let archived = insert_action(backend, "archived user").await;
    let instance = trigger_instance("twitch.chat.command", "Shared", true);
    repo.save(&instance).await.expect("save");
    repo.link_action_at(live, instance.id, 0)
        .await
        .expect("link live");
    repo.link_action_at(archived, instance.id, 1)
        .await
        .expect("link archived");
    backend
        .action_repo()
        .archive(archived)
        .await
        .expect("archive action");
    (live, instance.id)
}

mod archive {
    use super::*;

    #[rstest]
    #[case::unknown(Prior::Unknown, false)]
    #[case::live(Prior::Live, true)]
    #[case::already_archived(Prior::Archived, false)]
    #[tokio::test]
    async fn returns_whether_instance_was_live(#[case] prior: Prior, #[case] expected: bool) {
        let backend = setup().await;
        let id = instance_in(&backend, prior).await;

        assert_eq!(
            backend
                .trigger_instance_repo()
                .archive(id)
                .await
                .expect("archive"),
            expected
        );
    }

    #[tokio::test]
    async fn hides_instance_from() {
        let backend = setup().await;
        let (action_id, id) = linked_instance_in(&backend, Prior::Archived).await;

        let mut seen = Vec::new();
        for read in [
            LiveRead::Get,
            LiveRead::ListAll,
            LiveRead::ListUserDefined,
            LiveRead::ListForAction,
        ] {
            seen.push((read, visible_in(&backend, read, action_id, id).await));
        }

        assert_eq!(
            seen,
            [
                LiveRead::Get,
                LiveRead::ListAll,
                LiveRead::ListUserDefined,
                LiveRead::ListForAction
            ]
            .map(|read| (read, false))
        );
    }

    #[tokio::test]
    async fn lists_instance_as_archived() {
        let backend = setup().await;
        let id = instance_in(&backend, Prior::Archived).await;

        assert_eq!(archived_ids(&backend).await, vec![id]);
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
    async fn returns_whether_instance_was_archived(#[case] prior: Prior, #[case] expected: bool) {
        let backend = setup().await;
        let id = instance_in(&backend, prior).await;

        assert_eq!(
            backend
                .trigger_instance_repo()
                .restore(id)
                .await
                .expect("restore"),
            expected
        );
    }

    #[tokio::test]
    async fn shows_instance_in() {
        let backend = setup().await;
        let (action_id, id) = linked_instance_in(&backend, Prior::Restored).await;

        let mut seen = Vec::new();
        for read in [
            LiveRead::Get,
            LiveRead::ListAll,
            LiveRead::ListUserDefined,
            LiveRead::ListForAction,
        ] {
            seen.push((read, visible_in(&backend, read, action_id, id).await));
        }

        assert_eq!(
            seen,
            [
                LiveRead::Get,
                LiveRead::ListAll,
                LiveRead::ListUserDefined,
                LiveRead::ListForAction
            ]
            .map(|read| (read, true))
        );
    }

    #[tokio::test]
    async fn removes_instance_from_archived_list() {
        let backend = setup().await;
        instance_in(&backend, Prior::Restored).await;

        assert!(archived_ids(&backend).await.is_empty());
    }
}

mod delete {
    use super::*;

    #[tokio::test]
    async fn removes_instance_used_only_by_archived_actions() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "archived user").await;
        let instance = trigger_instance("twitch.chat.command", "Referenced", true);
        repo.save(&instance).await.expect("save");
        repo.link_action_at(action_id, instance.id, 0)
            .await
            .expect("link");
        backend
            .action_repo()
            .archive(action_id)
            .await
            .expect("archive action");

        let deleted = repo.delete(instance.id).await.expect("delete");

        assert_eq!(
            (deleted, repo.get(instance.id).await.expect("get")),
            (true, None)
        );
    }

    #[tokio::test]
    async fn refuses_instance_used_by_live_action() {
        let backend = setup().await;
        let (_, id) = shared_by_live_and_archived_action(&backend).await;

        let refused = backend.trigger_instance_repo().delete(id).await;

        assert!(
            matches!(refused, Err(StorageError::ReferenceBlock { .. })),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn keeps_instance_when_refused() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let (_, id) = shared_by_live_and_archived_action(&backend).await;

        repo.delete(id).await.expect_err("delete must be refused");

        assert!(repo.get(id).await.expect("get").is_some());
    }

    #[tokio::test]
    async fn refusal_counts_only_live_users() {
        let backend = setup().await;
        let (_, id) = shared_by_live_and_archived_action(&backend).await;

        let refused = backend.trigger_instance_repo().delete(id).await;

        let Err(StorageError::ReferenceBlock {
            used_in_count,
            sample_action_names,
        }) = refused
        else {
            panic!("expected ReferenceBlock, got {refused:?}");
        };
        assert_eq!(
            (used_in_count, sample_action_names),
            (1, vec!["live user".to_owned()])
        );
    }
}

mod actions_using {
    use super::*;

    #[tokio::test]
    async fn excludes_archived_actions() {
        let backend = setup().await;
        let (live, id) = shared_by_live_and_archived_action(&backend).await;

        assert_eq!(
            backend
                .trigger_instance_repo()
                .actions_using(id)
                .await
                .expect("actions_using"),
            vec![live]
        );
    }
}
