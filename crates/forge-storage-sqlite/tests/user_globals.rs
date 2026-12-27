#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{UserGlobalKey, UserGlobalsRepo};
use forge_storage_sqlite::SqliteUserGlobalsRepo;
use forge_types::{PlatformId, Variant};
use rstest::rstest;
use sqlx::SqlitePool;

use crate::common;

const OLD_UNMAPPED_SINCE_MS: i64 = 1_000;

struct Fixture {
    repo: common::Sandboxed<SqliteUserGlobalsRepo>,
    raw: SqlitePool,
}

async fn setup() -> Fixture {
    let pools = common::migrated_pools().await;
    let raw = pools.writer().clone();
    Fixture {
        repo: pools.map(SqliteUserGlobalsRepo::new),
        raw,
    }
}

fn twitch(user_id: &str, name: &str) -> UserGlobalKey {
    UserGlobalKey::for_viewer("bc1", PlatformId::Twitch, user_id, name)
}

async fn set(fx: &Fixture, key: &UserGlobalKey, value: Variant) {
    fx.repo.set(key, value).await.expect("set");
}

async fn get(fx: &Fixture, key: &UserGlobalKey) -> Option<Variant> {
    fx.repo.get(key).await.expect("get")
}

const PROVISIONAL_NAME: &str = "k";

async fn backdated_provisional(fx: &Fixture) -> UserGlobalKey {
    let key = UserGlobalKey::for_login("bc1", "alice", PROVISIONAL_NAME);
    set(fx, &key, Variant::Int(1)).await;
    sqlx::query("UPDATE user_globals SET unmapped_since = ?")
        .bind(OLD_UNMAPPED_SINCE_MS)
        .execute(&fx.raw)
        .await
        .expect("backdate");
    key
}

async fn unmapped_since(fx: &Fixture) -> Option<i64> {
    sqlx::query_scalar("SELECT unmapped_since FROM user_globals")
        .fetch_one(&fx.raw)
        .await
        .expect("row")
}

mod get {
    use super::*;

    #[tokio::test]
    async fn returns_saved_value() {
        let fx = setup().await;
        set(&fx, &twitch("123", "score"), Variant::Int(42)).await;

        assert_eq!(
            get(&fx, &twitch("123", "score")).await,
            Some(Variant::Int(42))
        );
    }

    #[tokio::test]
    async fn returns_none_when_missing() {
        let fx = setup().await;

        assert!(get(&fx, &twitch("123", "nonexistent")).await.is_none());
    }

    #[rstest]
    #[case::twitch_id(0, Variant::Int(1))]
    #[case::kick_id(1, Variant::Int(2))]
    #[case::login(2, Variant::Int(3))]
    #[tokio::test]
    async fn keeps_same_text_keys_separate(#[case] index: usize, #[case] expected: Variant) {
        let fx = setup().await;
        let keys = [
            twitch("alice", "pts"),
            UserGlobalKey::for_viewer("bc1", PlatformId::Kick, "alice", "pts"),
            UserGlobalKey::for_login("bc1", "alice", "pts"),
        ];
        for (value, key) in (1..).zip(&keys) {
            set(&fx, key, Variant::Int(value)).await;
        }

        assert_eq!(get(&fx, &keys[index]).await, Some(expected));
    }
}

mod set {
    use super::*;

    #[tokio::test]
    async fn overwrites_existing_value() {
        let fx = setup().await;
        set(&fx, &twitch("u1", "k"), Variant::Int(1)).await;
        set(&fx, &twitch("u1", "k"), Variant::Int(2)).await;

        assert_eq!(get(&fx, &twitch("u1", "k")).await, Some(Variant::Int(2)));
    }

    #[tokio::test]
    async fn keeps_provisional_unmapped_since() {
        let fx = setup().await;
        let key = backdated_provisional(&fx).await;

        set(&fx, &key, Variant::Int(2)).await;

        assert_eq!(unmapped_since(&fx).await, Some(OLD_UNMAPPED_SINCE_MS));
    }
}

mod incr {
    use super::*;

    #[tokio::test]
    async fn keeps_provisional_unmapped_since() {
        let fx = setup().await;
        let key = backdated_provisional(&fx).await;

        fx.repo.incr(&key, 1).await.expect("incr");

        assert_eq!(unmapped_since(&fx).await, Some(OLD_UNMAPPED_SINCE_MS));
    }
}

mod list_for_user {
    use super::*;

    #[tokio::test]
    async fn returns_only_rows_of_that_user() {
        let fx = setup().await;
        set(&fx, &twitch("alice", "x"), Variant::Int(1)).await;
        set(
            &fx,
            &UserGlobalKey::for_login("bc1", "alice", "y"),
            Variant::Bool(true),
        )
        .await;
        set(&fx, &twitch("bob", "x"), Variant::Int(99)).await;

        let entries: Vec<(Option<PlatformId>, String)> = fx
            .repo
            .list_for_user("bc1", "alice")
            .await
            .expect("list")
            .into_iter()
            .map(|entry| (entry.platform, entry.name))
            .collect();

        assert_eq!(
            entries,
            [
                (Some(PlatformId::Twitch), "x".to_owned()),
                (None, "y".to_owned())
            ]
        );
    }

    #[tokio::test]
    async fn orders_by_name() {
        let fx = setup().await;
        set(&fx, &twitch("a", "z"), Variant::Int(1)).await;
        set(&fx, &twitch("a", "y"), Variant::Int(1)).await;

        let names: Vec<String> = fx
            .repo
            .list_for_user("bc1", "a")
            .await
            .expect("list")
            .into_iter()
            .map(|entry| entry.name)
            .collect();

        assert_eq!(names, ["y", "z"]);
    }
}

mod list_for_broadcaster {
    use super::*;

    #[tokio::test]
    async fn excludes_other_broadcasters() {
        let fx = setup().await;
        set(&fx, &twitch("a", "pts"), Variant::Int(10)).await;
        set(
            &fx,
            &UserGlobalKey::for_login("bc1", "b", "pts"),
            Variant::Int(20),
        )
        .await;
        set(
            &fx,
            &UserGlobalKey::for_viewer("bc2", PlatformId::Twitch, "c", "pts"),
            Variant::Int(30),
        )
        .await;

        let mut users: Vec<String> = fx
            .repo
            .list_for_broadcaster("bc1")
            .await
            .expect("list broadcaster")
            .into_iter()
            .map(|entry| entry.user_id)
            .collect();
        users.sort();

        assert_eq!(users, ["a", "b"]);
    }

    #[tokio::test]
    async fn orders_by_user_then_name() {
        let fx = setup().await;
        for (user, name) in [("b", "x"), ("a", "z"), ("a", "y")] {
            set(&fx, &twitch(user, name), Variant::Int(1)).await;
        }

        let entries: Vec<(String, String)> = fx
            .repo
            .list_for_broadcaster("bc1")
            .await
            .expect("list broadcaster")
            .into_iter()
            .map(|entry| (entry.user_id, entry.name))
            .collect();

        assert_eq!(
            entries,
            [
                ("a".to_owned(), "y".to_owned()),
                ("a".to_owned(), "z".to_owned()),
                ("b".to_owned(), "x".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn rejects_row_with_unknown_platform() {
        let fx = setup().await;
        sqlx::query(
            "INSERT INTO user_globals
                 (broadcaster_id, platform, user_id, name, value, type_tag, last_modified)
             VALUES ('bc1', 'trovo', 'u1', 'k', '1', 'int', 0)",
        )
        .execute(&fx.raw)
        .await
        .expect("seed");

        assert!(fx.repo.list_for_broadcaster("bc1").await.is_err());
    }
}
