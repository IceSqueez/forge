#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{RealtimeConnection, RealtimeConnectionRepo};
use forge_storage_sqlite::{SqlitePools, SqliteRealtimeConnectionRepo};
use forge_types::PlatformId;

use crate::common;

struct Store {
    repo: SqliteRealtimeConnectionRepo,
    pools: common::Sandboxed<SqlitePools>,
}

async fn store() -> Store {
    let pools = common::migrated_pools().await;
    Store {
        repo: SqliteRealtimeConnectionRepo::new(pools.clone()),
        pools,
    }
}

fn pusher(app_key: &str, cluster: &str) -> RealtimeConnection {
    RealtimeConnection::Pusher {
        app_key: app_key.to_owned(),
        cluster: cluster.to_owned(),
    }
}

async fn insert_row(store: &Store, platform: &str, provider: &str, settings: &str) {
    sqlx::query(
        "INSERT OR REPLACE INTO realtime_connections (platform, provider, settings) VALUES (?, ?, ?)",
    )
    .bind(platform)
    .bind(provider)
    .bind(settings)
    .execute(store.pools.writer())
    .await
    .expect("row inserted");
}

#[tokio::test]
async fn a_migrated_database_starts_with_the_known_kick_pusher_settings() {
    let store = store().await;

    let seeded = store.repo.get(PlatformId::Kick).await.expect("readable");

    assert_eq!(seeded, Some(pusher("34bf7a0ff419a2a775b9", "us2")));
}

#[tokio::test]
async fn the_latest_replacement_is_what_get_returns() {
    let store = store().await;

    store
        .repo
        .replace(PlatformId::Kick, &pusher("firstkey", "eu1"))
        .await
        .expect("stored");
    store
        .repo
        .replace(PlatformId::Kick, &pusher("secondkey", "us-east-1"))
        .await
        .expect("stored");

    assert_eq!(
        store.repo.get(PlatformId::Kick).await.expect("readable"),
        Some(pusher("secondkey", "us-east-1"))
    );
}

#[tokio::test]
async fn replacing_one_platform_leaves_the_others_untouched() {
    let store = store().await;

    store
        .repo
        .replace(PlatformId::Twitch, &pusher("twitchkey", "eu1"))
        .await
        .expect("stored");

    assert_eq!(
        (
            store.repo.get(PlatformId::Kick).await.expect("readable"),
            store.repo.get(PlatformId::YouTube).await.expect("readable"),
        ),
        (Some(pusher("34bf7a0ff419a2a775b9", "us2")), None)
    );
}

#[tokio::test]
async fn a_row_that_does_not_decode_fails_to_read() {
    for (provider, settings) in [
        ("centrifugo", r#"{"app_key":"k","cluster":"c"}"#),
        ("pusher", r#"{"app_key":"k"}"#),
        ("pusher", r#"{"app_key":7,"cluster":"c"}"#),
    ] {
        let store = store().await;
        insert_row(&store, "kick", provider, settings).await;

        let read = store.repo.get(PlatformId::Kick).await;

        assert!(read.is_err(), "{provider} {settings} read as {read:?}");
    }
}
