#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::DataProvider;
use forge_storage::{ScriptRecord, ScriptRepo};
use forge_types::{ScriptContract, ScriptId, ScriptInput, VariantKind};

use crate::common;
use common::setup;

fn make_record(name: &str, enabled: bool) -> ScriptRecord {
    ScriptRecord {
        id: ScriptId::new(),
        name: name.to_owned(),
        body: r#"print("hello");"#.to_owned(),
        contract: ScriptContract::default(),
        enabled,
        created_at: time::OffsetDateTime::now_utc(),
        last_modified: time::OffsetDateTime::now_utc(),
    }
}

const OLD_EPOCH_MS: i64 = 1_000;

struct Resaved {
    before: ScriptRecord,
    after: ScriptRecord,
}

async fn resaved_with_new_body() -> Resaved {
    let pools = common::migrated_pools().await;
    let repo = forge_storage_sqlite::SqliteScriptRepo::new(pools.clone());
    let mut record = make_record("mutable", true);
    let id = record.id;
    repo.save(record.clone()).await.expect("save 1");
    sqlx::query("UPDATE scripts SET created_at = ?, last_modified = ? WHERE id = ?")
        .bind(OLD_EPOCH_MS)
        .bind(OLD_EPOCH_MS)
        .bind(id.to_string())
        .execute(pools.writer())
        .await
        .expect("backdate");
    let before = repo.get(id).await.expect("get before").expect("saved");

    record.body = r#"let x = 42;"#.to_owned();
    repo.save(record).await.expect("save 2");
    let after = repo.get(id).await.expect("get after").expect("saved");
    Resaved { before, after }
}

async fn save_all(backend: &forge_storage_sqlite::SqliteBackend, records: Vec<ScriptRecord>) {
    for record in records {
        backend.script_repo().save(record).await.expect("save");
    }
}

#[tokio::test]
async fn save_round_trips_record() {
    let backend = setup().await;
    let record = make_record("greet_chat", true);

    backend
        .script_repo()
        .save(record.clone())
        .await
        .expect("save");
    let got = backend
        .script_repo()
        .get(record.id)
        .await
        .expect("get")
        .map(|r| (r.id, r.name, r.body, r.enabled, r.contract));

    assert_eq!(
        got,
        Some((
            record.id,
            record.name,
            record.body,
            record.enabled,
            record.contract
        ))
    );
}

#[tokio::test]
async fn get_by_name_returns_saved_script() {
    let backend = setup().await;
    let record = make_record("known_name", true);
    backend
        .script_repo()
        .save(record.clone())
        .await
        .expect("save");

    let got = backend
        .script_repo()
        .get_by_name("known_name")
        .await
        .expect("get_by_name")
        .map(|r| r.id);

    assert_eq!(got, Some(record.id));
}

#[tokio::test]
async fn save_replaces_body() {
    let resaved = resaved_with_new_body().await;

    assert_eq!(resaved.after.body, r#"let x = 42;"#);
}

#[tokio::test]
async fn save_keeps_created_at() {
    let resaved = resaved_with_new_body().await;

    assert_eq!(resaved.after.created_at, resaved.before.created_at);
}

#[tokio::test]
async fn save_refreshes_last_modified() {
    let resaved = resaved_with_new_body().await;

    assert!(resaved.after.last_modified > resaved.before.last_modified);
}

#[tokio::test]
async fn list_enabled_excludes_disabled() {
    let backend = setup().await;
    save_all(
        &backend,
        vec![
            make_record("active_one", true),
            make_record("active_two", true),
            make_record("inactive_one", false),
        ],
    )
    .await;

    let mut enabled: Vec<String> = backend
        .script_repo()
        .list_enabled()
        .await
        .expect("list_enabled")
        .into_iter()
        .map(|r| r.name)
        .collect();
    enabled.sort();

    assert_eq!(enabled, ["active_one", "active_two"]);
}

#[tokio::test]
async fn list_orders_by_name() {
    let backend = setup().await;
    save_all(
        &backend,
        vec![
            make_record("zebra", true),
            make_record("alpha", false),
            make_record("middle", true),
        ],
    )
    .await;

    let names: Vec<String> = backend
        .script_repo()
        .list()
        .await
        .expect("list")
        .into_iter()
        .map(|r| r.name)
        .collect();

    assert_eq!(names, ["alpha", "middle", "zebra"]);
}

#[tokio::test]
async fn save_round_trips_contract() {
    let backend = setup().await;
    let contract = ScriptContract {
        inputs: vec![
            ScriptInput {
                name: "user".to_owned(),
                kind: VariantKind::String,
            },
            ScriptInput {
                name: "count".to_owned(),
                kind: VariantKind::Int,
            },
        ],
        returns: Some(VariantKind::Bool),
    };
    let record = ScriptRecord {
        contract: contract.clone(),
        ..make_record("contract_script", true)
    };

    backend
        .script_repo()
        .save(record.clone())
        .await
        .expect("save");
    let got = backend
        .script_repo()
        .get(record.id)
        .await
        .expect("get")
        .map(|r| r.contract);

    assert_eq!(got, Some(contract));
}
