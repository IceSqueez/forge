#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_BACKFILL: i64 = 82;
const ACTION_ID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0A1";
const SEND_KIND: &str = "overlay.send";
const ALERT_OVERLAY: &str = "alerts";
const CARD_OVERLAY: &str = "card";
const BLANK_HEADLINE_OVERLAY: &str = "quiet-card";
const UNREADABLE_OVERLAY: &str = "unreadable";
const STORED_HEADLINE: &str = "Stored %user% headline";
const ALERT_SUBLINE_DEFAULT: &str = "%sub_cumulative_months% months subscribed";
const CARD_HEADLINE_DEFAULT: &str = "Welcome to the stream";
const CARD_SUBLINE_DEFAULT: &str = "Say hi in chat";

fn text(value: &str) -> Value {
    json!({ "type": "string", "value": value })
}

fn top_step(kind_id: &str, config: Value) -> Value {
    json!({
        "kind_id": kind_id,
        "config": config,
        "enabled": true,
        "continue_on_error": false,
        "condition": null,
        "label": null,
    })
}

fn nested_step(kind_id: &str, config: Value, enabled: bool) -> Value {
    json!({
        "type": "object",
        "value": {
            "kind_id": text(kind_id),
            "config": { "type": "object", "value": config },
            "enabled": { "type": "bool", "value": enabled },
        },
    })
}

fn chain(steps: Vec<Value>) -> Value {
    json!({ "type": "array", "value": steps })
}

fn target(overlay: &str) -> Value {
    json!({ "overlay_id": text(overlay) })
}

async fn seeded(dir: &TempDir, steps: &str) -> SqlitePool {
    let pool = connect(&common::database_url(dir))
        .await
        .expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_BACKFILL, &pool)
        .await
        .expect("the schema before the backfill");
    for (id, kind_id, config) in [
        (
            ALERT_OVERLAY,
            "overlay.alert",
            json!({ "headline": text(STORED_HEADLINE), "text_color": text("#ffffff") }).to_string(),
        ),
        (CARD_OVERLAY, "overlay.card", "{}".to_owned()),
        (
            BLANK_HEADLINE_OVERLAY,
            "overlay.card",
            json!({ "headline": text("") }).to_string(),
        ),
        (UNREADABLE_OVERLAY, "overlay.alert", "not json".to_owned()),
    ] {
        sqlx::query(
            "INSERT INTO overlays (id, display_name, kind_id, config, credential, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, 0, 0)",
        )
        .bind(id)
        .bind(id)
        .bind(kind_id)
        .bind(config)
        .bind(format!("credential-{id}"))
        .execute(&pool)
        .await
        .expect("a seeded overlay");
    }
    sqlx::query("INSERT INTO actions (id, sub_actions, name, queue_id) VALUES (?, ?, 'action', ?)")
        .bind(ACTION_ID)
        .bind(steps)
        .bind(common::DEFAULT_QUEUE)
        .execute(&pool)
        .await
        .expect("a seeded action");
    pool
}

async fn stored_steps(pool: &SqlitePool) -> String {
    sqlx::query_scalar("SELECT sub_actions FROM actions WHERE id = ?")
        .bind(ACTION_ID)
        .fetch_one(pool)
        .await
        .expect("the action")
}

async fn migrated(steps: &Value) -> Value {
    let dir = TempDir::new().expect("a temporary directory");
    let pool = seeded(&dir, &steps.to_string()).await;
    apply_migrations(&pool).await.expect("migrate");
    serde_json::from_str(&stored_steps(&pool).await).expect("the stored steps stay json")
}

async fn migrated_top_config(config: Value) -> Value {
    let steps = migrated(&json!([top_step(SEND_KIND, config)])).await;
    steps[0]["config"].clone()
}

#[tokio::test]
async fn a_send_step_takes_the_stored_value_or_kind_default_for_each_absent_or_blank_delivered_key()
{
    for (label, config) in [
        ("absent", target(ALERT_OVERLAY)),
        (
            "blank",
            json!({
                "overlay_id": text(ALERT_OVERLAY),
                "headline": text(""),
                "subline": text(""),
            }),
        ),
    ] {
        let filled = migrated_top_config(config).await;

        assert_eq!(
            filled,
            json!({
                "overlay_id": text(ALERT_OVERLAY),
                "headline": text(STORED_HEADLINE),
                "subline": text(ALERT_SUBLINE_DEFAULT),
            }),
            "a step whose delivered keys were {label}"
        );
    }
}

