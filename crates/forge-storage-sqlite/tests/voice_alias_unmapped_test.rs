#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_speech_types::{AliasId, AliasState, EngineId, VoiceAlias, VoiceId};
use forge_storage::{ViewerRepo, VoiceAliasRepo};
use forge_storage_sqlite::{SqliteViewerRepo, SqliteVoiceAliasRepo};
use forge_types::PlatformId;
use sqlx::SqlitePool;

mod common;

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
    VoiceAlias {
        id: AliasId::from_string(ALIAS_ID.to_owned()),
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

#[tokio::test]
async fn an_alias_keyed_by_a_known_viewer_id_is_stored_as_mapped() {
    let fx = setup().await;
    fx.viewers
        .record_message(PlatformId::Twitch, "42", "ann")
        .await
        .expect("viewer");

    fx.upsert("twitch:42").await;

    assert_eq!(fx.unmapped_since().await, None);
}

#[tokio::test]
async fn an_alias_keyed_by_an_unknown_viewer_is_stored_as_provisional() {
    for alias_key in ["twitch:42", "ann", "Twitch:42"] {
        let fx = setup().await;

        fx.upsert(alias_key).await;

        assert!(fx.unmapped_since().await.is_some(), "{alias_key}");
    }
}

#[tokio::test]
async fn re_saving_a_provisional_alias_under_the_same_key_keeps_its_first_unmapped_since() {
    let fx = setup().await;
    fx.upsert("ann").await;
    fx.backdate().await;

    fx.upsert("ann").await;

    assert_eq!(fx.unmapped_since().await, Some(BACKDATED_MS));
}

#[tokio::test]
async fn moving_a_provisional_alias_to_another_unknown_key_restarts_its_unmapped_since() {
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
async fn moving_a_provisional_alias_onto_a_known_viewer_id_clears_its_unmapped_since() {
    let fx = setup().await;
    fx.viewers
        .record_message(PlatformId::Kick, "7", "ann")
        .await
        .expect("viewer");
    fx.upsert("ann").await;

    fx.upsert("kick:7").await;

    assert_eq!(fx.unmapped_since().await, None);
}
