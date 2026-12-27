#![expect(clippy::expect_used, reason = "test fixtures")]
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use forge_storage::{
    OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, StorageError, unique_overlay_id,
};

use forge_storage_sqlite::{SqliteOverlayRepo, SqlitePools, apply_migrations, connect_pools};
use forge_types::OverlayCredential;
use forge_types::Variant;
use rstest::rstest;
use sqlx::SqlitePool;
use time::OffsetDateTime;

use crate::common;

const TOKEN_SHAPED_NAME: &str = "fgo_b8f1c07a4e2d";

async fn fresh() -> (SqliteOverlayRepo, common::Sandboxed<SqlitePools>) {
    let pools = common::migrated_pools().await;
    (SqliteOverlayRepo::new(pools.clone()), pools)
}

async fn row_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM overlays")
        .fetch_one(pool)
        .await
        .expect("count overlays")
}

async fn stored(repo: &SqliteOverlayRepo, id: &OverlayId) -> OverlayDefinition {
    repo.get(id)
        .await
        .expect("get overlay")
        .expect("overlay present")
}

fn refused_field(err: &StorageError) -> Option<&str> {
    match err {
        StorageError::ValidationFailed { field, .. } => Some(field.as_str()),
        _ => None,
    }
}

async fn three_overlays(repo: &SqliteOverlayRepo) -> Vec<(OverlayId, OverlayCredential)> {
    let mut created = Vec::new();
    for name in ["Alert Box", "Chat", "Goal Bar"] {
        let definition = repo.create(name, "forge.chat", 1).await.expect("create");
        created.push((definition.id, definition.credential));
    }
    created
}

mod create {
    use super::*;

    const CONCURRENT_CREATES: usize = 16;

    async fn concurrent_creates_of_one_name() -> (
        Vec<OverlayDefinition>,
        Arc<SqliteOverlayRepo>,
        tempfile::TempDir,
    ) {
        let dir = tempfile::tempdir().expect("temp dir");
        let url = common::database_url(&dir);
        let pools = connect_pools(&url).await.expect("connect");
        apply_migrations(pools.writer())
            .await
            .expect("apply migrations");
        let repo = Arc::new(SqliteOverlayRepo::new(pools));

        let creates: Vec<_> = (0..CONCURRENT_CREATES)
            .map(|_| {
                let repo = Arc::clone(&repo);
                tokio::spawn(async move { repo.create("Alert Box", "forge.chat", 1).await })
            })
            .collect();
        let mut created = Vec::new();
        for create in creates {
            created.push(
                create
                    .await
                    .expect("task")
                    .expect("every concurrent create succeeds"),
            );
        }
        (created, repo, dir)
    }

    #[tokio::test]
    async fn mints_id_against_stored_ids() {
        let (repo, _pools) = fresh().await;
        let first = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("first");

        let second = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("second");

        assert_eq!(
            second.id,
            unique_overlay_id("Alert Box", |candidate| candidate == &first.id)
        );
    }

