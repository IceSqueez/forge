#![expect(clippy::expect_used, clippy::panic, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage::{SettingDisclosure, SettingPortability};
use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_CLASSES: i64 = 58;
const GOLDEN: &str = include_str!("fixtures/settings/key_catalog.tsv");

type Classes = (String, String);

async fn migrated_from_before_classes(rows: &[(String, String)]) -> (SqlitePool, TempDir) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = common::database_url(&dir);
    let pool = connect(&url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_CLASSES, &pool)
        .await
        .expect("the schema before the classes");
    sqlx::query("DELETE FROM settings")
        .execute(&pool)
        .await
        .expect("clear the baseline rows");
    for (key, value) in rows {
        sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?)")
            .bind(key)
            .bind(value)
            .execute(&pool)
            .await
            .expect("a pre-migration row");
    }
    apply_migrations(&pool).await.expect("migrate");
    (pool, dir)
}

async fn stored(pool: &SqlitePool) -> BTreeMap<String, (String, Classes)> {
    let rows: Vec<(String, String, String, String)> =
        sqlx::query_as("SELECT key, value, portability, disclosure FROM settings")
            .fetch_all(pool)
            .await
            .expect("rows");
    rows.into_iter()
        .map(|(key, value, portability, disclosure)| (key, (value, (portability, disclosure))))
        .collect()
}

struct Golden {
    exact: Vec<(String, Classes)>,
    prefixes: Vec<(String, Classes)>,
}

fn golden() -> Golden {
    let mut exact = Vec::new();
    let mut prefixes = Vec::new();
    for line in GOLDEN.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        let entry = (
            fields[1].to_owned(),
            (fields[2].to_owned(), fields[3].to_owned()),
        );
        match fields[0] {
            "key" => exact.push(entry),
            "prefix" => prefixes.push(entry),
            other => panic!("unknown golden row kind {other}"),
        }
    }
    Golden { exact, prefixes }
}

async fn migrated_catalog() -> (BTreeMap<String, (String, Classes)>, Golden) {
    let golden = golden();
    let seeded: Vec<(String, String)> = golden
        .exact
        .iter()
        .map(|(key, _)| (key.clone(), format!("value-of-{key}")))
        .collect();
    let (pool, _dir) = migrated_from_before_classes(&seeded).await;
    (stored(&pool).await, golden)
}

#[tokio::test]
async fn stamps_catalog_classes_on_exact_keys() {
    let (after, golden) = migrated_catalog().await;

    let classes: BTreeMap<String, Classes> = after
        .into_iter()
        .map(|(key, (_, classes))| (key, classes))
        .collect();
    assert_eq!(classes, golden.exact.into_iter().collect());
}

#[tokio::test]
async fn keeps_values_of_catalogued_rows() {
    let (after, golden) = migrated_catalog().await;

    let values: BTreeMap<String, String> = after
        .into_iter()
        .map(|(key, (value, _))| (key, value))
        .collect();
    let expected: BTreeMap<String, String> = golden
        .exact
        .into_iter()
        .map(|(key, _)| {
            let value = format!("value-of-{key}");
            (key, value)
        })
        .collect();
    assert_eq!(values, expected);
}

#[rstest]
#[case::ascii("piper")]
#[case::dotted("a.b")]
#[case::cyrillic("ключ")]
#[tokio::test]
async fn stamps_family_classes_on_family_members(#[case] member: &str) {
    let golden = golden();
    let expected: BTreeMap<String, Classes> = golden
        .prefixes
        .iter()
        .map(|(prefix, classes)| (format!("{prefix}{member}"), classes.clone()))
        .collect();
    assert!(!expected.is_empty(), "the catalog lists family prefixes");
    let seeded: Vec<(String, String)> = expected
        .keys()
        .map(|key| (key.clone(), "v".to_owned()))
        .collect();

    let (pool, _dir) = migrated_from_before_classes(&seeded).await;

    let classes: BTreeMap<String, Classes> = stored(&pool)
        .await
        .into_iter()
        .map(|(key, (_, classes))| (key, classes))
        .collect();
    assert_eq!(classes, expected);
}

#[rstest]
#[case::unknown_flag("legacy.unknown_flag")]
#[case::family_prefix_without_member("integration.enabled")]
#[case::unlisted_key("tts.engine_params")]
#[case::wrong_case("Theme")]
#[case::prefix_with_leading_text("xintegration.enabled.twitch")]
#[case::exact_key_with_suffix("themes")]
#[tokio::test]
async fn fail_closes_unknown_key_keeping_value(#[case] key: &str) {
    let (pool, _dir) = migrated_from_before_classes(&[(key.to_owned(), "secret".to_owned())]).await;

    let fail_closed = (
        SettingPortability::MachineLocal.code().to_owned(),
        SettingDisclosure::Withheld.code().to_owned(),
    );
    assert_eq!(
        stored(&pool).await.remove(key),
        Some(("secret".to_owned(), fail_closed))
    );
}

#[tokio::test]
async fn defaults_row_inserted_without_classes_to_fail_closed() {
    let (pool, _dir) = migrated_from_before_classes(&[]).await;
    sqlx::query("INSERT INTO settings (key, value) VALUES ('later', 'x')")
        .execute(&pool)
        .await
        .expect("insert");

    let after = stored(&pool).await;

    assert_eq!(
        after.get("later").map(|row| &row.1),
        Some(&("machine_local".to_owned(), "withheld".to_owned()))
    );
}

#[rstest]
#[case::insert_portability(
    "INSERT INTO settings (key, value, portability) VALUES ('a', 'x', 'global')"
)]
#[case::insert_disclosure(
    "INSERT INTO settings (key, value, disclosure) VALUES ('b', 'x', 'secret')"
)]
#[case::update_portability("UPDATE settings SET portability = 'Portable' WHERE key = 'theme'")]
#[case::update_disclosure("UPDATE settings SET disclosure = '' WHERE key = 'theme'")]
#[tokio::test]
async fn rejects_unknown_class_code(#[case] statement: &'static str) {
    let (pool, _dir) =
        migrated_from_before_classes(&[("theme".to_owned(), "mocha".to_owned())]).await;

    let result = sqlx::query(statement).execute(&pool).await;

    assert!(
        matches!(&result, Err(sqlx::Error::Database(e)) if e.is_check_violation()),
        "expected a check violation, got {result:?}"
    );
}

#[rstest]
#[tokio::test]
async fn accepts_valid_class_code_pair(
    #[values("portable", "machine_local", "repository_owned")] portability: &str,
    #[values("verbatim", "kind", "presence", "withheld")] disclosure: &str,
) {
    let (pool, _dir) = migrated_from_before_classes(&[]).await;

    let result = sqlx::query(
        "INSERT INTO settings (key, value, portability, disclosure) VALUES ('k', 'x', ?, ?)",
    )
    .bind(portability)
    .bind(disclosure)
    .execute(&pool)
    .await;

    assert!(
        result.is_ok(),
        "rejected {portability}/{disclosure}: {result:?}"
    );
}
