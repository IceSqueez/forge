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

mod find_viewer {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::lower("alice")]
    #[case::upper("ALICE")]
    #[case::mixed("Alice")]
    #[tokio::test]
    async fn ignores_login_case(#[case] login: &str) {
        let fx = setup().await;
        fx.viewer("twitch", "t-1", "Alice", 0).await;

        assert_eq!(
            fx.find(login, None).await,
            Some((PlatformId::Twitch, "t-1".to_owned()))
        );
    }

    #[tokio::test]
    async fn returns_none_when_login_unknown() {
        let fx = setup().await;
        fx.viewer("twitch", "t-1", "alice", 0).await;

        assert_eq!(fx.find("bob", Some(PlatformId::Twitch)).await, None);
    }

    #[tokio::test]
    async fn prefers_requested_platform() {
        let fx = setup().await;
        fx.viewer("twitch", "t-1", "alice", 200).await;
        fx.viewer("kick", "k-1", "alice", 100).await;

        assert_eq!(
            fx.find("alice", Some(PlatformId::Kick)).await,
            Some((PlatformId::Kick, "k-1".to_owned()))
        );
    }

    #[rstest]
    #[case::no_preference(None)]
    #[case::unmatched_preference(Some(PlatformId::YouTube))]
    #[tokio::test]
    async fn returns_none_when_name_spans_platforms(#[case] preference: Option<PlatformId>) {
        let fx = setup().await;
        fx.viewer("twitch", "t-1", "alice", 200).await;
        fx.viewer("kick", "k-1", "alice", 100).await;

        assert_eq!(fx.find("alice", preference).await, None);
    }

    #[tokio::test]
    async fn falls_back_to_only_holder_elsewhere() {
        let fx = setup().await;
        fx.viewer("twitch", "t-1", "alice", 0).await;

        assert_eq!(
            fx.find("alice", Some(PlatformId::Kick)).await,
            Some((PlatformId::Twitch, "t-1".to_owned()))
        );
    }

    #[rstest]
    #[case::youtube("youtube")]
    #[case::unknown_platform("trovo")]
    #[tokio::test]
    async fn ignores_rows_of_unresolvable_platform(#[case] platform: &str) {
        let fx = setup().await;
        fx.viewer(platform, "x-1", "alice", 300).await;
        fx.viewer("kick", "k-1", "alice", 100).await;

        assert_eq!(
            fx.find("alice", None).await,
            Some((PlatformId::Kick, "k-1".to_owned()))
        );
    }

    #[rstest]
    #[case::youtube_only(&[("youtube", "y-1")])]
    #[case::kick_holder_elsewhere(&[("youtube", "y-1"), ("kick", "k-1")])]
    #[tokio::test]
    async fn returns_none_when_youtube_preferred(#[case] viewers: &[(&str, &str)]) {
        let fx = setup().await;
        for (platform, viewer_id) in viewers {
            fx.viewer(platform, viewer_id, "alice", 0).await;
        }

        assert_eq!(fx.find("alice", Some(PlatformId::YouTube)).await, None);
    }

    #[tokio::test]
    async fn returns_none_when_name_shared_on_platform() {
        let fx = setup().await;
        fx.viewer("twitch", "t-1", "alice", 100).await;
        fx.viewer("twitch", "t-2", "Alice", 200).await;

        assert_eq!(fx.find("alice", Some(PlatformId::Twitch)).await, None);
    }
}

mod adopt_login {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn moves_provisional_rows_of_login_to_viewer() {
        let fx = setup().await;
        fx.user_global("", "alice", 10, 100).await;
        fx.user_global("", "bob", 5, 100).await;

        let moved = fx
            .user_globals
            .adopt_login(PlatformId::Twitch, "t-1", "alice")
            .await
            .expect("adopt");

        assert_eq!(
            (
                moved,
                fx.get(&by_id(PlatformId::Twitch, "t-1")).await,
                fx.get(&provisional("alice")).await,
                fx.get(&provisional("bob")).await,
            ),
            (1, Some(Variant::Int(10)), None, Some(Variant::Int(5)))
        );
    }