    #[tokio::test]
    async fn positions_after_highest_survivor() {
        let (repo, _pools) = fresh().await;
        let first = repo.create("One", "forge.chat", 1).await.expect("one");
        let second = repo.create("Two", "forge.chat", 1).await.expect("two");
        repo.create("Three", "forge.chat", 1).await.expect("three");
        assert!(repo.delete(&first.id).await.expect("delete first"));
        assert!(repo.delete(&second.id).await.expect("delete second"));

        let fourth = repo.create("Four", "forge.chat", 1).await.expect("four");

        assert_eq!(fourth.position, 3);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_creates_get_distinct_ids() {
        let (created, _repo, _dir) = concurrent_creates_of_one_name().await;

        let ids: BTreeSet<String> = created.iter().map(|o| o.id.as_str().to_owned()).collect();

        assert_eq!(ids.len(), CONCURRENT_CREATES, "{ids:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_creates_store_consecutive_positions() {
        let (_created, repo, _dir) = concurrent_creates_of_one_name().await;

        let stored_positions: BTreeSet<i64> = repo
            .list()
            .await
            .expect("list")
            .iter()
            .map(|o| o.position)
            .collect();

        assert_eq!(
            stored_positions,
            (0..CONCURRENT_CREATES as i64).collect::<BTreeSet<_>>()
        );
    }

    #[tokio::test]
    async fn refuses_token_shaped_name() {
        let (repo, _pools) = fresh().await;

        let err = repo
            .create(TOKEN_SHAPED_NAME, "forge.chat", 1)
            .await
            .expect_err("token-shaped name must be refused");

        assert_eq!(refused_field(&err), Some("display_name"), "{err:?}");
    }

    #[tokio::test]
    async fn stores_no_row_when_refused() {
        let (repo, pools) = fresh().await;

        repo.create(TOKEN_SHAPED_NAME, "forge.chat", 1)
            .await
            .expect_err("token-shaped name must be refused");

        assert_eq!(row_count(pools.writer()).await, 0);
    }
}

mod save {
    use super::*;

    async fn save_never_minted() -> (
        SqliteOverlayRepo,
        common::Sandboxed<SqlitePools>,
        OverlayDefinition,
        OverlayDefinition,
        StorageError,
    ) {
        let (repo, pools) = fresh().await;
        let survivor = repo
            .create("Survivor", "forge.chat", 1)
            .await
            .expect("create the only real overlay");
        let mut fabricated = survivor.clone();
        fabricated.id = OverlayId::new("never-minted");
        fabricated.display_name = "Fabricated".to_owned();
        fabricated.credential = OverlayCredential::new("f".repeat(64));

        let err = repo
            .save(&fabricated)
            .await
            .expect_err("save must not insert an overlay the repo never minted");
        (repo, pools, survivor, fabricated, err)
    }

    #[tokio::test]
    async fn rename_keeps_minted_id() {
        let (repo, pools) = fresh().await;
        let mut definition = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("create overlay");
        let minted_id = definition.id.clone();

        definition.display_name = "Chat Overlay".to_owned();
        repo.save(&definition).await.expect("save rename");

        assert_eq!(
            (
                row_count(pools.writer()).await,
                stored(&repo, &minted_id).await.display_name,
            ),
            (1, "Chat Overlay".to_owned())
        );
    }

    #[tokio::test]
    async fn round_trips_unknown_kind_config() {
        let (repo, _pools) = fresh().await;
        let mut definition = repo
            .create("Round Trip", "forge.chat", 1)
            .await
            .expect("create overlay");
        let mut config = OverlayConfig::new();
        config.insert("count".to_owned(), Variant::Int(-42));
        config.insert("ratio".to_owned(), Variant::Float(1.5));
        config.insert("visible".to_owned(), Variant::Bool(false));
        config.insert(
            "label".to_owned(),
            Variant::String("Привіт \"quoted\" \\ back".to_owned()),
        );
        config.insert(
            "at".to_owned(),
            Variant::Datetime(
                OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("fixed timestamp"),
            ),
        );
        config.insert(
            "items".to_owned(),
            Variant::Array(vec![Variant::Int(1), Variant::String(String::new())]),
        );
        config.insert(
            "nested".to_owned(),
            Variant::Object(BTreeMap::from([("k".to_owned(), Variant::Bool(true))])),
        );
        definition.kind_id = "vendor.unregistered.kind".to_owned();
        definition.config = config.clone();
        definition.config_schema_version = u32::MAX;
        definition.generator_version = 7;
        definition.source_overrides = vec!["index.html".to_owned(), String::new()];
        definition.enabled = false;

        repo.save(&definition).await.expect("save definition");

        let reloaded = stored(&repo, &definition.id).await;
        assert_eq!(
            (
                reloaded.kind_id,
                reloaded.config,
                reloaded.config_schema_version,
                reloaded.generator_version,
                reloaded.source_overrides,
                reloaded.enabled,
            ),
            (
                "vendor.unregistered.kind".to_owned(),
                config,
                u32::MAX,
                7,
                definition.source_overrides,
                false,
            )
        );
    }

    #[tokio::test]
    async fn keeps_created_at() {
        let (repo, _pools) = fresh().await;
        let mut definition = repo
            .create("Timestamps", "forge.chat", 1)
            .await
            .expect("create overlay");
        let created_at = definition.created_at;
        definition.created_at = OffsetDateTime::from_unix_timestamp(0).expect("epoch");

        repo.save(&definition).await.expect("save definition");

        assert_eq!(
            stored(&repo, &definition.id)
                .await
                .created_at
                .unix_timestamp(),
            created_at.unix_timestamp()
        );
    }

    #[tokio::test]
    async fn restamps_updated_at() {
        let (repo, _pools) = fresh().await;
        let mut definition = repo
            .create("Timestamps", "forge.chat", 1)
            .await
            .expect("create overlay");
        let created_at = definition.created_at;
        definition.updated_at = OffsetDateTime::from_unix_timestamp(0).expect("epoch");

        repo.save(&definition).await.expect("save definition");

        assert!(stored(&repo, &definition.id).await.updated_at >= created_at);
    }

    #[tokio::test]
    async fn returns_not_found_when_id_never_minted() {
        let (_repo, _pools, _survivor, _fabricated, err) = save_never_minted().await;

        assert!(
            matches!(&err, StorageError::NotFound { key } if key == "never-minted"),
            "unexpected error variant: {err:?}"
        );
    }

    #[tokio::test]
    async fn inserts_no_row_when_id_never_minted() {
        let (_repo, pools, _survivor, _fabricated, _err) = save_never_minted().await;

        assert_eq!(row_count(pools.writer()).await, 1);
    }

    #[tokio::test]
    async fn leaves_existing_overlay_untouched_when_id_never_minted() {
        let (repo, _pools, survivor, _fabricated, _err) = save_never_minted().await;

        assert_eq!(stored(&repo, &survivor.id).await.display_name, "Survivor");
    }

    #[tokio::test]
    async fn mints_no_working_credential_when_id_never_minted() {
        let (repo, _pools, _survivor, fabricated, _err) = save_never_minted().await;

        assert!(
            repo.get_by_credential(&fabricated.credential)
                .await
                .expect("lookup by the fabricated credential")
                .is_none()
        );
    }

    #[tokio::test]
    async fn preserves_stored_credential_text() {
        const SAVED_CREDENTIAL: &str = "2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d";
        let (repo, pools) = fresh().await;
        let created = repo
            .create("Saved", "forge.chat", 1)
            .await
            .expect("create overlay");
        sqlx::query("UPDATE overlays SET credential = ? WHERE id = ?")
            .bind(SAVED_CREDENTIAL)
            .bind(created.id.as_str())
            .execute(pools.writer())
            .await
            .expect("plant a saved credential");
        let loaded = stored(&repo, &created.id).await;

        repo.save(&loaded).await.expect("save");

        let on_disk: String = sqlx::query_scalar("SELECT credential FROM overlays WHERE id = ?")
            .bind(created.id.as_str())
            .fetch_one(pools.writer())
            .await
            .expect("read the column");
        assert_eq!(on_disk, SAVED_CREDENTIAL);
    }

    async fn save_duplicate_credential() -> (
        common::Sandboxed<SqlitePools>,
        OverlayCredential,
        StorageError,
    ) {
        let (repo, pools) = fresh().await;
        let first = repo.create("First", "forge.chat", 1).await.expect("first");
        let mut second = repo
            .create("Second", "forge.chat", 1)
            .await
            .expect("second");
        second.credential = first.credential.clone();

        let err = repo
            .save(&second)
            .await
            .expect_err("the unique index must reject a shared credential");
        (pools, first.credential, err)
    }

    #[tokio::test]
    async fn rejects_duplicate_credential() {
        let (_pools, _credential, err) = save_duplicate_credential().await;

        assert!(
            matches!(err, StorageError::ConstraintViolated { .. }),
            "unexpected error variant: {err:?}"
        );
    }

    #[tokio::test]
    async fn duplicate_credential_error_omits_token() {
        let (_pools, credential, err) = save_duplicate_credential().await;

        assert!(!err.to_string().contains(credential.expose()));
    }

    #[tokio::test]
    async fn refuses_token_shaped_id() {
        let (repo, _pools) = fresh().await;
        let mut definition = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("create overlay");
        definition.id = OverlayId::new("fgo_shadow");

        let err = repo
            .save(&definition)
            .await
            .expect_err("a token-shaped identity must be refused");

        assert_eq!(refused_field(&err), Some("id"), "{err:?}");
    }
}

mod get_by_credential {
    use super::*;

    #[derive(Clone, Copy)]
    enum NearMiss {
        Empty,
        Garbage,
        Truncated,
        Extended,
        Uppercased,
    }

    impl NearMiss {
        fn of(self, full: &str) -> String {
            match self {
                NearMiss::Empty => String::new(),
                NearMiss::Garbage => "not-a-credential".to_owned(),
                NearMiss::Truncated => full[..full.len() - 1].to_owned(),
                NearMiss::Extended => format!("{full}0"),
                NearMiss::Uppercased => full.to_uppercase(),
            }
        }
    }

    #[tokio::test]
    async fn returns_exact_match() {
        let (repo, _pools) = fresh().await;
        let target = repo
            .create("Target", "forge.chat", 1)
            .await
            .expect("target");
        repo.create("Other", "forge.chat", 1).await.expect("other");

        let hit = repo
            .get_by_credential(&target.credential)
            .await
            .expect("lookup by credential")
            .map(|d| d.id);

        assert_eq!(hit, Some(target.id));
    }

    #[rstest]
    #[case::empty(NearMiss::Empty)]
    #[case::garbage(NearMiss::Garbage)]
    #[case::truncated(NearMiss::Truncated)]
    #[case::extended(NearMiss::Extended)]
    #[case::uppercased(NearMiss::Uppercased)]
    #[tokio::test]
    async fn returns_none_for_near_miss(#[case] near_miss: NearMiss) {
        let (repo, _pools) = fresh().await;
        let target = repo
            .create("Target", "forge.chat", 1)
            .await
            .expect("target");
        let candidate = OverlayCredential::new(near_miss.of(target.credential.expose()));

        assert!(
            repo.get_by_credential(&candidate)
                .await
                .expect("lookup by near-miss credential")
                .is_none()
        );
    }

    #[tokio::test]
    async fn resolves_credential_already_on_disk() {
        const SAVED_CREDENTIAL: &str = "2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d";
        let (repo, pools) = fresh().await;
        let created = repo
            .create("Saved", "forge.chat", 1)
            .await
            .expect("create overlay");
        sqlx::query("UPDATE overlays SET credential = ? WHERE id = ?")
            .bind(SAVED_CREDENTIAL)
            .bind(created.id.as_str())
            .execute(pools.writer())
            .await
            .expect("plant a saved credential");

        let hit = repo
            .get_by_credential(&OverlayCredential::new(SAVED_CREDENTIAL))
            .await
            .expect("lookup")
            .map(|d| d.id);

        assert_eq!(hit, Some(created.id));
    }
}

mod set_enabled {
    use super::*;

    #[tokio::test]
    async fn stores_flag() {
        let (repo, _pools) = fresh().await;
        let definition = repo
            .create("Toggle", "forge.chat", 1)
            .await
            .expect("create");
        assert!(definition.enabled, "fresh overlay starts enabled");

        assert!(
            repo.set_enabled(&definition.id, false)
                .await
                .expect("set_enabled")
        );

        assert!(!stored(&repo, &definition.id).await.enabled);
    }
}

mod delete {
    use super::*;

    #[tokio::test]
    async fn removes_row() {
        let (repo, pools) = fresh().await;
        let definition = repo
            .create("Doomed", "forge.chat", 1)
            .await
            .expect("create");

        assert!(repo.delete(&definition.id).await.expect("delete"));

        assert_eq!(row_count(pools.writer()).await, 0);
    }
}

mod list {
    use super::*;

    #[tokio::test]
    async fn orders_by_position_then_name() {
        let (repo, _pools) = fresh().await;
        let mut zeta = repo.create("Zeta", "forge.chat", 1).await.expect("zeta");
        let mut beta = repo.create("Beta", "forge.chat", 1).await.expect("beta");
        let mut alpha = repo.create("Alpha", "forge.chat", 1).await.expect("alpha");
        zeta.position = 0;
        beta.position = 1;
        alpha.position = 1;
        for definition in [&zeta, &beta, &alpha] {
            repo.save(definition).await.expect("save position");
        }

        let ids: Vec<String> = repo
            .list()
            .await
            .expect("list overlays")
            .into_iter()
            .map(|d| d.id.as_str().to_owned())
            .collect();

        assert_eq!(ids, vec!["zeta", "alpha", "beta"]);
    }
}

mod get {
    use super::*;

    #[rstest]
    #[case::config("UPDATE overlays SET config = ? WHERE id = ?", "not json".to_owned())]
    #[case::source_overrides(
        "UPDATE overlays SET source_overrides = ? WHERE id = ?",
        "{}".to_owned()
    )]
    #[case::created_at(
        "UPDATE overlays SET created_at = ? WHERE id = ?",
        i64::MAX.to_string()
    )]
    #[tokio::test]
    async fn returns_parse_error_for_corrupt_column(
        #[case] update_sql: &'static str,
        #[case] value: String,
    ) {
        let (repo, pools) = fresh().await;
        let definition = repo
            .create("Corrupt", "forge.chat", 1)
            .await
            .expect("create");
        sqlx::query(update_sql)
            .bind(&value)
            .bind(definition.id.as_str())
            .execute(pools.writer())
            .await
            .expect("corrupt the row");

        let err = repo
            .get(&definition.id)
            .await
            .expect_err("a corrupt row must not decode");

        assert!(matches!(err, StorageError::Parse(_)), "{err:?}");
    }

    #[tokio::test]
    async fn returns_none_when_id_unknown() {
        let (repo, _pools) = fresh().await;

        assert!(
            repo.get(&OverlayId::new("absent"))
                .await
                .expect("get")
                .is_none()
        );
    }
}

