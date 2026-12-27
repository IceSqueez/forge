#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;

use std::sync::Arc;

use common::{Sandboxed, TEST_KEY};
use forge_storage::{DataProvider, DonationRepo, StorageError, StoredDonation};
use forge_storage_sqlite::SqliteBackend;
use forge_types::{CurrencyCode, Donation, DonationOrigin, Donor, IntegrationId, MoneyAmount};
use rstest::rstest;
use time::{Duration, OffsetDateTime};

const PROVIDER: &str = "donatello";
const OTHER_PROVIDER: &str = "monobank";
const DONOR_NAME: &str = "SecretDonorName";
const MESSAGE: &str = "private message body";
const CONCURRENT_INSERTS: usize = 16;

async fn backend() -> Sandboxed<SqliteBackend> {
    common::migrated_backend(TEST_KEY).await
}

fn repo(backend: &SqliteBackend) -> Arc<dyn DonationRepo> {
    backend.donation_repo()
}

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_790_000_000 + seconds).expect("a valid instant")
}

fn uah() -> CurrencyCode {
    CurrencyCode::parse("UAH").expect("a currency")
}

fn donation(id: &str, occurred_at: OffsetDateTime, origin: DonationOrigin) -> Donation {
    Donation {
        provider: IntegrationId::new(PROVIDER),
        donation_id: id.to_owned(),
        donor: Donor::Named(DONOR_NAME.to_owned()),
        message: Some(MESSAGE.to_owned()),
        amount: MoneyAmount::from_micros(150_500_000, uah()),
        occurred_at,
        origin,
    }
}

fn live(id: &str, occurred_at: OffsetDateTime) -> Donation {
    donation(id, occurred_at, DonationOrigin::Live)
}

fn ids(stored: &[StoredDonation]) -> Vec<&str> {
    stored
        .iter()
        .map(|s| s.donation.donation_id.as_str())
        .collect()
}

async fn stored(repo: &Arc<dyn DonationRepo>, id: &str) -> StoredDonation {
    repo.list_recent(usize::MAX)
        .await
        .expect("list")
        .into_iter()
        .find(|s| s.donation.donation_id == id)
        .expect("the stored donation")
}

mod insert_if_new {
    use super::*;

    #[tokio::test]
    async fn stores_first_seen_donation() {
        let backend = backend().await;
        let repo = repo(&backend);
        let original = live("d-1", at(0));

        let inserted = repo.insert_if_new(&original, at(5)).await.expect("insert");

        assert_eq!(
            (inserted, repo.list_recent(10).await.expect("list")),
            (
                true,
                vec![StoredDonation {
                    donation: original,
                    received_at: at(5),
                    announced_at: None,
                }]
            )
        );
    }

    #[tokio::test]
    async fn keeps_first_copy_of_duplicate() {
        let backend = backend().await;
        let repo = repo(&backend);
        repo.insert_if_new(&live("d-1", at(0)), at(5))
            .await
            .expect("first");
        let mut redelivered = live("d-1", at(0));
        redelivered.message = Some("changed".to_owned());

        repo.insert_if_new(&redelivered, at(9))
            .await
            .expect("second");

        let kept = stored(&repo, "d-1").await;
        assert_eq!(
            (kept.donation.message.as_deref(), kept.received_at),
            (Some(MESSAGE), at(5))
        );
    }

