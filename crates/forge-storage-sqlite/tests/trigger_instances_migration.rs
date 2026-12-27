#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use forge_storage_sqlite::{apply_migrations, connect};
use sqlx::SqlitePool;

async fn migrated_pool() -> SqlitePool {
    let pool = connect("sqlite::memory:").await.expect("connect");
    apply_migrations(&pool).await.expect("apply migrations");
    pool
}

async fn insert_instance(
    pool: &SqlitePool,
    id: &str,
    user_defined: bool,
) -> Result<sqlx::sqlite::SqliteQueryResult, sqlx::Error> {
    sqlx::query(
        "INSERT INTO trigger_instances (id, kind_id, name, overrides, enabled, user_defined) \
         VALUES (?, 'twitch.chat.command', ?, '{}', 1, ?)",
    )
    .bind(id)
    .bind(id)
    .bind(user_defined)
    .execute(pool)
    .await
}

mod default_per_kind {
    use super::*;

    #[tokio::test]
    async fn rejects_second_default() {
        let pool = migrated_pool().await;
        insert_instance(&pool, "default-001", false)
            .await
            .expect("first default insert");

        let result = insert_instance(&pool, "default-002", false).await;

        assert!(
            matches!(&result, Err(sqlx::Error::Database(e)) if e.is_unique_violation()),
            "expected a unique violation, got {result:?}"
        );
    }

    #[tokio::test]
    async fn allows_user_defined_beside_default() {
        let pool = migrated_pool().await;
        insert_instance(&pool, "default-001", false)
            .await
            .expect("first default insert");

        let result = insert_instance(&pool, "user-001", true).await;

        assert!(result.is_ok(), "got {result:?}");
    }
}

mod referenced_instance {
    use super::*;

    async fn bound_instance() -> SqlitePool {
        let pool = migrated_pool().await;
        sqlx::query(
            "INSERT INTO actions (id, name, queue_id, sub_actions) \
             VALUES ('action-001', 'test action', ?, '[]')",
        )
        .bind(common::DEFAULT_QUEUE)
        .execute(&pool)
        .await
        .expect("insert action");
        insert_instance(&pool, "inst-001", false)
            .await
            .expect("insert trigger_instance");
        sqlx::query(
            "INSERT INTO action_trigger_instances (action_id, trigger_instance_id, position) \
             VALUES ('action-001', 'inst-001', 0)",
        )
        .execute(&pool)
        .await
        .expect("insert join row");
        pool
    }

    async fn delete_instance(
        pool: &SqlitePool,
    ) -> Result<sqlx::sqlite::SqliteQueryResult, sqlx::Error> {
        sqlx::query("DELETE FROM trigger_instances WHERE id = 'inst-001'")
            .execute(pool)
            .await
    }

    #[tokio::test]
    async fn blocks_delete() {
        let pool = bound_instance().await;

        let result = delete_instance(&pool).await;

        assert!(
            matches!(&result, Err(sqlx::Error::Database(e)) if e.message() == "FOREIGN KEY constraint failed"),
            "expected a foreign key violation, got {result:?}"
        );
    }

    #[tokio::test]
    async fn allows_delete_after_action_delete_cascades_link() {
        let pool = bound_instance().await;
        sqlx::query("DELETE FROM actions WHERE id = 'action-001'")
            .execute(&pool)
            .await
            .expect("delete action");

        let result = delete_instance(&pool).await;

        assert!(result.is_ok(), "got {result:?}");
    }
}
