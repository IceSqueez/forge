#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use forge_storage::{BAN_LEDGER_LIST_CAP, BanLedgerEntry, BanLedgerKey, BanLedgerRepo, BanOrigin};
use forge_storage_sqlite::{MIGRATIONS, SqliteBanLedgerRepo, SqlitePools, apply_migrations};
use forge_types::PlatformId;
use rstest::rstest;
use sqlx::SqlitePool;
use time::{Duration, OffsetDateTime};

use crate::common;

const VERSION_BEFORE_BAN_LEDGER: i64 = 51;
const BAN_LEDGER_VERSION: i64 = VERSION_BEFORE_BAN_LEDGER + 1;
const VERSION_BEFORE_AGE_BASIS: i64 = 83;
const CHANNEL: &str = "channel";
const TEN_MINUTES: Duration = Duration::minutes(10);

struct Ledger {
    repo: SqliteBanLedgerRepo,
    pools: common::Sandboxed<SqlitePools>,
}

async fn ledger() -> Ledger {
    let pools = common::migrated_pools().await;
    Ledger {
        repo: SqliteBanLedgerRepo::new(pools.clone()),
        pools,
    }
}

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_790_000_000 + seconds).expect("a valid instant")
}

fn key(platform: PlatformId, channel_id: &str, viewer_id: &str) -> BanLedgerKey {
    BanLedgerKey {
        platform,
        channel_id: channel_id.to_owned(),
        viewer_id: viewer_id.to_owned(),
    }
}

fn ban(key: BanLedgerKey, banned_at: OffsetDateTime, term: Option<Duration>) -> BanLedgerEntry {
    BanLedgerEntry {
        viewer_name: format!("name_of_{}", key.viewer_id),
        key,
        reason: Some("spam".to_owned()),
        moderator: Some("mod".to_owned()),
        banned_at,
        expires_at: term.map(|term| banned_at + term),
        platform_ban_id: None,
        origin: BanOrigin::IssuedByForge,
    }
}

fn kick(viewer_id: &str) -> BanLedgerKey {
    key(PlatformId::Kick, CHANNEL, viewer_id)
}

async fn raw_row_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM ban_ledger")
        .fetch_one(pool)
        .await
        .expect("a row count")
}

mod upsert {
    use super::*;

    #[tokio::test]
    async fn stores_entry_when_ledger_empty() {
        let ledger = ledger().await;
        let entry = ban(kick("v1"), at(0), Some(TEN_MINUTES));

        let returned = ledger.repo.upsert(&entry, at(0)).await.unwrap();

        assert_eq!(
            (returned, ledger.repo.get(&entry.key, at(1)).await.unwrap()),
            (entry.clone(), Some(entry))
        );
    }

    #[tokio::test]
    async fn merges_observed_continuation() {
        let ledger = ledger().await;
        let issued = ban(kick("v1"), at(0), Some(TEN_MINUTES));
        ledger.repo.upsert(&issued, at(0)).await.unwrap();
        let observed = BanLedgerEntry {
            viewer_name: "renamed".to_owned(),
            platform_ban_id: Some("platform-id".to_owned()),
            origin: BanOrigin::Observed,
            ..ban(kick("v1"), at(30), Some(TEN_MINUTES))
        };
        let expected = BanLedgerEntry {
            viewer_name: "renamed".to_owned(),
            platform_ban_id: Some("platform-id".to_owned()),
            ..issued
        };

        let returned = ledger.repo.upsert(&observed, at(30)).await.unwrap();

        assert_eq!(returned, expected);
        assert_eq!(
            ledger.repo.get(&expected.key, at(31)).await.unwrap(),
            Some(expected)
        );
    }

    #[tokio::test]
    async fn deletes_expired_rows_of_every_key() {
        let ledger = ledger().await;
        let other_channel = key(PlatformId::Twitch, "elsewhere", "v2");
        for entry in [
            ban(kick("expired"), at(0), Some(TEN_MINUTES)),
            ban(other_channel, at(0), Some(TEN_MINUTES)),
            ban(kick("permanent"), at(0), None),
            ban(kick("still_active"), at(0), Some(Duration::hours(1))),
        ] {
            ledger.repo.upsert(&entry, at(0)).await.unwrap();
        }

        ledger
            .repo
            .upsert(&ban(kick("fresh"), at(600), None), at(600))
            .await
            .unwrap();

        assert_eq!(raw_row_count(ledger.pools.writer()).await, 3);
    }