    #[tokio::test]
    async fn stores_same_id_from_other_provider() {
        let backend = backend().await;
        let repo = repo(&backend);
        repo.insert_if_new(&live("d-1", at(0)), at(5))
            .await
            .expect("first");
        let mut other = live("d-1", at(0));
        other.provider = IntegrationId::new(OTHER_PROVIDER);

        let inserted = repo.insert_if_new(&other, at(5)).await.expect("other");

        assert_eq!(
            (inserted, repo.list_recent(10).await.expect("list").len()),
            (true, 2)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn reports_new_once_under_concurrency() {
        let backend = backend().await;
        let repo = repo(&backend);
        let tasks: Vec<_> = (0..CONCURRENT_INSERTS)
            .map(|_| {
                let repo = Arc::clone(&repo);
                tokio::spawn(async move { repo.insert_if_new(&live("d-1", at(0)), at(5)).await })
            })
            .collect();

        let mut reported_new = 0;
        for task in tasks {
            if task.await.expect("join").expect("insert") {
                reported_new += 1;
            }
        }

        assert_eq!(
            (
                reported_new,
                repo.list_recent(100).await.expect("list").len()
            ),
            (1, 1)
        );
    }

    #[tokio::test]
    async fn rejects_test_origin_without_recording() {
        let backend = backend().await;
        let repo = repo(&backend);

        let result = repo
            .insert_if_new(&donation("d-1", at(0), DonationOrigin::Test), at(5))
            .await;

        assert!(
            matches!(result, Err(StorageError::ValidationFailed { ref field, .. }) if field == "origin"),
            "{result:?}"
        );
        assert!(repo.list_recent(10).await.expect("list").is_empty());
    }

    #[tokio::test]
    async fn accepts_largest_storable_amount() {
        let backend = backend().await;
        let repo = repo(&backend);
        let mut largest = live("d-1", at(0));
        largest.amount = MoneyAmount::from_micros(i64::MAX as u64, uah());

        repo.insert_if_new(&largest, at(5)).await.expect("insert");

        assert_eq!(stored(&repo, "d-1").await.donation.amount, largest.amount);
    }

    #[tokio::test]
    async fn rejects_amount_one_micro_past_ledger_range() {
        let backend = backend().await;
        let repo = repo(&backend);
        let mut too_large = live("d-1", at(0));
        too_large.amount = MoneyAmount::from_micros(i64::MAX as u64 + 1, uah());

        let result = repo.insert_if_new(&too_large, at(5)).await;

        assert!(
            matches!(result, Err(StorageError::ValidationFailed { ref field, .. }) if field == "amount"),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn marks_history_origin_announced_at_receipt() {
        let backend = backend().await;
        let repo = repo(&backend);

        repo.insert_if_new(&donation("d-1", at(0), DonationOrigin::History), at(5))
            .await
            .expect("insert");

        assert_eq!(stored(&repo, "d-1").await.announced_at, Some(at(5)));
    }

    #[rstest]
    #[case::named(Donor::Named(DONOR_NAME.to_owned()))]
    #[case::anonymous(Donor::Anonymous)]
    #[case::hidden(Donor::Hidden)]
    #[tokio::test]
    async fn round_trips_donor(#[case] donor: Donor) {
        let backend = backend().await;
        let repo = repo(&backend);
        let mut d = live("d-1", at(0));
        d.donor = donor.clone();
        repo.insert_if_new(&d, at(5)).await.expect("insert");

        assert_eq!(stored(&repo, "d-1").await.donation.donor, donor);
    }

    #[tokio::test]
    async fn round_trips_missing_message() {
        let backend = backend().await;
        let repo = repo(&backend);
        let mut silent = live("d-1", at(0));
        silent.message = None;

        repo.insert_if_new(&silent, at(5)).await.expect("insert");

        assert_eq!(stored(&repo, "d-1").await.donation.message, None);
    }
}

mod mark_announced {
    use super::*;

    #[tokio::test]
    async fn keeps_first_stamp() {
        let backend = backend().await;
        let repo = repo(&backend);
        let provider = IntegrationId::new(PROVIDER);
        repo.insert_if_new(&live("d-1", at(0)), at(5))
            .await
            .expect("insert");
        repo.mark_announced(&provider, "d-1", at(7))
            .await
            .expect("mark");
        repo.mark_announced(&provider, "d-1", at(9))
            .await
            .expect("mark again");

        assert_eq!(stored(&repo, "d-1").await.announced_at, Some(at(7)));
    }
}

mod list_recent {
    use super::*;

    #[tokio::test]
    async fn orders_newest_first_with_later_insert_winning_ties() {
        let backend = backend().await;
        let repo = repo(&backend);
        for (id, occurred) in [
            ("old", 0),
            ("tie-first", 10),
            ("newest", 20),
            ("tie-second", 10),
        ] {
            repo.insert_if_new(&live(id, at(occurred)), at(30))
                .await
                .expect("insert");
        }

        let listed = repo.list_recent(10).await.expect("list");

        assert_eq!(ids(&listed), ["newest", "tie-second", "tie-first", "old"]);
    }

    #[rstest]
    #[case::zero(0, &[])]
    #[case::under_count(2, &["c", "b"])]
    #[case::at_count(3, &["c", "b", "a"])]
    #[case::over_count(4, &["c", "b", "a"])]
    #[tokio::test]
    async fn caps_at_limit_keeping_newest(#[case] limit: usize, #[case] expected: &[&str]) {
        let backend = backend().await;
        let repo = repo(&backend);
        for (id, occurred) in [("a", 0), ("b", 10), ("c", 20)] {
            repo.insert_if_new(&live(id, at(occurred)), at(30))
                .await
                .expect("insert");
        }

        let listed = repo.list_recent(limit).await.expect("list");

        assert_eq!(ids(&listed), expected);
    }
}

#[rstest]
#[case::empty_ledger(false, PROVIDER, false)]
#[case::recorded_provider(true, PROVIDER, true)]
#[case::other_provider(true, OTHER_PROVIDER, false)]
#[tokio::test]
async fn has_donations_from_reports_provider_presence(
    #[case] recorded: bool,
    #[case] queried: &str,
    #[case] expected: bool,
) {
    let backend = backend().await;
    let repo = repo(&backend);
    if recorded {
        repo.insert_if_new(&live("d-1", at(0)), at(5))
            .await
            .expect("insert");
    }

    let present = repo
        .has_donations_from(&IntegrationId::new(queried))
        .await
        .expect("query");

    assert_eq!(present, expected);
}

mod list_unannounced_occurred_since {
    use super::*;

    #[tokio::test]
    async fn returns_unannounced_from_cutoff_oldest_first() {
        let backend = backend().await;
        let repo = repo(&backend);
        let cutoff = at(100);
        repo.insert_if_new(
            &live("just-before", cutoff - Duration::milliseconds(1)),
            at(200),
        )
        .await
        .expect("insert");
        repo.insert_if_new(&live("later", at(150)), at(200))
            .await
            .expect("insert");
        repo.insert_if_new(&live("at-cutoff", cutoff), at(200))
            .await
            .expect("insert");
        repo.insert_if_new(&live("announced", at(120)), at(200))
            .await
            .expect("insert");
        repo.mark_announced(&IntegrationId::new(PROVIDER), "announced", at(201))
            .await
            .expect("mark");

        let pending = repo
            .list_unannounced_occurred_since(cutoff)
            .await
            .expect("catch-up");

        assert_eq!(ids(&pending), ["at-cutoff", "later"]);
    }

    #[tokio::test]
    async fn excludes_history_origin() {
        let backend = backend().await;
        let repo = repo(&backend);
        repo.insert_if_new(&donation("past", at(150), DonationOrigin::History), at(200))
            .await
            .expect("insert");

        let pending = repo
            .list_unannounced_occurred_since(at(100))
            .await
            .expect("catch-up");

        assert!(pending.is_empty(), "{:?}", ids(&pending));
    }
}

mod mark_announced_all_occurred_before {
    use super::*;

    const CUTOFF_SECS: i64 = 100;

    async fn settled_ledger(repo: &Arc<dyn DonationRepo>) -> u64 {
        for (id, occurred) in [
            ("stale-a", at(10)),
            ("stale-b", at(50)),
            ("fresh", at(CUTOFF_SECS)),
        ] {
            repo.insert_if_new(&live(id, occurred), at(200))
                .await
                .expect("insert");
        }
        repo.insert_if_new(&live("already", at(20)), at(200))
            .await
            .expect("insert");
        repo.mark_announced(&IntegrationId::new(PROVIDER), "already", at(201))
            .await
            .expect("mark");
        repo.mark_announced_all_occurred_before(at(CUTOFF_SECS), at(300))
            .await
            .expect("settle")
    }

    #[tokio::test]
    async fn returns_settled_count() {
        let backend = backend().await;
        let repo = repo(&backend);

        assert_eq!(settled_ledger(&repo).await, 2);
    }

    #[tokio::test]
    async fn stamps_only_stale_unannounced_donations() {
        let backend = backend().await;
        let repo = repo(&backend);
        settled_ledger(&repo).await;

        let mut announced = Vec::new();
        for id in ["stale-a", "stale-b", "fresh", "already"] {
            announced.push(stored(&repo, id).await.announced_at);
        }
        assert_eq!(
            announced,
            vec![Some(at(300)), Some(at(300)), None, Some(at(201))]
        );
    }
}
