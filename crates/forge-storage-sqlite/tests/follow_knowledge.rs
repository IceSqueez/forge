#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{FollowKnowledgeEntry, FollowKnowledgeKey, FollowKnowledgeRepo, KnownFollow};
use forge_storage_sqlite::{SqliteFollowKnowledgeRepo, SqlitePools};
use forge_types::PlatformId;
use rstest::rstest;
use time::{Duration, OffsetDateTime};

use crate::common;

const POISONED_VIEWER: &str = "poisoned";
const ONE_STATEMENT_OF_ROWS: usize = 256;
const ROWS_SPANNING_THREE_DELETE_CHUNKS: usize = 1_001;

struct Store {
    repo: SqliteFollowKnowledgeRepo,
    pools: common::Sandboxed<SqlitePools>,
}

async fn store() -> Store {
    let pools = common::migrated_pools().await;
    Store {
        repo: SqliteFollowKnowledgeRepo::new(pools.clone()),
        pools,
    }
}

fn at(millis: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_790_000_000).expect("a valid instant")
        + Duration::milliseconds(millis)
}

fn key(platform: PlatformId, viewer_id: &str) -> FollowKnowledgeKey {
    FollowKnowledgeKey {
        platform,
        viewer_id: viewer_id.to_owned(),
    }
}

fn entry(
    key: FollowKnowledgeKey,
    follow: KnownFollow,
    observed_at: OffsetDateTime,
) -> FollowKnowledgeEntry {
    FollowKnowledgeEntry {
        key,
        follow,
        observed_at,
        fresh_until: observed_at + Duration::hours(1),
    }
}

fn expiring(key: FollowKnowledgeKey, fresh_until: OffsetDateTime) -> FollowKnowledgeEntry {
    FollowKnowledgeEntry {
        key,
        follow: KnownFollow::NotFollowing,
        observed_at: at(0),
        fresh_until,
    }
}

fn twitch(viewer_id: &str) -> FollowKnowledgeKey {
    key(PlatformId::Twitch, viewer_id)
}

async fn stored(store: &Store, key: &FollowKnowledgeKey) -> Option<FollowKnowledgeEntry> {
    store.repo.get(key).await.expect("a follow knowledge read")
}

async fn row_count(store: &Store) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM follow_knowledge")
        .fetch_one(store.pools.reader())
        .await
        .expect("a row count")
}

async fn reject_inserts_of_the_poisoned_viewer(store: &Store) {
    sqlx::query(
        "CREATE TRIGGER reject_poisoned BEFORE INSERT ON follow_knowledge \
         WHEN NEW.viewer_id = 'poisoned' BEGIN SELECT RAISE(ABORT, 'poisoned row'); END",
    )
    .execute(store.pools.writer())
    .await
    .expect("a rejecting trigger");
}

mod upsert {
    use super::*;

    #[rstest]
    #[case::following_since(KnownFollow::FollowingSince(at(-86_400_123)))]
    #[case::not_following(KnownFollow::NotFollowing)]
    #[case::hidden(KnownFollow::Hidden)]
    #[tokio::test]
    async fn round_trips_follow_at_millisecond_precision(#[case] follow: KnownFollow) {
        let store = store().await;
        let written = FollowKnowledgeEntry {
            key: key(PlatformId::YouTube, "viewer"),
            follow,
            observed_at: at(457),
            fresh_until: at(3_600_789),
        };
        store.repo.upsert(&written).await.expect("an upsert");

        assert_eq!(stored(&store, &written.key).await, Some(written));
    }

    #[tokio::test]
    async fn overwrites_newer_row_with_older_observation() {
        let store = store().await;
        let newer = entry(twitch("viewer"), KnownFollow::Hidden, at(5_000));
        let older = entry(
            twitch("viewer"),
            KnownFollow::FollowingSince(at(-1_000)),
            at(1_000),
        );
        store.repo.upsert(&newer).await.expect("the newer upsert");
        store.repo.upsert(&older).await.expect("the older upsert");

        assert_eq!(stored(&store, &older.key).await, Some(older));
    }
}