    #[rstest]
    #[case::provisional_newer(200, 100, 10)]
    #[case::id_keyed_newer(100, 200, 20)]
    #[tokio::test]
    async fn keeps_newer_value(
        #[case] provisional_at: i64,
        #[case] id_at: i64,
        #[case] expected: i64,
    ) {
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
            (Some(Variant::Int(expected)), None)
        );
    }

    #[rstest]
    #[case::youtube(PlatformId::YouTube, "y-1")]
    #[case::held_by_other_viewer(PlatformId::Twitch, "t-1")]
    #[tokio::test]
    async fn moves_nothing_when_viewer_cannot_adopt(
        #[case] platform: PlatformId,
        #[case] viewer_id: &str,
    ) {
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
            (0, Some(Variant::Int(10)))
        );
    }

    #[tokio::test]
    async fn moves_nothing_when_no_provisional_rows() {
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
}

mod sighting {
    use super::*;

    #[tokio::test]
    async fn adopts_provisional_settings() {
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
    async fn keeps_provisional_settings_when_login_spans_platforms() {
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
    async fn keeps_bare_alias_when_login_spans_platforms() {
        let fx = setup().await;
        fx.viewer("kick", "k-1", "alice", 0).await;
        fx.alias("bare", "alice", Some(UNMAPPED_SINCE_MS)).await;

        fx.see(&[sighting(PlatformId::Twitch, "t-1", "alice")])
            .await;

        assert_eq!(fx.alias_row("bare").await, ("alice".to_owned(), true));
    }

    #[tokio::test]
    async fn adopts_nothing_when_batch_shares_username_across_viewers() {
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
    async fn keeps_provisional_settings_on_youtube() {
        let fx = setup().await;
        fx.user_global("", "alice", 10, 100).await;

        fx.see(&[sighting(PlatformId::YouTube, "y-1", "alice")])
            .await;

        assert_eq!(fx.get(&provisional("alice")).await, Some(Variant::Int(10)));
    }

    #[tokio::test]
    async fn keeps_bare_alias_on_youtube() {
        let fx = setup().await;
        fx.alias("bare", "alice", Some(UNMAPPED_SINCE_MS)).await;

        fx.see(&[sighting(PlatformId::YouTube, "y-1", "alice")])
            .await;

        assert_eq!(fx.alias_row("bare").await, ("alice".to_owned(), true));
    }

    #[tokio::test]
    async fn maps_only_channel_id_alias_on_youtube() {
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
    async fn maps_alias_already_keyed_by_viewer_id() {
        let fx = setup().await;
        fx.alias("a1", "twitch:t-1", Some(UNMAPPED_SINCE_MS)).await;

        fx.see(&[sighting(PlatformId::Twitch, "t-1", "alice")])
            .await;

        assert_eq!(fx.alias_row("a1").await, ("twitch:t-1".to_owned(), false));
    }

    #[tokio::test]
    async fn rekeys_scoped_alias_in_preference_to_bare_name() {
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
    async fn rekeys_bare_alias_when_no_scoped_alias() {
        let fx = setup().await;
        fx.alias("bare", "ALICE", Some(UNMAPPED_SINCE_MS)).await;

        fx.see(&[sighting(PlatformId::Kick, "k-1", "alice")]).await;

        assert_eq!(fx.alias_row("bare").await, ("kick:k-1".to_owned(), false));
    }

    #[tokio::test]
    async fn keeps_pending_alias_when_viewer_has_alias() {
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
    async fn rolls_back_when_adoption_fails() {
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

        assert_eq!(
            (
                result.is_err(),
                fx.viewers
                    .get(PlatformId::Twitch, "t-1")
                    .await
                    .expect("get viewer")
                    .is_none(),
                fx.get(&provisional("alice")).await,
            ),
            (true, true, Some(Variant::Int(10)))
        );
    }
}
