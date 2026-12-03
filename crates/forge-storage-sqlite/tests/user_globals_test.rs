#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{UserGlobalKey, UserGlobalsRepo};
use forge_storage_sqlite::SqliteUserGlobalsRepo;
use forge_types::{PlatformId, Variant};
use sqlx::SqlitePool;

mod common;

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

#[tokio::test]
async fn set_then_get_roundtrips_value() {
    let fx = setup().await;
    set(&fx, &twitch("123", "score"), Variant::Int(42)).await;

    assert_eq!(
        get(&fx, &twitch("123", "score")).await,
        Some(Variant::Int(42))
    );
}

#[tokio::test]
async fn get_missing_key_returns_none() {
    let fx = setup().await;

    assert!(get(&fx, &twitch("123", "nonexistent")).await.is_none());
}

#[tokio::test]
async fn an_id_key_a_login_key_and_another_platform_with_the_same_text_are_separate_settings() {
    let fx = setup().await;
    let keys = [
        twitch("alice", "pts"),
        UserGlobalKey::for_viewer("bc1", PlatformId::Kick, "alice", "pts"),
        UserGlobalKey::for_login("bc1", "alice", "pts"),
    ];
    for (value, key) in (1..).zip(&keys) {
        set(&fx, key, Variant::Int(value)).await;
    }

    let mut read = Vec::new();
    for key in &keys {
        read.push(get(&fx, key).await);
    }

    assert_eq!(
        read,
        [
            Some(Variant::Int(1)),
            Some(Variant::Int(2)),
            Some(Variant::Int(3))
        ]
    );
}

#[tokio::test]
async fn list_for_user_returns_the_id_keyed_and_provisional_rows_of_that_user_only() {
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
async fn list_for_broadcaster_returns_all_users_of_that_broadcaster() {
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

    let users: Vec<String> = fx
        .repo
        .list_for_broadcaster("bc1")
        .await
        .expect("list broadcaster")
        .into_iter()
        .map(|entry| entry.user_id)
        .collect();

    assert_eq!(users, ["b", "a"]);
}

#[tokio::test]
async fn delete_removes_only_the_named_key() {
    let fx = setup().await;
    let provisional = UserGlobalKey::for_login("bc1", "u1", "temp");
    set(&fx, &provisional, Variant::String("val".into())).await;
    set(&fx, &twitch("u1", "temp"), Variant::Int(1)).await;

    let deleted = fx.repo.delete(&provisional).await.expect("delete");

    assert_eq!(
        (
            deleted,
            get(&fx, &provisional).await,
            get(&fx, &twitch("u1", "temp")).await
        ),
        (true, None, Some(Variant::Int(1)))
    );
}

#[tokio::test]
async fn set_overwrites_existing_value() {
    let fx = setup().await;
    set(&fx, &twitch("u1", "k"), Variant::Int(1)).await;
    set(&fx, &twitch("u1", "k"), Variant::Int(2)).await;

    assert_eq!(get(&fx, &twitch("u1", "k")).await, Some(Variant::Int(2)));
}

#[tokio::test]
async fn rewriting_a_provisional_setting_keeps_its_first_unmapped_since() {
    let fx = setup().await;
    let key = UserGlobalKey::for_login("bc1", "alice", "k");
    set(&fx, &key, Variant::Int(1)).await;
    sqlx::query("UPDATE user_globals SET unmapped_since = ?")
        .bind(OLD_UNMAPPED_SINCE_MS)
        .execute(&fx.raw)
        .await
        .expect("backdate");

    set(&fx, &key, Variant::Int(2)).await;
    fx.repo.incr(&key, 1).await.expect("incr");

    let unmapped_since: Option<i64> = sqlx::query_scalar("SELECT unmapped_since FROM user_globals")
        .fetch_one(&fx.raw)
        .await
        .expect("row");
    assert_eq!(unmapped_since, Some(OLD_UNMAPPED_SINCE_MS));
}

#[tokio::test]
async fn a_row_with_an_unknown_platform_label_fails_to_decode() {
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