    #[tokio::test]
    async fn truncates_timestamps_to_milliseconds() {
        let ledger = ledger().await;
        let sub_milli = Duration::nanoseconds(123_456_789);
        let entry = ban(kick("v1"), at(0) + sub_milli, Some(TEN_MINUTES));
        let truncated = BanLedgerEntry {
            banned_at: at(0) + Duration::milliseconds(123),
            expires_at: Some(at(600) + Duration::milliseconds(123)),
            ..entry.clone()
        };

        let returned = ledger.repo.upsert(&entry, at(0)).await.unwrap();
        let fetched = ledger.repo.get(&entry.key, at(1)).await.unwrap();

        assert_eq!((returned, fetched), (truncated.clone(), Some(truncated)));
    }
}

mod get {
    use super::*;

    #[rstest]
    #[case::one_millisecond_before_expiry(-Duration::MILLISECOND, true)]
    #[case::at_expiry(Duration::ZERO, false)]
    #[case::after_expiry(Duration::HOUR, false)]
    #[tokio::test]
    async fn shows_ban_only_before_expiry(#[case] offset: Duration, #[case] visible: bool) {
        let ledger = ledger().await;
        let entry = ban(kick("v1"), at(0), Some(TEN_MINUTES));
        ledger.repo.upsert(&entry, at(0)).await.unwrap();

        let found = ledger.repo.get(&entry.key, at(600) + offset).await.unwrap();

        assert_eq!(found.is_some(), visible);
    }
}

mod list_active {
    use super::*;

    async fn listed_viewers(ledger: &Ledger) -> Vec<String> {
        for entry in [
            ban(kick("b_same_time"), at(100), None),
            ban(kick("oldest"), at(0), None),
            ban(kick("a_same_time"), at(100), Some(TEN_MINUTES)),
            ban(kick("newest"), at(200), None),
            ban(kick("expires_at_now"), at(0), Some(Duration::seconds(300))),
        ] {
            ledger.repo.upsert(&entry, at(0)).await.unwrap();
        }
        ledger
            .repo
            .list_active(PlatformId::Kick, CHANNEL, at(300), usize::MAX)
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.key.viewer_id)
            .collect()
    }

    #[tokio::test]
    async fn skips_bans_expiring_at_now() {
        let ledger = ledger().await;

        assert!(
            !listed_viewers(&ledger)
                .await
                .contains(&"expires_at_now".to_owned())
        );
    }

    #[tokio::test]
    async fn orders_newest_first_then_by_viewer_id() {
        let ledger = ledger().await;

        assert_eq!(
            listed_viewers(&ledger).await,
            ["newest", "a_same_time", "b_same_time", "oldest"]
        );
    }

    #[rstest]
    #[case::zero(0, 0)]
    #[case::one_under_cap(BAN_LEDGER_LIST_CAP - 1, BAN_LEDGER_LIST_CAP - 1)]
    #[case::at_cap(BAN_LEDGER_LIST_CAP, BAN_LEDGER_LIST_CAP)]
    #[case::one_over_cap(BAN_LEDGER_LIST_CAP + 1, BAN_LEDGER_LIST_CAP)]
    #[case::unbounded(usize::MAX, BAN_LEDGER_LIST_CAP)]
    #[tokio::test]
    async fn clamps_limit_to_cap(#[case] limit: usize, #[case] expected: usize) {
        let ledger = ledger().await;
        sqlx::query(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?)
             INSERT INTO ban_ledger
                (platform, channel_id, viewer_id, viewer_name, banned_at, origin)
             SELECT 'kick', ?, 'viewer' || n, 'name', n, 'observed' FROM seq",
        )
        .bind(i64::try_from(BAN_LEDGER_LIST_CAP + 1).unwrap())
        .bind(CHANNEL)
        .execute(ledger.pools.writer())
        .await
        .expect("seeded bans");

        let listed = ledger
            .repo
            .list_active(PlatformId::Kick, CHANNEL, at(0), limit)
            .await
            .unwrap();

        assert_eq!(listed.len(), expected);
    }
}

mod remove {
    use super::*;

