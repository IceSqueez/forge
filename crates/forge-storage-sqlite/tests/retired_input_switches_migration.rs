#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_THE_MOVE: i64 = 65;
type Switch = (&'static str, &'static str);

const MIDI: Switch = ("midi.enabled", "integration.enabled.midi");
const HOTKEY: Switch = ("hotkey.enabled", "integration.enabled.hotkey");

async fn migrated_with(rows: &[(&str, &str)]) -> (SqlitePool, TempDir) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let pool = connect(&url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_THE_MOVE, &pool)
        .await
        .expect("the schema before the move");
    for (key, value) in rows {
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)")
            .bind(key)
            .bind(value)
            .execute(&pool)
            .await
            .expect("a pre-migration row");
    }
    apply_migrations(&pool).await.expect("migrate");
    (pool, dir)
}

async fn stored(pool: &SqlitePool, key: &str) -> Option<(String, String, String)> {
    sqlx::query_as("SELECT value, portability, disclosure FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await
        .expect("a row")
}

#[rstest]
#[case::true_value("true", "true")]
#[case::false_value("false", "false")]
#[case::padded_true(" true ", "true")]
#[tokio::test]
async fn moves_switch_to_integration_with_family_classes(
    #[values(MIDI, HOTKEY)] switch: Switch,
    #[case] value: &str,
    #[case] moved: &str,
) {
    let (retired, current) = switch;
    let (pool, _dir) = migrated_with(&[(retired, value)]).await;

    assert_eq!(
        stored(&pool, current).await,
        Some((
            moved.to_owned(),
            "portable".to_owned(),
            "verbatim".to_owned()
        ))
    );
}

#[rstest]
#[case::moved_value("true", None)]
#[case::stored_choice_present("false", Some("true"))]
#[case::invalid_value("maybe", None)]
#[tokio::test]
async fn removes_retired_switch(
    #[values(MIDI, HOTKEY)] switch: Switch,
    #[case] value: &str,
    #[case] stored_choice: Option<&str>,
) {
    let (retired, current) = switch;
    let mut rows = vec![(retired, value)];
    rows.extend(stored_choice.map(|choice| (current, choice)));
    let (pool, _dir) = migrated_with(&rows).await;

    assert_eq!(stored(&pool, retired).await, None);
}

#[rstest]
#[tokio::test]
async fn keeps_stored_choice_over_retired_switch(#[values(MIDI, HOTKEY)] switch: Switch) {
    let (retired, current) = switch;
    let (pool, _dir) = migrated_with(&[(retired, "false"), (current, "true")]).await;

    assert_eq!(
        stored(&pool, current).await.map(|row| row.0).as_deref(),
        Some("true")
    );
}

#[rstest]
#[case::unknown_word("maybe")]
#[case::empty("")]
#[case::typo("truee")]
#[tokio::test]
async fn drops_invalid_value_without_moving_it(
    #[values(MIDI, HOTKEY)] switch: Switch,
    #[case] value: &str,
) {
    let (retired, current) = switch;
    let (pool, _dir) = migrated_with(&[(retired, value)]).await;

    assert_eq!(stored(&pool, current).await, None);
}

#[rstest]
#[tokio::test]
async fn adds_no_integration_row_without_retired_switch(#[values(MIDI, HOTKEY)] switch: Switch) {
    let (pool, _dir) = migrated_with(&[]).await;

    assert_eq!(stored(&pool, switch.1).await, None);
}
