#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;

use std::sync::Arc;

use common::{Sandboxed, TEST_KEY};
use forge_storage::{DataProvider, LatestRecord, LatestValueRepo};
use forge_storage_sqlite::SqliteBackend;
use serde_json::json;
use time::OffsetDateTime;

const SLOT: &str = "latest_donation";
const OTHER_SLOT: &str = "latest_follower";

async fn backend() -> Sandboxed<SqliteBackend> {
    common::migrated_backend(TEST_KEY).await
}

fn repo(backend: &SqliteBackend) -> Arc<dyn LatestValueRepo> {
    backend.latest_value_repo()
}

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_790_000_000 + seconds).expect("a valid instant")
}

fn record(
    slot: &str,
    platform: &str,
    occurred: i64,
    updated: i64,
    payload: serde_json::Value,
) -> LatestRecord {
    LatestRecord {
        slot: slot.to_owned(),
        platform: platform.to_owned(),
        payload,
        occurred_at: at(occurred),
        updated_at: at(updated),
    }
}

mod upsert_if_newer {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn inserts_into_empty_slot() {
        let backend = backend().await;
        let repo = repo(&backend);
        let first = record(SLOT, "twitch", 10, 10, json!({"who": "a"}));

        let accepted = repo.upsert_if_newer(&first).await.unwrap();

        assert_eq!(
            (accepted, repo.list_slot(SLOT).await.unwrap()),
            (true, vec![first])
        );
    }

    #[tokio::test]
    async fn overwrites_when_newer() {
        let backend = backend().await;
        let repo = repo(&backend);
        repo.upsert_if_newer(&record(SLOT, "twitch", 10, 10, json!({"who": "old"})))
            .await
            .unwrap();
        let newer = record(SLOT, "twitch", 11, 50, json!({"who": "new"}));

        let accepted = repo.upsert_if_newer(&newer).await.unwrap();

        assert_eq!(
            (accepted, repo.list_slot(SLOT).await.unwrap()),
            (true, vec![newer])
        );
    }

    #[rstest]
    #[case::equal(10)]
    #[case::older(9)]
    #[tokio::test]
    async fn refuses_stale_record(#[case] occurred: i64) {
        let backend = backend().await;
        let repo = repo(&backend);
        let stored = record(SLOT, "twitch", 10, 10, json!({"who": "kept"}));
        repo.upsert_if_newer(&stored).await.unwrap();
        let stale = record(SLOT, "twitch", occurred, 99, json!({"who": "stale"}));

        let accepted = repo.upsert_if_newer(&stale).await.unwrap();

        assert_eq!(
            (accepted, repo.list_slot(SLOT).await.unwrap()),
            (false, vec![stored])
        );
    }

    #[tokio::test]
    async fn keeps_separate_row_per_platform() {
        let backend = backend().await;
        let repo = repo(&backend);
        let twitch = record(SLOT, "twitch", 20, 20, json!("t"));
        let kick = record(SLOT, "kick", 10, 10, json!("k"));
        repo.upsert_if_newer(&twitch).await.unwrap();

        let accepted = repo.upsert_if_newer(&kick).await.unwrap();

        assert_eq!(
            (accepted, repo.list_slot(SLOT).await.unwrap()),
            (true, vec![twitch, kick])
        );
    }

    #[tokio::test]
    async fn accepts_older_record_after_reset() {
        let backend = backend().await;
        let repo = repo(&backend);
        repo.upsert_if_newer(&record(SLOT, "twitch", 100, 100, json!("big")))
            .await
            .unwrap();
        repo.reset_slot(SLOT).await.unwrap();
        let older = record(SLOT, "twitch", 5, 5, json!("small"));

        let accepted = repo.upsert_if_newer(&older).await.unwrap();

        assert_eq!(
            (accepted, repo.list_slot(SLOT).await.unwrap()),
            (true, vec![older])
        );
    }

    #[tokio::test]
    async fn round_trips_nested_payload() {
        let backend = backend().await;
        let repo = repo(&backend);
        let nested = record(
            SLOT,
            "twitch",
            1,
            1,
            json!({"amount": 12.5, "tags": ["a", null, {"k": true}], "name": "Іван \"q\""}),
        );
        repo.upsert_if_newer(&nested).await.unwrap();

        assert_eq!(
            repo.list_slot(SLOT).await.unwrap()[0].payload,
            nested.payload
        );
    }
}

mod list_slot {
    use super::*;

    #[tokio::test]
    async fn orders_newest_occurred_first() {
        let backend = backend().await;
        let repo = repo(&backend);
        let oldest = record(SLOT, "a", 1, 1, json!(1));
        let newest = record(SLOT, "b", 30, 1, json!(2));
        let middle = record(SLOT, "c", 15, 1, json!(3));
        for r in [&oldest, &newest, &middle] {
            repo.upsert_if_newer(r).await.unwrap();
        }

        assert_eq!(
            repo.list_slot(SLOT).await.unwrap(),
            vec![newest, middle, oldest]
        );
    }

    #[tokio::test]
    async fn excludes_other_slots() {
        let backend = backend().await;
        let repo = repo(&backend);
        let mine = record(SLOT, "twitch", 1, 1, json!(1));
        repo.upsert_if_newer(&mine).await.unwrap();
        repo.upsert_if_newer(&record(OTHER_SLOT, "twitch", 2, 2, json!(2)))
            .await
            .unwrap();

        assert_eq!(repo.list_slot(SLOT).await.unwrap(), vec![mine]);
    }

    #[tokio::test]
    async fn returns_empty_when_slot_never_written() {
        let backend = backend().await;
        let repo = repo(&backend);
        repo.upsert_if_newer(&record(OTHER_SLOT, "twitch", 2, 2, json!(2)))
            .await
            .unwrap();

        assert!(repo.list_slot("never_written").await.unwrap().is_empty());
    }
}

mod reset_slot {
    use super::*;

    async fn seed(repo: &Arc<dyn LatestValueRepo>) -> LatestRecord {
        repo.upsert_if_newer(&record(SLOT, "twitch", 1, 1, json!(1)))
            .await
            .expect("seed upsert");
        repo.upsert_if_newer(&record(SLOT, "kick", 2, 2, json!(2)))
            .await
            .expect("seed upsert");
        let survivor = record(OTHER_SLOT, "twitch", 3, 3, json!(3));
        repo.upsert_if_newer(&survivor).await.expect("seed upsert");
        survivor
    }

    #[tokio::test]
    async fn deletes_every_platform_row_of_slot() {
        let backend = backend().await;
        let repo = repo(&backend);
        seed(&repo).await;

        let removed = repo.reset_slot(SLOT).await.unwrap();

        assert_eq!((removed, repo.list_slot(SLOT).await.unwrap()), (2, vec![]));
    }

    #[tokio::test]
    async fn keeps_other_slots() {
        let backend = backend().await;
        let repo = repo(&backend);
        let survivor = seed(&repo).await;

        repo.reset_slot(SLOT).await.unwrap();

        assert_eq!(repo.list_slot(OTHER_SLOT).await.unwrap(), vec![survivor]);
    }

    #[tokio::test]
    async fn returns_zero_when_slot_already_empty() {
        let backend = backend().await;
        let repo = repo(&backend);
        seed(&repo).await;
        repo.reset_slot(SLOT).await.unwrap();

        assert_eq!(repo.reset_slot(SLOT).await.unwrap(), 0);
    }
}
