#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use forge_storage_sqlite::{connect, migrate_registry_format};
use forge_types::{ActionId, SubActionStep, Variant};
use rstest::rstest;
use sqlx::SqlitePool;

const DISCORD_WEBHOOK_KIND_ID_FORMAT: i64 = 2;

async fn fresh_pool() -> SqlitePool {
    let pool = connect("sqlite::memory:").await.expect("connect");
    forge_storage_sqlite::apply_migrations(&pool)
        .await
        .expect("apply migrations");
    pool
}

async fn insert_format1_action(pool: &SqlitePool, id: &ActionId, sub_actions_json: &str) {
    sqlx::query(
        "INSERT INTO actions (id, name, queue_id, sub_actions, format_version) \
         VALUES (?, 'test', ?, ?, 1)",
    )
    .bind(id.to_string())
    .bind(common::DEFAULT_QUEUE)
    .bind(sub_actions_json)
    .execute(pool)
    .await
    .expect("insert format-1 action");
}

async fn read_action(pool: &SqlitePool, id: &ActionId) -> (Vec<SubActionStep>, i64) {
    let (json, version): (String, i64) =
        sqlx::query_as("SELECT sub_actions, format_version FROM actions WHERE id = ?")
            .bind(id.to_string())
            .fetch_one(pool)
            .await
            .expect("fetch action");
    let steps: Vec<SubActionStep> = serde_json::from_str(&json).expect("parse steps");
    (steps, version)
}

fn step_json(kind_id: &str) -> String {
    serde_json::json!([{ "kind_id": kind_id, "config": {}, "enabled": true, "label": null }])
        .to_string()
}

async fn migrated_steps(sub_actions_json: &str) -> (Vec<SubActionStep>, i64) {
    let pool = fresh_pool().await;
    let id = ActionId::new();
    insert_format1_action(&pool, &id, sub_actions_json).await;

    migrate_registry_format(&pool).await.expect("migrate");

    read_action(&pool, &id).await
}

fn kind_ids(steps: &[SubActionStep]) -> Vec<&str> {
    steps.iter().map(|step| step.kind_id.as_str()).collect()
}

#[rstest]
#[case::post_text("discord.post_text", "discord.webhook.send_message")]
#[case::post_embed("discord.post_embed", "discord.webhook.send_embed")]
#[case::edit_message("discord.edit_message", "discord.webhook.update_message")]
#[tokio::test]
async fn rewrites_legacy_kind_id(#[case] legacy: &str, #[case] webhook: &str) {
    let (steps, _) = migrated_steps(&step_json(legacy)).await;

    assert_eq!(kind_ids(&steps), [webhook]);
}

#[tokio::test]
async fn preserves_fields_of_rewritten_step() {
    let legacy = serde_json::json!([{
        "kind_id": "discord.post_embed",
        "config": { "content": { "type": "string", "value": "msg" } },
        "enabled": false,
        "label": "announce",
    }])
    .to_string();

    let (steps, _) = migrated_steps(&legacy).await;

    assert_eq!(
        steps,
        [SubActionStep {
            kind_id: "discord.webhook.send_embed".to_owned(),
            config: [("content".to_owned(), Variant::String("msg".to_owned()))].into(),
            enabled: false,
            continue_on_error: false,
            condition: None,
            label: Some("announce".to_owned()),
        }]
    );
}

#[tokio::test]
async fn keeps_non_discord_step_unchanged() {
    let (steps, _) = migrated_steps(
        r#"[{"kind_id":"discord.post_text","config":{},"enabled":true,"label":null},{"kind_id":"core.logic.wait","config":{"ms":{"type":"int","value":500}},"enabled":true,"label":null}]"#,
    )
    .await;

    assert_eq!(
        steps[1],
        SubActionStep {
            kind_id: "core.logic.wait".to_owned(),
            config: [("ms".to_owned(), Variant::Int(500))].into(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }
    );
}

#[tokio::test]
async fn keeps_canonical_webhook_kind_ids() {
    let (steps, _) = migrated_steps(
        r#"[{"kind_id":"discord.webhook.send_file","config":{},"enabled":true,"label":null},{"kind_id":"discord.webhook.delete_message","config":{},"enabled":true,"label":null}]"#,
    )
    .await;

    assert_eq!(
        kind_ids(&steps),
        [
            "discord.webhook.send_file",
            "discord.webhook.delete_message"
        ]
    );
}

#[tokio::test]
async fn bumps_format_version_to_webhook_ids() {
    let (_, version) = migrated_steps(&step_json("discord.webhook.send_file")).await;

    assert_eq!(version, DISCORD_WEBHOOK_KIND_ID_FORMAT);
}
