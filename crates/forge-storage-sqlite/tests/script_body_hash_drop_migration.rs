#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use forge_storage::DataProvider;
use forge_storage_sqlite::{MIGRATIONS, OpenConfig, SqliteBackend, apply_migrations, connect};
use sqlx::SqlitePool;
use tempfile::TempDir;

const VERSION_BEFORE_DROP: i64 = 56;
const KEY: [u8; 32] = [0xab; 32];
const CREATED_MS: i64 = 1_700_000_000_000;
const MODIFIED_MS: i64 = 1_700_000_500_000;
const ARCHIVED_MS: i64 = 1_700_000_900_000;
const CONTRACT: &str = r#"{"inputs":[{"name":"user","kind":"string"}],"returns":"string"}"#;
const ALPHA_ID: &str = "01J0000000000000000000000A";
const BETA_ID: &str = "01J0000000000000000000000B";

type ScriptColumns = (
    String,
    String,
    String,
    Option<String>,
    i64,
    i64,
    i64,
    String,
    Option<i64>,
);

fn db_url(dir: &TempDir, file: &str) -> String {
    common::sqlite_url(&dir.path().join(file))
}

async fn seeded_before_drop(url: &str) -> SqlitePool {
    let pool = connect(url).await.expect("a database");
    MIGRATIONS
        .run_to(VERSION_BEFORE_DROP, &pool)
        .await
        .expect("the schema before the drop");
    sqlx::query(
        "INSERT INTO scripts
            (id, name, body, description, enabled, created_at, last_modified, contract_json, body_hash, archived_at)
         VALUES (?, 'alpha', 'print(user);', 'greets', 1, ?, ?, ?, 'cafe01', NULL),
                (?, 'beta', 'let x = 1;', NULL, 0, ?, ?, '{}', 'cafe02', ?)",
    )
    .bind(ALPHA_ID)
    .bind(CREATED_MS)
    .bind(MODIFIED_MS)
    .bind(CONTRACT)
    .bind(BETA_ID)
    .bind(CREATED_MS)
    .bind(MODIFIED_MS)
    .bind(ARCHIVED_MS)
    .execute(&pool)
    .await
    .expect("script rows with a hash");
    pool
}

async fn migrated_from_before_drop() -> (SqlitePool, TempDir) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let pool = seeded_before_drop(&db_url(&dir, "forge.db")).await;
    apply_migrations(&pool).await.expect("migrate");
    (pool, dir)
}

async fn script_rows(pool: &SqlitePool) -> Vec<ScriptColumns> {
    sqlx::query_as(
        "SELECT id, name, body, description, enabled, created_at, last_modified, contract_json, archived_at
         FROM scripts ORDER BY name",
    )
    .fetch_all(pool)
    .await
    .expect("script rows")
}

#[tokio::test]
async fn drops_only_hash_column() {
    let (pool, _dir) = migrated_from_before_drop().await;

    let columns: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('scripts') ORDER BY cid")
            .fetch_all(&pool)
            .await
            .expect("columns");

    assert_eq!(
        columns,
        [
            "id",
            "name",
            "body",
            "description",
            "enabled",
            "created_at",
            "last_modified",
            "contract_json",
            "archived_at"
        ]
    );
}

#[tokio::test]
async fn keeps_other_columns_of_script_rows() {
    let (pool, _dir) = migrated_from_before_drop().await;

    let rows = script_rows(&pool).await;

    assert_eq!(
        rows,
        vec![
            (
                ALPHA_ID.to_owned(),
                "alpha".to_owned(),
                "print(user);".to_owned(),
                Some("greets".to_owned()),
                1,
                CREATED_MS,
                MODIFIED_MS,
                CONTRACT.to_owned(),
                None
            ),
            (
                BETA_ID.to_owned(),
                "beta".to_owned(),
                "let x = 1;".to_owned(),
                None,
                0,
                CREATED_MS,
                MODIFIED_MS,
                "{}".to_owned(),
                Some(ARCHIVED_MS)
            ),
        ]
    );
}

#[tokio::test]
async fn keeps_script_indexes_serving_lookups() {
    let (pool, _dir) = migrated_from_before_drop().await;

    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'scripts'
         AND name IN ('scripts_enabled', 'scripts_archived') ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .expect("indexes");
    let enabled_lookup = sqlx::query_scalar::<_, String>(
        "SELECT id FROM scripts INDEXED BY scripts_enabled WHERE enabled = 1",
    )
    .fetch_all(&pool)
    .await;
    let archived_lookup = sqlx::query_scalar::<_, String>(
        "SELECT id FROM scripts INDEXED BY scripts_archived WHERE archived_at IS NOT NULL",
    )
    .fetch_all(&pool)
    .await;

    assert_eq!(
        (indexes, enabled_lookup.ok(), archived_lookup.ok()),
        (
            vec!["scripts_archived".to_owned(), "scripts_enabled".to_owned()],
            Some(vec![ALPHA_ID.to_owned()]),
            Some(vec![BETA_ID.to_owned()]),
        )
    );
}

#[tokio::test]
async fn keeps_script_names_unique() {
    let (pool, _dir) = migrated_from_before_drop().await;

    let duplicate = sqlx::query(
        "INSERT INTO scripts (id, name, body, enabled, created_at, last_modified)
         VALUES ('01J0000000000000000000000C', 'alpha', '', 1, 0, 0)",
    )
    .execute(&pool)
    .await;

    assert!(
        matches!(&duplicate, Err(sqlx::Error::Database(e)) if e.is_unique_violation()),
        "expected a unique violation, got {duplicate:?}"
    );
}

#[tokio::test]
async fn backend_loads_scripts_from_restored_copy() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let source_url = db_url(&dir, "backup.db");
    let source = seeded_before_drop(&source_url).await;
    source.close().await;
    let restored = dir.path().join("restored.db");
    std::fs::copy(dir.path().join("backup.db"), &restored).expect("place the backup");

    let media = dir.path().join("media");
    let backend = SqliteBackend::open(OpenConfig::fixed_key(
        &db_url(&dir, "restored.db"),
        KEY,
        media,
    ))
    .await
    .expect("open the restored database");
    let scripts = backend.script_repo().list().await.expect("list scripts");
    let alpha = backend
        .script_repo()
        .get_by_name("alpha")
        .await
        .expect("get")
        .expect("alpha");

    assert_eq!(
        (
            scripts.len(),
            alpha.body.as_str(),
            alpha.enabled,
            alpha.contract.inputs.len(),
        ),
        (1, "print(user);", true, 1)
    );
}
