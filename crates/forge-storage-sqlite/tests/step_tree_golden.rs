#![expect(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use forge_storage::ActionRepo;
use forge_storage_sqlite::{SqliteActionRepo, SqlitePools};
use forge_types::ActionId;
use rstest::rstest;
use sqlx::SqlitePool;

use crate::common;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/step_tree")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_default()
}

async fn stored_steps(pool: &SqlitePool, id: ActionId) -> String {
    sqlx::query_scalar("SELECT sub_actions FROM actions WHERE id = ?")
        .bind(id.to_string())
        .fetch_one(pool)
        .await
        .expect("the stored step tree")
}

async fn resaved(pools: &SqlitePools, stored: &str) -> String {
    let id = ActionId::new();
    sqlx::query("INSERT INTO actions (id, name, queue_id, sub_actions) VALUES (?, 'golden', ?, ?)")
        .bind(id.to_string())
        .bind(common::DEFAULT_QUEUE)
        .bind(stored)
        .execute(pools.writer())
        .await
        .expect("insert the stored tree");
    let repo = SqliteActionRepo::new(pools.clone());

    let action = repo
        .get(id)
        .await
        .expect("the stored tree decodes")
        .expect("the action exists");
    repo.save(&action).await.expect("the action saves");

    stored_steps(pools.writer(), id).await
}

mod step_tree {
    use super::*;

    #[rstest]
    #[case::nested("nested.stored.json", "nested.stored.json")]
    #[case::malformed_nested("malformed_nested.stored.json", "malformed_nested.stored.json")]
    #[case::legacy_flags_absent(
        "legacy_flags_absent.stored.json",
        "legacy_flags_absent.resaved.json"
    )]
    #[tokio::test]
    async fn resave_writes_golden_bytes(#[case] stored: &str, #[case] golden: &str) {
        let pools = common::migrated_pools().await;
        let stored = fixture(stored);
        let golden = fixture(golden);

        let resaved = resaved(&pools, stored.trim_end_matches('\n')).await;

        assert_eq!(resaved, golden.trim_end_matches('\n'));
    }
}