mod unknown_id {
    use super::*;

    #[derive(Clone, Copy)]
    enum Write {
        SetEnabled,
        Delete,
        Rename,
        UpdateConfig,
    }

    #[rstest]
    #[case::set_enabled(Write::SetEnabled)]
    #[case::delete(Write::Delete)]
    #[case::rename(Write::Rename)]
    #[case::update_config(Write::UpdateConfig)]
    #[tokio::test]
    async fn write_reports_no_match(#[case] write: Write) {
        let (repo, _pools) = fresh().await;
        let missing = OverlayId::new("absent");

        let matched = match write {
            Write::SetEnabled => repo.set_enabled(&missing, true).await,
            Write::Delete => repo.delete(&missing).await,
            Write::Rename => repo.rename(&missing, "x").await,
            Write::UpdateConfig => {
                repo.update_config(&missing, &OverlayConfig::default())
                    .await
            }
        }
        .expect("write");

        assert!(!matched);
    }
}

mod reissue_all_credentials {
    use super::*;

    #[tokio::test]
    async fn returns_every_overlay_id() {
        let (repo, _pools) = fresh().await;
        let before = three_overlays(&repo).await;

        let reissued = repo.reissue_all_credentials().await.expect("reissue");

        assert_eq!(
            reissued,
            before.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn retires_old_credentials() {
        let (repo, _pools) = fresh().await;
        let before = three_overlays(&repo).await;

        repo.reissue_all_credentials().await.expect("reissue");

        for (id, old) in &before {
            assert!(
                repo.get_by_credential(old).await.expect("lookup").is_none(),
                "{id} still answers to its old credential"
            );
        }
    }

    #[tokio::test]
    async fn new_credentials_resolve_to_their_overlay() {
        let (repo, _pools) = fresh().await;
        let before = three_overlays(&repo).await;

        repo.reissue_all_credentials().await.expect("reissue");

        for (id, _) in &before {
            let current = stored(&repo, id).await;
            assert_eq!(
                repo.get_by_credential(&current.credential)
                    .await
                    .expect("lookup")
                    .map(|d| d.id),
                Some(id.clone())
            );
        }
    }

    #[tokio::test]
    async fn issues_distinct_credentials() {
        let (repo, _pools) = fresh().await;
        let before = three_overlays(&repo).await;

        repo.reissue_all_credentials().await.expect("reissue");

        let mut fresh_credentials = BTreeSet::new();
        for (id, _) in &before {
            fresh_credentials.insert(stored(&repo, id).await.credential.expose().to_owned());
        }
        assert_eq!(fresh_credentials.len(), before.len());
    }

    #[tokio::test]
    async fn returns_empty_when_no_overlays() {
        let (repo, _pools) = fresh().await;

        assert!(
            repo.reissue_all_credentials()
                .await
                .expect("reissue")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn keeps_old_credentials_when_reissue_fails_part_way() {
        let (repo, pools) = fresh().await;
        let before = three_overlays(&repo).await;
        assert_eq!(before[1].0.as_str(), "chat");
        sqlx::query(
            "CREATE TRIGGER refuse_reissue BEFORE UPDATE OF credential ON overlays \
             WHEN OLD.id = 'chat' BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .execute(pools.writer())
        .await
        .expect("install failing trigger");

        repo.reissue_all_credentials()
            .await
            .expect_err("reissue must fail on the refused row");

        for (id, old) in &before {
            assert_eq!(
                repo.get_by_credential(old)
                    .await
                    .expect("lookup")
                    .map(|d| d.id),
                Some(id.clone()),
                "{id} lost its credential to a rolled-back reissue"
            );
        }
    }
}

mod rename {
    use super::*;

    #[derive(Clone, Copy)]
    enum Route {
        Save,
        Rename,
    }

    #[rstest]
    #[case::via_save(Route::Save)]
    #[case::via_rename(Route::Rename)]
    #[tokio::test]
    async fn refuses_token_shaped_name(#[case] route: Route) {
        let (repo, _pools) = fresh().await;
        let mut definition = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("create overlay");

        let err = match route {
            Route::Save => {
                definition.display_name = TOKEN_SHAPED_NAME.to_owned();
                repo.save(&definition).await.map(|()| true)
            }
            Route::Rename => repo.rename(&definition.id, TOKEN_SHAPED_NAME).await,
        }
        .expect_err("token-shaped rename must be refused");

        assert_eq!(refused_field(&err), Some("display_name"), "{err:?}");
    }

    #[rstest]
    #[case::via_save(Route::Save)]
    #[case::via_rename(Route::Rename)]
    #[tokio::test]
    async fn keeps_stored_name_when_refused(#[case] route: Route) {
        let (repo, _pools) = fresh().await;
        let mut definition = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("create overlay");

        match route {
            Route::Save => {
                definition.display_name = TOKEN_SHAPED_NAME.to_owned();
                repo.save(&definition).await.map(|()| true)
            }
            Route::Rename => repo.rename(&definition.id, TOKEN_SHAPED_NAME).await,
        }
        .expect_err("token-shaped rename must be refused");

        assert_eq!(
            stored(&repo, &definition.id).await.display_name,
            "Alert Box"
        );
    }

    #[tokio::test]
    async fn changes_only_display_name() {
        let (repo, _pools) = fresh().await;
        let created = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("create overlay");
        let config =
            OverlayConfig::from([("accent".to_owned(), Variant::String("red".to_owned()))]);
        repo.update_config(&created.id, &config)
            .await
            .expect("update_config");
        repo.set_enabled(&created.id, false).await.expect("disable");
        repo.reissue_all_credentials().await.expect("reissue");
        let before = stored(&repo, &created.id).await;

        assert!(repo.rename(&created.id, "Renamed").await.expect("rename"));

        let after = stored(&repo, &created.id).await;
        assert_eq!(
            (
                after.display_name.as_str(),
                after.enabled,
                after.credential.expose(),
                &after.config
            ),
            ("Renamed", false, before.credential.expose(), &config)
        );
    }
}

mod update_config {
    use super::*;

    #[tokio::test]
    async fn changes_only_config() {
        let (repo, _pools) = fresh().await;
        let created = repo
            .create("Alert Box", "forge.chat", 1)
            .await
            .expect("create overlay");
        repo.set_enabled(&created.id, false).await.expect("disable");
        repo.reissue_all_credentials().await.expect("reissue");
        repo.rename(&created.id, "Renamed").await.expect("rename");
        let before = stored(&repo, &created.id).await;
        let config =
            OverlayConfig::from([("accent".to_owned(), Variant::String("red".to_owned()))]);

        assert!(
            repo.update_config(&created.id, &config)
                .await
                .expect("update_config")
        );

        let after = stored(&repo, &created.id).await;
        assert_eq!(
            (
                &after.config,
                after.enabled,
                after.credential.expose(),
                after.display_name.as_str()
            ),
            (&config, false, before.credential.expose(), "Renamed")
        );
    }
}
