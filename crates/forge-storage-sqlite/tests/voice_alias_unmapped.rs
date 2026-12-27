#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_speech_types::{AliasId, AliasState, EngineId, VoiceAlias, VoiceId};
use forge_storage::{DataProvider, StoreChange, ViewerRepo, VoiceAliasRepo};
use forge_storage_sqlite::{SqliteViewerRepo, SqliteVoiceAliasRepo};
use forge_types::PlatformId;
use rstest::rstest;
use sqlx::SqlitePool;

use crate::common;

const ALIAS_ID: &str = "alias-1";
const BACKDATED_MS: i64 = 1_000;

struct Fixture {
    aliases: SqliteVoiceAliasRepo,
    viewers: SqliteViewerRepo,
    raw: SqlitePool,
    _pools: common::Sandboxed<forge_storage_sqlite::SqlitePools>,
}

async fn setup() -> Fixture {
    let pools = common::migrated_pools().await;
    Fixture {
        aliases: SqliteVoiceAliasRepo::new((*pools).clone()),
        viewers: SqliteViewerRepo::new((*pools).clone()),
        raw: pools.writer().clone(),
        _pools: pools,
    }
}

fn alias(alias_key: &str) -> VoiceAlias {
    alias_with_id(ALIAS_ID, alias_key)
}

fn alias_with_id(id: &str, alias_key: &str) -> VoiceAlias {
    VoiceAlias {
        id: AliasId::from_string(id.to_owned()),
        alias_key: alias_key.to_owned(),
        viewer_name: String::new(),
        engine_id: EngineId("piper".to_owned()),
        voice_id: VoiceId("amy".to_owned()),
        pitch_semitones: None,
        rate_multiplier: None,
        state: AliasState::Active,
    }
}

impl Fixture {
    async fn upsert(&self, alias_key: &str) {
        self.aliases
            .upsert(&alias(alias_key))
            .await
            .expect("upsert");
    }

    async fn backdate(&self) {
        sqlx::query("UPDATE voice_aliases SET unmapped_since = ?")
            .bind(BACKDATED_MS)
            .execute(&self.raw)
            .await
            .expect("backdate");
    }

    async fn unmapped_since(&self) -> Option<i64> {
        sqlx::query_scalar("SELECT unmapped_since FROM voice_aliases")
            .fetch_one(&self.raw)
            .await
            .expect("the alias row")
    }
}

impl Fixture {
    async fn sight(&self, platform: PlatformId, viewer_id: &str, username: &str) {
        self.viewers
            .record_messages(&[forge_storage::ViewerMessage {
                platform,
                viewer_id: viewer_id.to_owned(),
                username: username.to_owned(),
            }])
            .await
            .expect("viewer");
    }

    async fn upsert_with_id(&self, id: &str, alias_key: &str) {
        self.aliases
            .upsert(&alias_with_id(id, alias_key))
            .await
            .expect("upsert");
    }

    async fn portable_keys(&self) -> Vec<String> {
        self.aliases
            .list_portable()
            .await
            .expect("portable aliases")
            .into_iter()
            .map(|alias| alias.alias_key)
            .collect()
    }
}

async fn portable_keys_of(backend: &forge_storage_sqlite::SqliteBackend) -> Vec<String> {
    backend
        .voice_alias_repo()
        .list_portable()
        .await
        .expect("portable aliases")
        .into_iter()
        .map(|alias| alias.alias_key)
        .collect()
}

async fn write_id_keyed(backend: &forge_storage_sqlite::SqliteBackend, alias_key: &str) {
    backend
        .commit_changes(&[StoreChange::UpsertIdKeyedVoiceAlias(Box::new(alias(
            alias_key,
        )))])
        .await
        .expect("id-keyed alias write");
}

mod upsert {
    use super::*;

    #[tokio::test]
    async fn maps_alias_keyed_by_known_viewer_id() {
        let fx = setup().await;
        fx.sight(PlatformId::Twitch, "42", "ann").await;

        fx.upsert("twitch:42").await;

        assert_eq!(fx.unmapped_since().await, None);
    }

