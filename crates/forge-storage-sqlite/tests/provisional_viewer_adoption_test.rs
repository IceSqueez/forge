#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{UserGlobalKey, UserGlobalsRepo, ViewerMessage, ViewerRepo};
use forge_storage_sqlite::{SqlitePools, SqliteUserGlobalsRepo, SqliteViewerRepo};
use forge_types::{PlatformId, Variant};
use sqlx::SqlitePool;

use crate::common;

const BROADCASTER: &str = "bc1";
const POINTS: &str = "points";
const UNMAPPED_SINCE_MS: i64 = 1_000;

struct Fixture {
    user_globals: SqliteUserGlobalsRepo,
    viewers: SqliteViewerRepo,
    raw: SqlitePool,
    _pools: common::Sandboxed<SqlitePools>,
}

async fn setup() -> Fixture {
    let pools = common::migrated_pools().await;
    Fixture {
        user_globals: SqliteUserGlobalsRepo::new((*pools).clone()),
        viewers: SqliteViewerRepo::new((*pools).clone()),
        raw: pools.writer().clone(),
        _pools: pools,
    }
}

fn provisional(login: &str) -> UserGlobalKey {
    UserGlobalKey::for_login(BROADCASTER, login, POINTS)
}

fn by_id(platform: PlatformId, viewer_id: &str) -> UserGlobalKey {
    UserGlobalKey::for_viewer(BROADCASTER, platform, viewer_id, POINTS)
}

fn sighting(platform: PlatformId, viewer_id: &str, username: &str) -> ViewerMessage {
    ViewerMessage {
        platform,
        viewer_id: viewer_id.to_owned(),
        username: username.to_owned(),
    }
}

impl Fixture {
    async fn viewer(&self, platform: &str, viewer_id: &str, username: &str, last_seen_at: i64) {
        sqlx::query(
            "INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
             VALUES (?, ?, ?, 0, ?)",
        )
        .bind(platform)
        .bind(viewer_id)
        .bind(username)
        .bind(last_seen_at)
        .execute(&self.raw)
        .await
        .expect("a viewer row");
    }

