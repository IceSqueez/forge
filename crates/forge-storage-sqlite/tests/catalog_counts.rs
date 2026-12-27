#![expect(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use forge_storage::DataProvider;
use forge_storage_sqlite::SqliteBackend;
use forge_types::{PermissionRung, TriggerInstance, TriggerInstanceId, Variant};
use rstest::rstest;

use crate::common;
use common::setup;

const COMMAND: &str = "twitch.command";
const FOLLOW: &str = "twitch.follow";

async fn saved_trigger(backend: &SqliteBackend, kind_id: &str, name: &str) -> TriggerInstanceId {
    let instance = TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: kind_id.to_owned(),
        name: name.to_owned(),
        overrides: BTreeMap::new(),
        enabled: true,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    };
    backend
        .trigger_instance_repo()
        .save(&instance)
        .await
        .expect("save trigger");
    instance.id
}

#[tokio::test]
async fn globals_count_excludes_archived_globals() {
    let backend = setup().await;
    let repo = backend.globals_repo();
    repo.set("kept", Variant::Int(1), true).await.expect("set");
    repo.set("archived", Variant::Int(2), true)
        .await
        .expect("set");
    repo.archive("archived").await.expect("archive");

    assert_eq!(repo.count().await.expect("count"), 1);
}

#[rstest]
#[case::no_kinds(&[], 0)]
#[case::one_kind_without_archived(&[COMMAND], 1)]
#[case::two_kinds(&[COMMAND, FOLLOW], 2)]
#[case::unknown_kind(&["never.stored"], 0)]
#[tokio::test]
async fn trigger_count_of_kinds_counts_live_triggers_of_named_kinds(
    #[case] kinds: &[&str],
    #[case] expected: usize,
) {
    let backend = setup().await;
    let repo = backend.trigger_instance_repo();
    saved_trigger(&backend, COMMAND, "kept").await;
    saved_trigger(&backend, FOLLOW, "other kind").await;
    let archived = saved_trigger(&backend, COMMAND, "archived").await;
    repo.archive(archived).await.expect("archive");
    let kinds: Vec<String> = kinds.iter().map(|kind| (*kind).to_owned()).collect();

    assert_eq!(repo.count_of_kinds(&kinds).await.expect("count"), expected);
}