    #[rstest]
    #[case::unknown_viewer_id("twitch:42")]
    #[case::bare_name("ann")]
    #[case::capitalized_platform_scope("Twitch:42")]
    #[tokio::test]
    async fn marks_alias_provisional_when_viewer_unknown(#[case] alias_key: &str) {
        let fx = setup().await;

        fx.upsert(alias_key).await;

        assert!(fx.unmapped_since().await.is_some());
    }

    #[tokio::test]
    async fn resave_under_same_key_keeps_first_unmapped_since() {
        let fx = setup().await;
        fx.upsert("ann").await;
        fx.backdate().await;

        fx.upsert("ann").await;

        assert_eq!(fx.unmapped_since().await, Some(BACKDATED_MS));
    }

    #[tokio::test]
    async fn rekey_to_unknown_key_restarts_unmapped_since() {
        let fx = setup().await;
        fx.upsert("ann").await;
        fx.backdate().await;

        fx.upsert("bea").await;

        assert!(
            fx.unmapped_since()
                .await
                .is_some_and(|since| since > BACKDATED_MS)
        );
    }

    #[tokio::test]
    async fn rekey_to_known_viewer_id_clears_unmapped_since() {
        let fx = setup().await;
        fx.sight(PlatformId::Kick, "7", "ann").await;
        fx.upsert("ann").await;

        fx.upsert("kick:7").await;

        assert_eq!(fx.unmapped_since().await, None);
    }
}

mod list_portable {
    use super::*;

    #[tokio::test]
    async fn excludes_provisional_aliases() {
        let fx = setup().await;
        fx.sight(PlatformId::Twitch, "42", "ann").await;
        fx.upsert_with_id("mapped", "twitch:42").await;
        fx.upsert_with_id("provisional", "bob").await;

        assert_eq!(fx.portable_keys().await, ["twitch:42"]);
    }

    #[tokio::test]
    async fn omits_viewer_name_of_known_viewer() {
        let fx = setup().await;
        fx.sight(PlatformId::Twitch, "42", "ann").await;
        fx.upsert("twitch:42").await;

        let names: Vec<String> = fx
            .aliases
            .list_portable()
            .await
            .expect("portable aliases")
            .into_iter()
            .map(|alias| alias.viewer_name)
            .collect();

        assert_eq!(names, [""]);
    }

    #[tokio::test]
    async fn orders_by_alias_key() {
        let fx = setup().await;
        for (id, platform, viewer_id, username) in [
            ("a", PlatformId::Twitch, "9", "ann"),
            ("b", PlatformId::Kick, "1", "zed"),
            ("c", PlatformId::Twitch, "10", "bob"),
        ] {
            fx.sight(platform, viewer_id, username).await;
            fx.upsert_with_id(id, &format!("{}:{viewer_id}", platform.as_str()))
                .await;
        }

        assert_eq!(
            fx.portable_keys().await,
            ["kick:1", "twitch:10", "twitch:9"]
        );
    }
}

mod id_keyed_write {
    use super::*;

    #[rstest]
    #[case::platform_scoped_maps_without_known_viewer("twitch:42", &["twitch:42"])]
    #[case::unscoped_stays_provisional("ann", &[])]
    #[tokio::test]
    async fn stores_alias_portable_only_when_platform_scoped(
        #[case] alias_key: &str,
        #[case] expected: &[&str],
    ) {
        let backend = common::setup().await;

        write_id_keyed(&backend, alias_key).await;

        assert_eq!(portable_keys_of(&backend).await, expected);
    }

    #[tokio::test]
    async fn clears_provisional_mark_of_same_alias() {
        let backend = common::setup().await;
        backend
            .voice_alias_repo()
            .upsert(&alias("twitch:42"))
            .await
            .expect("provisional alias");

        write_id_keyed(&backend, "twitch:42").await;

        assert_eq!(portable_keys_of(&backend).await, ["twitch:42"]);
    }
}