mod get {
    use super::*;

    #[rstest]
    #[case::unknown_viewer(twitch("unknown"))]
    #[case::other_platform(key(PlatformId::Kick, "known"))]
    #[tokio::test]
    async fn returns_none_for_unstored_key(#[case] missing: FollowKnowledgeKey) {
        let store = store().await;
        store
            .repo
            .upsert(&entry(twitch("known"), KnownFollow::Hidden, at(0)))
            .await
            .expect("an upsert");

        assert_eq!(stored(&store, &missing).await, None);
    }

    #[tokio::test]
    async fn returns_expired_row() {
        let store = store().await;
        let expired = expiring(twitch("viewer"), at(-60_000));
        store.repo.upsert(&expired).await.expect("an upsert");

        assert_eq!(stored(&store, &expired.key).await, Some(expired));
    }
}

mod seed {
    use super::*;

    #[tokio::test]
    async fn leaves_marker_unset_on_fresh_database() {
        let store = store().await;

        assert!(!store.repo.is_seeded().await.expect("the seeded marker"));
    }

    #[tokio::test]
    async fn stores_entries() {
        let store = store().await;
        let seeded = entry(twitch("viewer"), KnownFollow::NotFollowing, at(0));
        store
            .repo
            .seed(std::slice::from_ref(&seeded))
            .await
            .expect("a seed");

        assert_eq!(stored(&store, &seeded.key).await, Some(seeded));
    }

    #[tokio::test]
    async fn marks_seeded_when_empty() {
        let store = store().await;
        store.repo.seed(&[]).await.expect("an empty seed");

        assert!(store.repo.is_seeded().await.expect("the seeded marker"));
    }

    #[tokio::test]
    async fn rolls_back_whole_seed_when_later_statement_fails() {
        let store = store().await;
        reject_inserts_of_the_poisoned_viewer(&store).await;
        let mut entries: Vec<FollowKnowledgeEntry> = (0..=ONE_STATEMENT_OF_ROWS)
            .map(|n| entry(twitch(&format!("viewer-{n}")), KnownFollow::Hidden, at(0)))
            .collect();
        entries.push(entry(twitch(POISONED_VIEWER), KnownFollow::Hidden, at(0)));

        let result = store.repo.seed(&entries).await;

        assert_eq!(
            (
                result.is_err(),
                row_count(&store).await,
                store.repo.is_seeded().await.expect("the seeded marker"),
            ),
            (true, 0, false)
        );
    }

    #[rstest]
    #[case::older_seed(1_000, false)]
    #[case::equally_old_seed(5_000, false)]
    #[case::newer_seed(5_001, true)]
    #[tokio::test]
    async fn replaces_existing_row_only_with_newer_observation(
        #[case] seed_observed_ms: i64,
        #[case] seed_wins: bool,
    ) {
        let store = store().await;
        let existing = entry(twitch("viewer"), KnownFollow::Hidden, at(5_000));
        store.repo.upsert(&existing).await.expect("an upsert");
        let seeded = entry(
            twitch("viewer"),
            KnownFollow::FollowingSince(at(-1)),
            at(seed_observed_ms),
        );
        store
            .repo
            .seed(std::slice::from_ref(&seeded))
            .await
            .expect("a seed");

        let expected = if seed_wins { seeded } else { existing };
        assert_eq!(stored(&store, &expected.key).await, Some(expected));
    }

    #[rstest]
    #[case::older_first(false)]
    #[case::newer_first(true)]
    #[tokio::test]
    async fn keeps_newest_duplicate_in_batch(#[case] newer_first: bool) {
        let older = entry(twitch("viewer"), KnownFollow::NotFollowing, at(1_000));
        let newer = entry(
            twitch("viewer"),
            KnownFollow::FollowingSince(at(-1)),
            at(2_000),
        );
        let batch = if newer_first {
            [newer.clone(), older]
        } else {
            [older, newer.clone()]
        };
        let store = store().await;
        store.repo.seed(&batch).await.expect("a seed");

        assert_eq!(stored(&store, &newer.key).await, Some(newer));
    }
}