#[tokio::test]
async fn a_step_value_that_is_not_the_empty_string_is_never_replaced() {
    let own = json!({
        "overlay_id": text(ALERT_OVERLAY),
        "headline": text("Own headline"),
        "subline": text(" "),
        "speech": { "type": "int", "value": 0 },
    });

    let filled = migrated_top_config(own.clone()).await;

    assert_eq!(filled, own);
}

#[tokio::test]
async fn a_key_the_kind_does_not_deliver_is_never_copied_from_the_overlay() {
    let filled = migrated_top_config(target(ALERT_OVERLAY)).await;

    assert!(
        filled.get("text_color").is_none(),
        "the overlay's text colour reached the step: {filled}"
    );
}

#[tokio::test]
async fn a_blank_effective_overlay_value_leaves_the_step_key_as_it_was() {
    for (label, config, expected_headline) in [
        ("absent", target(BLANK_HEADLINE_OVERLAY), None),
        (
            "blank",
            json!({ "overlay_id": text(BLANK_HEADLINE_OVERLAY), "headline": text("") }),
            Some(text("")),
        ),
    ] {
        let filled = migrated_top_config(config).await;

        assert_eq!(
            filled.get("headline").cloned(),
            expected_headline,
            "a step whose headline was {label}"
        );
    }
}

#[tokio::test]
async fn send_steps_nested_at_any_depth_are_filled_whether_enabled_or_not() {
    let deep_send = nested_step(SEND_KIND, target(CARD_OVERLAY), false);
    let shallow_send = nested_step(SEND_KIND, target(ALERT_OVERLAY), true);
    let switch = nested_step(
        "core.logic.switch_case",
        json!({
            "cases": chain(vec![json!({
                "type": "object",
                "value": { "chain": chain(vec![deep_send]), "match": text("0") },
            })]),
        }),
        true,
    );
    let tree = json!([top_step(
        "core.logic.if_then_else",
        json!({
            "then_chain": chain(vec![shallow_send, nested_step(
                "core.logic.loop",
                json!({ "body": chain(vec![switch]) }),
                true,
            )]),
        }),
    )]);

    let steps = migrated(&tree).await;

    let then_chain = &steps[0]["config"]["then_chain"]["value"];
    let deep = &then_chain[1]["value"]["config"]["value"]["body"]["value"][0]["value"]["config"]["value"]
        ["cases"]["value"][0]["value"]["chain"]["value"][0]["value"]["config"]["value"];
    assert_eq!(
        (&then_chain[0]["value"]["config"]["value"], deep),
        (
            &json!({
                "overlay_id": text(ALERT_OVERLAY),
                "headline": text(STORED_HEADLINE),
                "subline": text(ALERT_SUBLINE_DEFAULT),
            }),
            &json!({
                "overlay_id": text(CARD_OVERLAY),
                "headline": text(CARD_HEADLINE_DEFAULT),
                "subline": text(CARD_SUBLINE_DEFAULT),
            }),
        )
    );
}

#[tokio::test]
async fn steps_without_a_resolvable_literal_overlay_target_stay_byte_identical() {
    for (label, step) in [
        (
            "variable target",
            top_step(SEND_KIND, target("%overlay_target%")),
        ),
        ("deleted overlay", top_step(SEND_KIND, target("gone"))),
        (
            "overlay whose config is not json",
            top_step(SEND_KIND, target(UNREADABLE_OVERLAY)),
        ),
        (
            "non-string target",
            top_step(
                SEND_KIND,
                json!({ "overlay_id": { "type": "int", "value": 7 } }),
            ),
        ),
        (
            "another step kind",
            top_step("core.log.write", target(ALERT_OVERLAY)),
        ),
    ] {
        let dir = TempDir::new().expect("a temporary directory");
        let stored = json!([step]).to_string();
        let pool = seeded(&dir, &stored).await;

        apply_migrations(&pool).await.expect("migrate");

        assert_eq!(stored_steps(&pool).await, stored, "{label}");
    }
}

#[tokio::test]
async fn an_action_whose_steps_are_not_json_survives_the_migration_unchanged() {
    let dir = TempDir::new().expect("a temporary directory");
    let pool = seeded(&dir, "[{\"kind_id\":\"overlay.send\"").await;

    apply_migrations(&pool).await.expect("migrate");

    assert_eq!(stored_steps(&pool).await, "[{\"kind_id\":\"overlay.send\"");
}