    #[rstest]
    #[case::other_channel(key(PlatformId::Kick, "other_channel", "shared_viewer"))]
    #[case::other_platform(key(PlatformId::YouTube, CHANNEL, "shared_viewer"))]
    #[tokio::test]
    async fn keeps_ban_of_same_viewer_under_other_key(#[case] other: BanLedgerKey) {
        let ledger = ledger().await;
        let removed = kick("shared_viewer");
        for entry_key in [&removed, &other] {
            ledger
                .repo
                .upsert(&ban(entry_key.clone(), at(0), None), at(0))
                .await
                .unwrap();
        }

        ledger.repo.remove(&removed).await.unwrap();

        assert!(ledger.repo.get(&other, at(0)).await.unwrap().is_some());
    }

    #[rstest]
    #[case::stored(1, true)]
    #[case::already_removed(2, false)]
    #[tokio::test]
    async fn returns_whether_row_existed(#[case] removals: usize, #[case] expected: bool) {
        let ledger = ledger().await;
        let entry = ban(kick("v1"), at(0), None);
        ledger.repo.upsert(&entry, at(0)).await.unwrap();
        for _ in 1..removals {
            ledger.repo.remove(&entry.key).await.unwrap();
        }

        assert_eq!(ledger.repo.remove(&entry.key).await.unwrap(), expected);
    }
}

mod migration {
    use super::*;

    async fn pools_through_ban_ledger_with_viewer() -> common::Sandboxed<SqlitePools> {
        let pools = common::empty_pools().await;
        MIGRATIONS
            .run_to(VERSION_BEFORE_BAN_LEDGER, pools.writer())
            .await
            .expect("the schema before the ban ledger");
        sqlx::query(
            "INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
             VALUES ('kick', '42', 'existing', 7, 9)",
        )
        .execute(pools.writer())
        .await
        .expect("a viewer row");
        MIGRATIONS
            .run_to(BAN_LEDGER_VERSION, pools.writer())
            .await
            .expect("the ban ledger migration");
        pools
    }

    #[tokio::test]
    async fn creates_ban_ledger_table_with_indexes() {
        let pools = pools_through_ban_ledger_with_viewer().await;

        let mut objects: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE tbl_name = 'ban_ledger' AND sql IS NOT NULL",
        )
        .fetch_all(pools.writer())
        .await
        .expect("schema objects");
        objects.sort();

        assert_eq!(
            objects,
            [
                "ban_ledger",
                "idx_ban_ledger_channel_banned_at",
                "idx_ban_ledger_expires_at"
            ]
        );
    }

    #[tokio::test]
    async fn keeps_existing_viewer_rows() {
        let pools = pools_through_ban_ledger_with_viewer().await;

        let viewer: (String, i64, i64) = sqlx::query_as(
            "SELECT username, first_seen_at, last_seen_at FROM viewers WHERE viewer_id = '42'",
        )
        .fetch_one(pools.writer())
        .await
        .expect("the existing viewer");

        assert_eq!(viewer, ("existing".to_owned(), 7, 9));
    }

    #[tokio::test]
    async fn age_basis_dates_existing_bans_from_issue_time() {
        let pools = common::empty_pools().await;
        MIGRATIONS
            .run_to(VERSION_BEFORE_AGE_BASIS, pools.writer())
            .await
            .expect("the schema before the age basis");
        for (viewer_id, banned_at) in [("v1", 1_000_i64), ("v2", 2_000)] {
            sqlx::query(
                "INSERT INTO ban_ledger (platform, channel_id, viewer_id, viewer_name, banned_at, origin)
                 VALUES ('kick', 'channel', ?, 'name', ?, 'observed')",
            )
            .bind(viewer_id)
            .bind(banned_at)
            .execute(pools.writer())
            .await
            .expect("an existing ban");
        }

        apply_migrations(pools.writer()).await.expect("migrate");

        let reported: Vec<(String, i64)> =
            sqlx::query_as("SELECT viewer_id, last_reported_at FROM ban_ledger ORDER BY viewer_id")
                .fetch_all(pools.writer())
                .await
                .expect("the migrated bans");
        assert_eq!(
            reported,
            [("v1".to_owned(), 1_000), ("v2".to_owned(), 2_000)]
        );
    }
}
