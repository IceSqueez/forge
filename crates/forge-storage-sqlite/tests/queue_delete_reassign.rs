#![expect(clippy::unwrap_used, reason = "test fixtures")]
use forge_storage::{ActionRepo, QueueRepo, StorageError};
use forge_storage_sqlite::{SqliteActionRepo, SqlitePools, SqliteQueueRepo};
use forge_types::{ActionId, DEFAULT_QUEUE_ID, Queue, QueueId};
use rstest::rstest;

use crate::common;
use common::action_named;

struct Db {
    pools: common::Sandboxed<SqlitePools>,
    queues: SqliteQueueRepo,
    actions: SqliteActionRepo,
}

async fn db() -> Db {
    let pools = common::migrated_pools().await;
    Db {
        queues: SqliteQueueRepo::new(pools.clone()),
        actions: SqliteActionRepo::new(pools.clone()),
        pools,
    }
}

fn queue(name: &str) -> Queue {
    Queue {
        id: QueueId::new(),
        name: name.to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::MIN,
    }
}

impl Db {
    async fn with_queue(&self, name: &str) -> QueueId {
        let q = queue(name);
        self.queues.save(&q).await.unwrap();
        q.id
    }

    async fn with_action(&self, name: &str, queue_id: QueueId) -> ActionId {
        let a = action_named(name, queue_id);
        self.actions.save(&a).await.unwrap();
        a.id
    }

    async fn queue_of(&self, id: ActionId) -> Option<QueueId> {
        if let Some(live) = self.actions.get(id).await.unwrap() {
            return Some(live.queue_id);
        }
        self.actions
            .list_archived()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .map(|a| a.queue_id)
    }

    async fn queue_exists(&self, id: QueueId) -> bool {
        self.queues.get(id).await.unwrap().is_some()
    }
}

mod delete_reassigning_actions {
    use super::*;

    #[rstest]
    #[case::live(false)]
    #[case::archived(true)]
    #[tokio::test]
    async fn moves_actions_to_default_queue(#[case] archived: bool) {
        let db = db().await;
        let doomed = db.with_queue("Alerts").await;
        let action = db.with_action("Held", doomed).await;
        if archived {
            assert!(db.actions.archive(action).await.unwrap());
        }

        db.queues.delete_reassigning_actions(doomed).await.unwrap();

        assert_eq!(db.queue_of(action).await, Some(DEFAULT_QUEUE_ID));
    }

    #[tokio::test]
    async fn removes_deleted_queue() {
        let db = db().await;
        let doomed = db.with_queue("Alerts").await;

        db.queues.delete_reassigning_actions(doomed).await.unwrap();

        assert!(!db.queue_exists(doomed).await);
    }

    #[tokio::test]
    async fn counts_live_with_archived_actions() {
        let db = db().await;
        let doomed = db.with_queue("Alerts").await;
        db.with_action("Live", doomed).await;
        let archived = db.with_action("Archived", doomed).await;
        assert!(db.actions.archive(archived).await.unwrap());

        let moved = db.queues.delete_reassigning_actions(doomed).await.unwrap();

        assert_eq!(moved, Some(2));
    }

    #[tokio::test]
    async fn keeps_actions_of_other_queues() {
        let db = db().await;
        let doomed = db.with_queue("Alerts").await;
        let kept = db.with_queue("Chat").await;
        let elsewhere = db.with_action("Elsewhere", kept).await;

        db.queues.delete_reassigning_actions(doomed).await.unwrap();

        assert_eq!(db.queue_of(elsewhere).await, Some(kept));
    }

    #[tokio::test]
    async fn refuses_default_queue() {
        let db = db().await;

        let reassigning = db.queues.delete_reassigning_actions(DEFAULT_QUEUE_ID).await;

        assert!(
            matches!(reassigning, Err(StorageError::DefaultQueueUndeletable)),
            "{reassigning:?}"
        );
    }

    #[tokio::test]
    async fn refusal_keeps_default_queue_actions() {
        let db = db().await;
        let parked = db.with_action("Parked", DEFAULT_QUEUE_ID).await;

        db.queues
            .delete_reassigning_actions(DEFAULT_QUEUE_ID)
            .await
            .unwrap_err();

        assert_eq!(
            (
                db.queue_exists(DEFAULT_QUEUE_ID).await,
                db.queue_of(parked).await
            ),
            (true, Some(DEFAULT_QUEUE_ID))
        );
    }

    #[tokio::test]
    async fn rolls_back_when_queue_delete_fails() {
        let db = db().await;
        let doomed = db.with_queue("Alerts").await;
        let live = db.with_action("Live", doomed).await;
        sqlx::query(
            "CREATE TRIGGER refuse_queue_delete BEFORE DELETE ON queues \
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .execute(db.pools.writer())
        .await
        .unwrap();

        let failed = db.queues.delete_reassigning_actions(doomed).await;

        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(
            (db.queue_exists(doomed).await, db.queue_of(live).await),
            (true, Some(doomed))
        );
    }

    #[tokio::test]
    async fn deletes_queue_named_default_after_default_rename() {
        let db = db().await;
        db.queues
            .save(&Queue {
                name: "Main".to_owned(),
                ..db.queues.get(DEFAULT_QUEUE_ID).await.unwrap().unwrap()
            })
            .await
            .unwrap();
        let impostor = db.with_queue("Default").await;
        let moved_action = db.with_action("Moved", impostor).await;

        let moved = db
            .queues
            .delete_reassigning_actions(impostor)
            .await
            .unwrap();

        let names: Vec<_> = db
            .queues
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|q| (q.id, q.name))
            .collect();
        assert_eq!(
            (moved, db.queue_of(moved_action).await, names),
            (
                Some(1),
                Some(DEFAULT_QUEUE_ID),
                vec![(DEFAULT_QUEUE_ID, "Main".to_owned())]
            )
        );
    }
}