mod prune_expired {
    use super::*;

    const NOW_MS: i64 = 10_000;

    async fn store_around_now() -> (Store, FollowKnowledgeEntry) {
        let store = store().await;
        let now = at(NOW_MS);
        let later = expiring(twitch("later"), now + Duration::milliseconds(1));
        store
            .repo
            .seed(&[
                expiring(twitch("earlier"), now - Duration::milliseconds(1)),
                expiring(twitch("exactly-now"), now),
                later.clone(),
            ])
            .await
            .expect("a seed");
        (store, later)
    }

    #[tokio::test]
    async fn removes_rows_fresh_until_at_or_before_now() {
        let (store, _) = store_around_now().await;

        assert_eq!(
            store.repo.prune_expired(at(NOW_MS)).await.expect("a prune"),
            2
        );
    }

    #[tokio::test]
    async fn keeps_rows_fresh_after_now() {
        let (store, later) = store_around_now().await;
        store.repo.prune_expired(at(NOW_MS)).await.expect("a prune");

        assert_eq!(stored(&store, &later.key).await, Some(later));
    }

    #[tokio::test]
    async fn counts_rows_across_delete_chunks() {
        let store = store().await;
        let mut entries: Vec<FollowKnowledgeEntry> = (0..ROWS_SPANNING_THREE_DELETE_CHUNKS)
            .map(|n| expiring(twitch(&format!("expired-{n}")), at(0)))
            .collect();
        entries.push(expiring(twitch("fresh"), at(20_000)));
        store.repo.seed(&entries).await.expect("a seed");

        assert_eq!(
            store.repo.prune_expired(at(NOW_MS)).await.expect("a prune"),
            u64::try_from(ROWS_SPANNING_THREE_DELETE_CHUNKS).expect("a row count")
        );
    }
}

mod clear_platform {
    use super::*;

    async fn store_with_two_platforms() -> (Store, FollowKnowledgeEntry) {
        let store = store().await;
        let kick = entry(key(PlatformId::Kick, "viewer"), KnownFollow::Hidden, at(0));
        store
            .repo
            .seed(&[
                entry(twitch("viewer"), KnownFollow::Hidden, at(0)),
                entry(twitch("other"), KnownFollow::NotFollowing, at(0)),
                kick.clone(),
            ])
            .await
            .expect("a seed");
        (store, kick)
    }

    #[tokio::test]
    async fn removes_only_that_platform() {
        let (store, kick) = store_with_two_platforms().await;

        let removed = store
            .repo
            .clear_platform(PlatformId::Twitch, at(1))
            .await
            .expect("a clear");

        assert_eq!((removed, stored(&store, &kick.key).await), (2, Some(kick)));
    }

    #[tokio::test]
    async fn keeps_seeded_marker() {
        let (store, _) = store_with_two_platforms().await;
        store
            .repo
            .clear_platform(PlatformId::Twitch, at(1))
            .await
            .expect("a clear");

        assert!(store.repo.is_seeded().await.expect("the seeded marker"));
    }

    #[tokio::test]
    async fn keeps_entries_observed_from_bound() {
        let store = store().await;
        let at_bound = entry(twitch("at-bound"), KnownFollow::Hidden, at(10));
        let after_bound = entry(twitch("after-bound"), KnownFollow::Hidden, at(11));
        store
            .repo
            .seed(&[
                entry(twitch("before-bound"), KnownFollow::Hidden, at(9)),
                at_bound.clone(),
                after_bound.clone(),
            ])
            .await
            .expect("a seed");

        let removed = store
            .repo
            .clear_platform(PlatformId::Twitch, at(10))
            .await
            .expect("a clear");

        assert_eq!(
            (
                removed,
                stored(&store, &at_bound.key).await,
                stored(&store, &after_bound.key).await,
                row_count(&store).await
            ),
            (1, Some(at_bound), Some(after_bound), 2)
        );
    }
}