    async fn user_global(&self, platform: &str, user_id: &str, value: i64, last_modified: i64) {
        sqlx::query(
            "INSERT INTO user_globals
                 (broadcaster_id, platform, user_id, name, value, type_tag, last_modified,
                  unmapped_since)
             VALUES (?, ?, ?, ?, ?, 'int', ?, CASE WHEN ? = '' THEN ? END)",
        )
        .bind(BROADCASTER)
        .bind(platform)
        .bind(user_id)
        .bind(POINTS)
        .bind(format!(r#"{{"type":"int","value":{value}}}"#))
        .bind(last_modified)
        .bind(platform)
        .bind(UNMAPPED_SINCE_MS)
        .execute(&self.raw)
        .await
        .expect("a user global row");
    }

    async fn alias(&self, id: &str, alias_key: &str, unmapped_since: Option<i64>) {
        sqlx::query(
            "INSERT INTO voice_aliases (id, alias_key, engine_id, voice_id, unmapped_since)
             VALUES (?, ?, 'piper', 'amy', ?)",
        )
        .bind(id)
        .bind(alias_key)
        .bind(unmapped_since)
        .execute(&self.raw)
        .await
        .expect("an alias row");
    }

    async fn alias_row(&self, id: &str) -> (String, bool) {
        let (alias_key, unmapped_since): (String, Option<i64>) =
            sqlx::query_as("SELECT alias_key, unmapped_since FROM voice_aliases WHERE id = ?")
                .bind(id)
                .fetch_one(&self.raw)
                .await
                .expect("the alias row");
        (alias_key, unmapped_since.is_some())
    }

    async fn get(&self, key: &UserGlobalKey) -> Option<Variant> {
        self.user_globals.get(key).await.expect("get")
    }

    async fn see(&self, messages: &[ViewerMessage]) {
        self.viewers
            .record_messages(messages)
            .await
            .expect("record messages");
    }

    async fn find(
        &self,
        login: &str,
        platform: Option<PlatformId>,
    ) -> Option<(PlatformId, String)> {
        self.user_globals
            .find_viewer(login, platform)
            .await
            .expect("find viewer")
    }
}

#[tokio::test]
async fn find_viewer_matches_the_login_regardless_of_case() {
    let fx = setup().await;
    fx.viewer("twitch", "t-1", "Alice", 0).await;

    for login in ["alice", "ALICE", "Alice"] {
        assert_eq!(
            fx.find(login, None).await,
            Some((PlatformId::Twitch, "t-1".to_owned())),
            "{login}"
        );
    }
}

#[tokio::test]
async fn find_viewer_is_none_for_an_unknown_login() {
    let fx = setup().await;
    fx.viewer("twitch", "t-1", "alice", 0).await;

    assert_eq!(fx.find("bob", Some(PlatformId::Twitch)).await, None);
}

#[tokio::test]
async fn find_viewer_takes_the_preferred_platform_when_the_name_spans_platforms() {
    let fx = setup().await;
    fx.viewer("twitch", "t-1", "alice", 200).await;
    fx.viewer("kick", "k-1", "alice", 100).await;

    assert_eq!(
        fx.find("alice", Some(PlatformId::Kick)).await,
        Some((PlatformId::Kick, "k-1".to_owned()))
    );
}

#[tokio::test]
async fn find_viewer_is_none_when_the_name_spans_platforms_without_a_matching_preference() {
    let fx = setup().await;
    fx.viewer("twitch", "t-1", "alice", 200).await;
    fx.viewer("kick", "k-1", "alice", 100).await;

    for preference in [None, Some(PlatformId::YouTube)] {
        assert_eq!(fx.find("alice", preference).await, None, "{preference:?}");
    }
}

#[tokio::test]
async fn find_viewer_without_a_holder_on_the_preferred_platform_takes_the_only_holder_elsewhere() {
    let fx = setup().await;
    fx.viewer("twitch", "t-1", "alice", 0).await;

    assert_eq!(
        fx.find("alice", Some(PlatformId::Kick)).await,
        Some((PlatformId::Twitch, "t-1".to_owned()))
    );
}

#[tokio::test]
async fn find_viewer_ignores_youtube_and_unknown_platform_rows() {
    let fx = setup().await;
    fx.viewer("youtube", "y-1", "alice", 300).await;
    fx.viewer("trovo", "x-1", "alice", 200).await;
    fx.viewer("kick", "k-1", "alice", 100).await;

    assert_eq!(
        fx.find("alice", None).await,
        Some((PlatformId::Kick, "k-1".to_owned()))
    );
    assert_eq!(fx.find("alice", Some(PlatformId::YouTube)).await, None);
}

#[tokio::test]
async fn find_viewer_never_resolves_a_youtube_only_name() {
    let fx = setup().await;
    fx.viewer("youtube", "y-1", "alice", 0).await;

    assert_eq!(fx.find("alice", Some(PlatformId::YouTube)).await, None);
}

#[tokio::test]
async fn find_viewer_is_none_when_two_viewers_on_one_platform_share_the_name() {
    let fx = setup().await;
    fx.viewer("twitch", "t-1", "alice", 100).await;
    fx.viewer("twitch", "t-2", "Alice", 200).await;

    assert_eq!(fx.find("alice", Some(PlatformId::Twitch)).await, None);
}

#[tokio::test]
async fn adopt_login_moves_every_provisional_row_of_the_login_onto_the_viewer() {
    let fx = setup().await;
    fx.user_global("", "alice", 10, 100).await;
    fx.user_global("", "bob", 5, 100).await;

    let moved = fx
        .user_globals
        .adopt_login(PlatformId::Twitch, "t-1", "alice")
        .await
        .expect("adopt");

    assert_eq!(moved, 1);
    assert_eq!(
        (
            fx.get(&by_id(PlatformId::Twitch, "t-1")).await,
            fx.get(&provisional("alice")).await,
            fx.get(&provisional("bob")).await,
        ),
        (Some(Variant::Int(10)), None, Some(Variant::Int(5)))
    );
}

#[tokio::test]
async fn adopt_login_keeps_the_newer_of_the_provisional_and_the_id_keyed_value() {
    for (provisional_at, id_at, expected) in [(200, 100, 10), (100, 200, 20)] {
        let fx = setup().await;
        fx.user_global("", "alice", 10, provisional_at).await;
        fx.user_global("twitch", "t-1", 20, id_at).await;

        fx.user_globals
            .adopt_login(PlatformId::Twitch, "t-1", "alice")
            .await
            .expect("adopt");

        assert_eq!(
            (
                fx.get(&by_id(PlatformId::Twitch, "t-1")).await,
                fx.get(&provisional("alice")).await,
            ),
            (Some(Variant::Int(expected)), None),
            "provisional at {provisional_at}, id at {id_at}"
        );
    }
}

#[tokio::test]
async fn adopt_login_refuses_youtube_and_a_login_held_by_another_viewer() {
    for (label, platform, viewer_id) in [
        ("youtube", PlatformId::YouTube, "y-1"),
        ("held by kick:k-1", PlatformId::Twitch, "t-1"),
    ] {
        let fx = setup().await;
        fx.viewer("kick", "k-1", "alice", 0).await;
        fx.user_global("", "alice", 10, 100).await;

        let moved = fx
            .user_globals
            .adopt_login(platform, viewer_id, "alice")
            .await
            .expect("adopt");

        assert_eq!(
            (moved, fx.get(&provisional("alice")).await),
            (0, Some(Variant::Int(10))),
            "{label}"
        );
    }
}

#[tokio::test]
async fn adopt_login_with_no_provisional_rows_moves_nothing() {
    let fx = setup().await;
    fx.user_global("twitch", "t-1", 20, 100).await;

    let moved = fx
        .user_globals
        .adopt_login(PlatformId::Twitch, "t-1", "alice")
        .await
        .expect("adopt");

    assert_eq!(
        (moved, fx.get(&by_id(PlatformId::Twitch, "t-1")).await),
        (0, Some(Variant::Int(20)))
    );
}

#[tokio::test]
async fn a_sighting_moves_the_viewers_provisional_settings_onto_their_id() {
    let fx = setup().await;
    fx.user_global("", "alice", 10, 100).await;

    fx.see(&[sighting(PlatformId::Twitch, "t-1", "Alice")])
        .await;

    assert_eq!(
        (
            fx.get(&by_id(PlatformId::Twitch, "t-1")).await,
            fx.get(&provisional("alice")).await,
        ),
        (Some(Variant::Int(10)), None)
    );
}

#[tokio::test]
async fn a_single_message_sighting_adopts_like_a_batch() {
    let fx = setup().await;
    fx.user_global("", "alice", 10, 100).await;

    fx.viewers
        .record_messages(&[forge_storage::ViewerMessage {
            platform: PlatformId::Kick,
            viewer_id: "k-1".to_owned(),
            username: "alice".to_owned(),
        }])
        .await
        .expect("record message");

    assert_eq!(
        fx.get(&by_id(PlatformId::Kick, "k-1")).await,
        Some(Variant::Int(10))
    );
}

#[tokio::test]
async fn a_sighting_leaves_provisional_settings_alone_when_the_login_names_viewers_on_several_platforms()
 {
    let fx = setup().await;
    fx.viewer("kick", "k-1", "alice", 0).await;
    fx.user_global("", "alice", 10, 100).await;

    fx.see(&[sighting(PlatformId::Twitch, "t-1", "alice")])
        .await;

    assert_eq!(
        (
            fx.get(&provisional("alice")).await,
            fx.get(&by_id(PlatformId::Twitch, "t-1")).await,
        ),
        (Some(Variant::Int(10)), None)
    );
}

#[tokio::test]
async fn two_viewers_sharing_a_username_in_one_batch_both_stay_unadopted() {
    let fx = setup().await;
    fx.user_global("", "alice", 10, 100).await;

    fx.see(&[
        sighting(PlatformId::Twitch, "t-1", "alice"),
        sighting(PlatformId::Kick, "k-1", "Alice"),
    ])
    .await;

    assert_eq!(
        (
            fx.get(&provisional("alice")).await,
            fx.get(&by_id(PlatformId::Twitch, "t-1")).await,
            fx.get(&by_id(PlatformId::Kick, "k-1")).await,
        ),
        (Some(Variant::Int(10)), None, None)
    );
}

#[tokio::test]
async fn a_youtube_sighting_adopts_neither_provisional_settings_nor_a_bare_name_alias() {
    let fx = setup().await;
    fx.user_global("", "alice", 10, 100).await;
    fx.alias("bare", "alice", Some(UNMAPPED_SINCE_MS)).await;

    fx.see(&[sighting(PlatformId::YouTube, "y-1", "alice")])
        .await;

    assert_eq!(
        (
            fx.get(&provisional("alice")).await,
            fx.alias_row("bare").await,
        ),
        (Some(Variant::Int(10)), ("alice".to_owned(), true))
    );
}

#[tokio::test]
async fn a_youtube_sighting_maps_only_the_alias_keyed_by_the_channel_id() {
    let fx = setup().await;
    fx.alias("bare", "alice", Some(UNMAPPED_SINCE_MS)).await;
    fx.alias("scoped", "youtube:Alice", Some(UNMAPPED_SINCE_MS))
        .await;
    fx.alias("by-id", "youtube:y-1", Some(UNMAPPED_SINCE_MS))
        .await;

    fx.see(&[sighting(PlatformId::YouTube, "y-1", "alice")])
        .await;

    assert_eq!(
        (
            fx.alias_row("bare").await,
            fx.alias_row("scoped").await,
            fx.alias_row("by-id").await,
        ),
        (
            ("alice".to_owned(), true),
            ("youtube:Alice".to_owned(), true),
            ("youtube:y-1".to_owned(), false),
        )
    );
}

#[tokio::test]
async fn a_sighting_maps_a_provisional_alias_already_keyed_by_the_viewers_id() {
    let fx = setup().await;
    fx.alias("a1", "twitch:t-1", Some(UNMAPPED_SINCE_MS)).await;

    fx.see(&[sighting(PlatformId::Twitch, "t-1", "alice")])
        .await;

    assert_eq!(fx.alias_row("a1").await, ("twitch:t-1".to_owned(), false));
}

#[tokio::test]
async fn a_sighting_rekeys_the_platform_scoped_alias_in_preference_to_the_bare_name() {
    let fx = setup().await;
    fx.alias("scoped", "twitch:Alice", Some(UNMAPPED_SINCE_MS))
        .await;
    fx.alias("bare", "alice", Some(UNMAPPED_SINCE_MS)).await;

    fx.see(&[sighting(PlatformId::Twitch, "t-1", "alice")])
        .await;

    assert_eq!(
        (fx.alias_row("scoped").await, fx.alias_row("bare").await),
        (("twitch:t-1".to_owned(), false), ("alice".to_owned(), true))
    );
}

#[tokio::test]
async fn a_sighting_rekeys_a_bare_name_alias_when_no_scoped_one_exists() {
    let fx = setup().await;
    fx.alias("bare", "ALICE", Some(UNMAPPED_SINCE_MS)).await;

    fx.see(&[sighting(PlatformId::Kick, "k-1", "alice")]).await;

    assert_eq!(fx.alias_row("bare").await, ("kick:k-1".to_owned(), false));
}

#[tokio::test]
async fn a_sighting_leaves_a_provisional_alias_alone_when_the_viewer_already_has_one() {
    let fx = setup().await;
    fx.alias("owned", "twitch:t-1", None).await;
    fx.alias("pending", "twitch:alice", Some(UNMAPPED_SINCE_MS))
        .await;

    fx.see(&[sighting(PlatformId::Twitch, "t-1", "alice")])
        .await;

    assert_eq!(
        fx.alias_row("pending").await,
        ("twitch:alice".to_owned(), true)
    );
}

#[tokio::test]
async fn a_sighting_leaves_a_bare_name_alias_alone_when_the_login_names_viewers_on_several_platforms()
 {
    let fx = setup().await;
    fx.viewer("kick", "k-1", "alice", 0).await;
    fx.alias("bare", "alice", Some(UNMAPPED_SINCE_MS)).await;

    fx.see(&[sighting(PlatformId::Twitch, "t-1", "alice")])
        .await;

    assert_eq!(fx.alias_row("bare").await, ("alice".to_owned(), true));
}

#[tokio::test]
async fn a_sighting_whose_adoption_fails_records_nothing() {
    let fx = setup().await;
    fx.user_global("", "alice", 10, 100).await;
    fx.alias("bare", "alice", Some(UNMAPPED_SINCE_MS)).await;
    sqlx::query(
        "CREATE TRIGGER reject_alias_update BEFORE UPDATE ON voice_aliases
         BEGIN SELECT RAISE(ABORT, 'rejected'); END",
    )
    .execute(&fx.raw)
    .await
    .expect("install the failing trigger");

    let result = fx
        .viewers
        .record_messages(&[sighting(PlatformId::Twitch, "t-1", "alice")])
        .await;

    assert!(result.is_err());
    assert_eq!(
        (
            fx.viewers
                .get(PlatformId::Twitch, "t-1")
                .await
                .expect("get viewer")
                .is_none(),
            fx.get(&provisional("alice")).await,
        ),
        (true, Some(Variant::Int(10)))
    );
}
