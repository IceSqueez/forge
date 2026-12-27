#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{ActionRepo, DataProvider};
use forge_storage_sqlite::test_support::Sandboxed;
use forge_storage_sqlite::{
    SqliteActionRepo, SqlitePools, apply_migrations, connect, migrate_registry_format,
};
use forge_types::{Action, ActionId, QueueId, SubActionConfig, SubActionStep, Variant};
use sqlx::SqlitePool;

use crate::common;
use common::{DEFAULT_QUEUE, TEST_KEY};

const DISCORD_WEBHOOK_KIND_ID_FORMAT: i64 = 2;
const KIND_THE_DISCORD_CONVERTER_REWRITES: &str = "discord.post_text";

fn step(kind_id: &str, config: SubActionConfig) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config,
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

async fn migrated_memory_pool() -> SqlitePool {
    let pool = connect("sqlite::memory:").await.expect("connect");
    apply_migrations(&pool).await.expect("apply migrations");
    pool
}

async fn insert_legacy_row(pool: &SqlitePool, id: ActionId, sub_actions_json: &str) {
    sqlx::query("INSERT INTO actions (id, name, queue_id, sub_actions) VALUES (?, 'legacy', ?, ?)")
        .bind(id.to_string())
        .bind(DEFAULT_QUEUE)
        .bind(sub_actions_json)
        .execute(pool)
        .await
        .expect("insert legacy action row");
}

async fn stored_steps(pool: &SqlitePool, id: ActionId) -> (Vec<SubActionStep>, i64) {
    let (json, version): (String, i64) =
        sqlx::query_as("SELECT sub_actions, format_version FROM actions WHERE id = ?")
            .bind(id.to_string())
            .fetch_one(pool)
            .await
            .expect("fetch action");
    (serde_json::from_str(&json).expect("parse steps"), version)
}

#[tokio::test]
async fn converts_legacy_specs_to_steps() {
    let pool = migrated_memory_pool().await;
    let id = ActionId::new();
    insert_legacy_row(
        &pool,
        id,
        r#"[{"SendChat":{"message":"Hello!","target":"twitch"}},{"Delay":{"ms":1000}}]"#,
    )
    .await;

    migrate_registry_format(&pool).await.expect("migrate");

    assert_eq!(
        stored_steps(&pool, id).await,
        (
            vec![
                step(
                    "twitch.chat.send_message",
                    [
                        ("message".to_owned(), text("Hello!")),
                        ("target".to_owned(), text("twitch")),
                    ]
                    .into(),
                ),
                step(
                    "core.logic.wait",
                    [("ms".to_owned(), Variant::Int(1000))].into()
                ),
            ],
            DISCORD_WEBHOOK_KIND_ID_FORMAT,
        )
    );
}

#[tokio::test]
async fn second_run_keeps_converted_steps() {
    let pool = migrated_memory_pool().await;
    let id = ActionId::new();
    insert_legacy_row(
        &pool,
        id,
        r#"[{"SetGlobal":{"name":"counter","value":{"type":"int","value":0},"persisted":true}}]"#,
    )
    .await;
    migrate_registry_format(&pool).await.expect("first migrate");
    let converted = stored_steps(&pool, id).await;

    migrate_registry_format(&pool)
        .await
        .expect("second migrate");

    assert_eq!(stored_steps(&pool, id).await, converted);
}

#[tokio::test]
async fn backend_open_converts_legacy_action() {
    let dir = tempfile::tempdir().expect("tmpdir");
    let url = format!("sqlite:{}", dir.path().join("test.db").display());
    let id = ActionId::new();
    {
        let pool = connect(&url).await.expect("connect");
        apply_migrations(&pool).await.expect("apply migrations");
        insert_legacy_row(
            &pool,
            id,
            r#"[{"GetGlobal":{"name":"score","arg_name":"score_val"}}]"#,
        )
        .await;
    }

    let backend = common::sandboxed_backend_at(&url, TEST_KEY).await;

    let action = backend
        .action_repo()
        .get(id)
        .await
        .expect("get action")
        .expect("action present");
    assert_eq!(
        action.sub_actions,
        [step(
            "core.globals.get",
            [
                ("arg_name".to_owned(), text("score_val")),
                ("name".to_owned(), text("score")),
            ]
            .into(),
        )]
    );
}

async fn migrated_repo() -> (Sandboxed<SqlitePools>, SqliteActionRepo) {
    let pools = common::migrated_pools().await;
    let repo = SqliteActionRepo::new((*pools).clone());
    (pools, repo)
}

fn action_with_rewritable_step() -> Action {
    Action {
        sub_actions: vec![step(
            KIND_THE_DISCORD_CONVERTER_REWRITES,
            Default::default(),
        )],
        ..common::action_named("fresh", DEFAULT_QUEUE.parse::<QueueId>().expect("queue id"))
    }
}

async fn first_kind_id(repo: &SqliteActionRepo, id: ActionId) -> String {
    repo.get(id)
        .await
        .expect("get action")
        .expect("action present")
        .sub_actions[0]
        .kind_id
        .clone()
}

mod skips_action_written_by_repo {
    use super::*;

    async fn kind_after_boot_conversion(
        pools: &Sandboxed<SqlitePools>,
        repo: &SqliteActionRepo,
        id: ActionId,
    ) -> String {
        migrate_registry_format(pools.writer())
            .await
            .expect("boot conversion");
        first_kind_id(repo, id).await
    }

    #[tokio::test]
    async fn keeps_inserted_action() {
        let (pools, repo) = migrated_repo().await;
        let inserted = action_with_rewritable_step();
        repo.save(&inserted).await.expect("insert");

        assert_eq!(
            kind_after_boot_conversion(&pools, &repo, inserted.id).await,
            KIND_THE_DISCORD_CONVERTER_REWRITES
        );
    }

    #[tokio::test]
    async fn keeps_action_updated_over_legacy_row() {
        let (pools, repo) = migrated_repo().await;
        let updated = action_with_rewritable_step();
        let updated_json = serde_json::to_string(&updated.sub_actions).expect("steps json");
        insert_legacy_row(pools.writer(), updated.id, &updated_json).await;
        repo.save(&updated).await.expect("update over a legacy row");

        assert_eq!(
            kind_after_boot_conversion(&pools, &repo, updated.id).await,
            KIND_THE_DISCORD_CONVERTER_REWRITES
        );
    }

    #[tokio::test]
    async fn keeps_duplicate_of_repo_written_action() {
        let (pools, repo) = migrated_repo().await;
        let inserted = action_with_rewritable_step();
        repo.save(&inserted).await.expect("insert");
        let duplicated = ActionId::new();
        repo.duplicate(inserted.id, duplicated, "copy")
            .await
            .expect("duplicate");

        assert_eq!(
            kind_after_boot_conversion(&pools, &repo, duplicated).await,
            KIND_THE_DISCORD_CONVERTER_REWRITES
        );
    }
}

#[tokio::test]
async fn converts_duplicate_of_legacy_action() {
    let (pools, repo) = migrated_repo().await;
    let source = ActionId::new();
    insert_legacy_row(pools.writer(), source, r#"[{"Delay":{"ms":250}}]"#).await;
    let copy = ActionId::new();

    repo.duplicate(source, copy, "copy")
        .await
        .expect("duplicate");
    migrate_registry_format(pools.writer())
        .await
        .expect("boot conversion");

    assert_eq!(first_kind_id(&repo, copy).await, "core.logic.wait");
}
