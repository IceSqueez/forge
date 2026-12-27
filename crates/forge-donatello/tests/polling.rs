mod support;

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use forge_platform_core::{BuiltinControl, PlatformError, PollerPhase};
use forge_types::{Donation, DonationOrigin};
use rstest::rstest;
use serde_json::json;
use support::{Harness, MemoryCredentials, OTHER_TOKEN, Order, creds_with_token, donate, donates};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn after_baseline(order: Order, existing: usize) -> Harness {
    let mut h = Harness::start(order, donates(existing)).await;
    h.donations(existing).await;
    h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
        .await;
    h.list.forget_requests();
    h
}

fn add_new(h: &Harness, count: usize) {
    for index in 0..count {
        h.list.add(donate(
            &format!("NEW-{index:02}"),
            &format!("2026-07-02 10:{index:02}:00"),
        ));
    }
}

fn new_live_ids(count: usize) -> HashSet<(String, DonationOrigin)> {
    (0..count)
        .map(|index| (format!("NEW-{index:02}"), DonationOrigin::Live))
        .collect()
}

fn ids_and_origins(reported: &[Donation]) -> HashSet<(String, DonationOrigin)> {
    reported
        .iter()
        .map(|d| (d.donation_id.clone(), d.origin))
        .collect()
}

mod baseline {
    use super::*;

    #[tokio::test]
    async fn reports_every_existing_donation_as_history() {
        let existing = donates(45);
        let mut h = Harness::start(Order::NewestFirst, existing.clone()).await;

        let reported = h.donations(45).await;

        let ids: BTreeSet<String> = reported.iter().map(|d| d.donation_id.clone()).collect();
        let expected: BTreeSet<String> = existing
            .iter()
            .map(|d| d["pubId"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(ids, expected);
        assert!(reported.iter().all(|d| d.origin == DonationOrigin::History));
        assert_eq!(h.list.requested_pages(), vec![0, 1, 2]);
    }

    async fn baseline_with_arrival(
        order: Order,
        existing: usize,
        arrives_after_page: u64,
    ) -> (Harness, Vec<Donation>) {
        let arrival = (arrives_after_page, donate("NEW-00", "2026-07-02 10:00:00"));
        let mut h = Harness::start_with_arrival(order, donates(existing), arrival).await;
        let baseline = h.donations(existing).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;
        (h, baseline)
    }

    #[rstest]
    #[case::oldest_first_three_pages(Order::OldestFirst, 45, 1)]
    #[case::oldest_first_two_pages(Order::OldestFirst, 40, 0)]
    #[case::newest_first_three_pages(Order::NewestFirst, 45, 0)]
    #[case::newest_first_two_pages(Order::NewestFirst, 40, 0)]
    #[tokio::test]
    async fn excludes_donation_arriving_mid_baseline(
        #[case] order: Order,
        #[case] existing: usize,
        #[case] arrives_after_page: u64,
    ) {
        let (_h, baseline) = baseline_with_arrival(order, existing, arrives_after_page).await;

        assert!(
            baseline
                .iter()
                .all(|d| d.origin == DonationOrigin::History && d.donation_id != "NEW-00")
        );
    }

    #[rstest]
    #[case::oldest_first_three_pages(Order::OldestFirst, 45, 1)]
    #[case::oldest_first_two_pages(Order::OldestFirst, 40, 0)]
    #[case::newest_first_three_pages(Order::NewestFirst, 45, 0)]
    #[case::newest_first_two_pages(Order::NewestFirst, 40, 0)]
    #[tokio::test]
    async fn mid_baseline_arrival_is_reported_live(
        #[case] order: Order,
        #[case] existing: usize,
        #[case] arrives_after_page: u64,
    ) {
        let (mut h, _baseline) = baseline_with_arrival(order, existing, arrives_after_page).await;

        h.poll_now().await;
        let live = h.next().await.unwrap();

        assert_eq!(
            (live.donation_id.as_str(), live.origin),
            ("NEW-00", DonationOrigin::Live)
        );
    }
}

mod live {
    use super::*;

    #[tokio::test]
    async fn arrival_between_polls_is_reported_once() {
        let mut h = Harness::start(Order::NewestFirst, donates(3)).await;
        h.donations(3).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        h.list.add(donate("NEW-1", "2026-07-02 10:00:00"));
        h.poll_now().await;
        let first = h.next().await.unwrap();
        h.poll_now().await;
        h.list.add(donate("NEW-2", "2026-07-02 10:05:00"));
        h.poll_now().await;
        let second = h.next().await.unwrap();

        assert_eq!(
            [
                (first.donation_id.as_str(), first.origin),
                (second.donation_id.as_str(), second.origin)
            ],
            [
                ("NEW-1", DonationOrigin::Live),
                ("NEW-2", DonationOrigin::Live)
            ]
        );
    }

    #[tokio::test]
    async fn arrivals_are_reported_in_chronological_order() {
        let mut h = Harness::start(Order::NewestFirst, donates(2)).await;
        h.donations(2).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        h.list.add(donate("EARLY", "2026-07-02 10:00:00"));
        h.list.add(donate("LATE", "2026-07-02 10:00:01"));
        h.poll_now().await;
        let ids: Vec<String> = h
            .donations(2)
            .await
            .into_iter()
            .map(|d| d.donation_id)
            .collect();

        assert_eq!(ids, ["EARLY", "LATE"]);
    }
}

mod walk {
    use super::*;

    #[rstest]
    #[case::newest_first_one_arrival(Order::NewestFirst, 1, vec![0])]
    #[case::newest_first_twenty_five_arrivals(Order::NewestFirst, 25, vec![0, 1])]
    #[case::oldest_first_one_arrival(Order::OldestFirst, 1, vec![0, 2])]
    #[case::oldest_first_sixteen_arrivals(Order::OldestFirst, 16, vec![0, 3, 2])]
    #[tokio::test]
    async fn requests_pages_until_every_arrival_is_found(
        #[case] order: Order,
        #[case] arrivals: usize,
        #[case] walk: Vec<u64>,
    ) {
        let mut h = after_baseline(order, 45).await;

        add_new(&h, arrivals);
        h.poll_now().await;
        let reported = h.donations(arrivals).await;

        assert_eq!(ids_and_origins(&reported), new_live_ids(arrivals));
        assert_eq!(h.list.requested_pages(), walk);
    }

    #[rstest]
    #[case::oldest_first(Order::OldestFirst, 16, 1, vec![0, 3, 2])]
    #[case::newest_first(Order::NewestFirst, 45, 40, vec![0, 1, 2])]
    #[tokio::test]
    async fn interrupted_scan_resumes_without_over_walking(
        #[case] order: Order,
        #[case] arrivals: usize,
        #[case] before_failure: usize,
        #[case] walk: Vec<u64>,
    ) {
        let mut h = after_baseline(order, 45).await;
        let baseline_poll = h.provider.poll_status().last_poll_at;
        add_new(&h, arrivals);
        h.list.fail_after(
            2,
            ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE),
        );
        h.wake_poller();
        let mut reported = h.donations(before_failure).await;
        let failure = h.next().await;
        assert!(
            matches!(failure, Err(PlatformError::Http { status: 503, .. })),
            "{failure:?}"
        );
        h.list.forget_requests();

        h.wake_poller();
        reported.extend(h.donations(arrivals - before_failure).await);
        h.wait_for("completed retry", |s| s.last_poll_at != baseline_poll)
            .await;

        assert_eq!(ids_and_origins(&reported), new_live_ids(arrivals));
        assert_eq!(h.list.requested_pages(), walk);
    }

    #[rstest]
    #[case::newest_first_shrunk_total(Order::NewestFirst, &["D-010", "D-011"], vec![0])]
    #[case::oldest_first_shrunk_total(Order::OldestFirst, &["D-010", "D-011"], vec![0, 2])]
    #[case::newest_first_unchanged_total(Order::NewestFirst, &["D-010"], vec![0])]
    #[case::oldest_first_unchanged_total(Order::OldestFirst, &["D-010"], vec![0, 2])]
    #[tokio::test]
    async fn arrival_after_removal_is_reported_live(
        #[case] order: Order,
        #[case] removed: &[&str],
        #[case] walk: Vec<u64>,
    ) {
        let mut h = after_baseline(order, 45).await;

        for id in removed {
            h.list.remove(id);
        }
        add_new(&h, 1);
        h.poll_now().await;
        let reported = h.next().await.unwrap();

        assert_eq!(
            (reported.donation_id.as_str(), reported.origin),
            ("NEW-00", DonationOrigin::Live)
        );
        assert_eq!(h.list.requested_pages(), walk);
    }

    #[tokio::test]
    async fn scan_after_shrink_counts_from_smaller_total() {
        let mut h = after_baseline(Order::NewestFirst, 45).await;
        h.list.remove("D-010");
        h.poll_now().await;
        h.list.forget_requests();

        h.poll_now().await;

        assert_eq!(h.list.requested_pages(), vec![0]);
    }

    #[tokio::test]
    async fn replacements_straddling_page_boundary_are_reported() {
        let mut h = after_baseline(Order::OldestFirst, 41).await;
        h.list.remove("D-010");
        h.list.remove("D-011");
        add_new(&h, 2);

        h.poll_now().await;
        h.poll_now().await;
        let reported = h.donations(2).await;

        assert_eq!(ids_and_origins(&reported), new_live_ids(2));
    }

    mod stops_after_one_page {
        use super::*;

        #[rstest]
        #[case::newest_first(Order::NewestFirst, vec![0, 1])]
        #[case::oldest_first(Order::OldestFirst, vec![0, 2])]
        #[tokio::test]
        async fn when_list_shrinks_without_arrival(#[case] order: Order, #[case] walk: Vec<u64>) {
            let mut h = after_baseline(order, 45).await;

            h.list.remove("D-010");
            h.poll_now().await;

            assert_eq!(h.list.requested_pages(), walk);
            h.assert_only_a_later_arrival_is_reported_next().await;
        }

        #[tokio::test]
        async fn when_oldest_first_list_is_unchanged() {
            let mut h = after_baseline(Order::OldestFirst, 45).await;

            h.poll_now().await;

            assert_eq!(h.list.requested_pages(), vec![0, 2]);
            h.assert_only_a_later_arrival_is_reported_next().await;
        }

        #[tokio::test]
        async fn when_arrivals_are_restored_donations() {
            let existing = donates(45);
            let mut h = after_baseline(Order::OldestFirst, 45).await;
            h.list.remove("D-010");
            h.list.remove("D-011");
            h.poll_now().await;
            h.list.forget_requests();

            h.list.add(existing[10].clone());
            h.list.add(existing[11].clone());
            h.poll_now().await;

            assert_eq!(h.list.requested_pages(), vec![0, 2]);
            h.assert_only_a_later_arrival_is_reported_next().await;
        }
    }
}

mod rejection {
    use super::*;

    #[tokio::test]
    async fn unreadable_donations_do_not_block_others() {
        let mut bad_currency = donate("BAD-CURRENCY", "2026-07-01 10:00:00");
        bad_currency["currency"] = json!("UAHX");
        let mut bad_amount = donate("BAD-AMOUNT", "2026-07-01 10:01:00");
        bad_amount["amount"] = json!(true);
        let mut no_id = donate("ignored", "2026-07-01 10:02:00");
        no_id.as_object_mut().unwrap().remove("pubId");
        let initial = vec![
            bad_currency,
            donate("GOOD", "2026-07-01 10:03:00"),
            bad_amount,
            no_id,
        ];
        let mut h = Harness::start(Order::OldestFirst, initial).await;

        let good = h.next().await.unwrap();
        let rejected = [h.next().await, h.next().await];
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;
        h.list.add(donate("AFTER", "2026-07-02 10:00:00"));
        h.poll_now().await;
        let after = h.next().await.unwrap();

        assert_eq!(good.donation_id, "GOOD");
        assert!(
            rejected
                .iter()
                .all(|r| matches!(r, Err(PlatformError::MalformedResponse { .. }))),
            "{rejected:?}"
        );
        assert_eq!(after.donation_id, "AFTER");
    }
}

mod failure {
    use super::*;

    async fn failing_first_page(response: ResponseTemplate) -> Harness {
        let list = Harness::empty_list(Order::NewestFirst);
        list.fail_next(response);
        list.add(donate("D-1", "2026-07-01 10:00:00"));
        let server = MockServer::start().await;
        support::mount_me(&server).await;
        support::mount_donates(&server, &list).await;
        Harness::with_server(server, list, creds_with_token(support::TOKEN))
    }

    fn malformed_page() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("{\"content\": [ not json")
    }

    fn unavailable() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE)
    }

    type Failure = Result<Donation, PlatformError>;

    #[rstest]
    #[case::malformed_page(
        malformed_page(),
        |failure: &Failure| matches!(failure, Err(PlatformError::MalformedResponse { .. }))
    )]
    #[case::server_error(
        unavailable(),
        |failure: &Failure| matches!(failure, Err(PlatformError::Http { status: 503, .. }))
    )]
    #[tokio::test]
    async fn page_failure_reaches_stream_as(
        #[case] response: ResponseTemplate,
        #[case] expected: fn(&Failure) -> bool,
    ) {
        let mut h = failing_first_page(response).await;

        let failure = h.next().await;

        assert!(expected(&failure), "{failure:?}");
    }

    #[rstest]
    #[case::malformed_page(malformed_page())]
    #[case::server_error(unavailable())]
    #[tokio::test]
    async fn page_failure_moves_poller_to_retrying(#[case] response: ResponseTemplate) {
        let mut h = failing_first_page(response).await;

        let _failure = h.next().await;

        assert_eq!(h.provider.poll_status().phase, PollerPhase::Retrying);
    }

    async fn user_fixable(me_status: Option<u16>) -> Harness {
        let server = MockServer::start().await;
        let creds = match me_status {
            Some(status) => {
                Mock::given(method("GET"))
                    .and(path("/me"))
                    .respond_with(ResponseTemplate::new(status))
                    .mount(&server)
                    .await;
                creds_with_token(support::TOKEN)
            }
            None => Arc::new(MemoryCredentials::default()),
        };
        let list = Harness::empty_list(Order::NewestFirst);
        support::mount_donates(&server, &list).await;
        Harness::ticking_with_server(server, list, creds)
    }

    #[rstest]
    #[case::unauthorized(
        Some(401),
        |failure: &Failure| matches!(failure, Err(PlatformError::ReauthRequired { platform }) if platform == "donatello")
    )]
    #[case::profile_missing(
        Some(404),
        |failure: &Failure| matches!(failure, Err(PlatformError::Auth { .. }))
    )]
    #[case::no_token(None, |failure: &Failure| matches!(failure, Err(PlatformError::Auth { .. })))]
    #[tokio::test]
    async fn user_fixable_error_reaches_stream_as(
        #[case] me_status: Option<u16>,
        #[case] expected: fn(&Failure) -> bool,
    ) {
        let mut h = user_fixable(me_status).await;

        let failure = h.next().await;

        assert!(expected(&failure), "{failure:?}");
    }

    #[rstest]
    #[case::unauthorized(Some(401), PollerPhase::ActionRequired)]
    #[case::profile_missing(Some(404), PollerPhase::ActionRequired)]
    #[case::no_token(None, PollerPhase::AwaitingToken)]
    #[tokio::test]
    async fn user_fixable_error_parks_poller_in(
        #[case] me_status: Option<u16>,
        #[case] phase: PollerPhase,
    ) {
        let mut h = user_fixable(me_status).await;

        let _failure = h.next().await;

        assert_eq!(h.provider.poll_status().phase, phase);
    }

    #[rstest]
    #[case::unauthorized(Some(401), 1)]
    #[case::profile_missing(Some(404), 1)]
    #[case::no_token(None, 0)]
    #[tokio::test]
    async fn user_fixable_error_stops_polling(
        #[case] me_status: Option<u16>,
        #[case] me_requests: usize,
    ) {
        let mut h = user_fixable(me_status).await;
        let _failure = h.next().await;

        Harness::outlast_several_ticks().await;

        assert_eq!(h.me_requests().await, me_requests);
    }
}

mod lifecycle {
    use super::*;

    #[tokio::test]
    async fn resume_after_pause_reports_only_new_donations() {
        let mut h = Harness::start(Order::NewestFirst, donates(2)).await;
        h.donations(2).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        assert!(h.provider.disconnect().await.is_ok());
        h.wait_for("paused", |s| s.phase == PollerPhase::Paused)
            .await;
        h.list.add(donate("NEW-1", "2026-07-02 10:00:00"));
        assert!(h.provider.reconnect().await.is_ok());
        let next = h.next().await.unwrap();

        assert_eq!(
            (next.donation_id.as_str(), next.origin),
            ("NEW-1", DonationOrigin::Live)
        );
    }

    #[tokio::test]
    async fn pause_mid_page_loses_no_arrivals() {
        let mut h = after_baseline(Order::NewestFirst, 45).await;
        add_new(&h, 21);
        h.list.forget_requests();
        h.list.fail_after(
            1,
            ResponseTemplate::new(reqwest::StatusCode::OK).set_delay(support::WAIT * 10),
        );

        h.wake_poller();
        h.wait_for_requests(2).await;
        assert!(h.provider.disconnect().await.is_ok());
        let collected = h.donations(20).await;
        h.wait_for("paused", |s| s.phase == PollerPhase::Paused)
            .await;
        assert!(h.provider.reconnect().await.is_ok());
        let rest = h.donations(1).await;

        let reported: Vec<Donation> = collected.into_iter().chain(rest).collect();
        assert_eq!(ids_and_origins(&reported), new_live_ids(21));
    }
}

mod token {
    use super::*;

    #[tokio::test]
    async fn saving_different_token_takes_fresh_baseline() {
        let mut h = Harness::start(Order::NewestFirst, donates(1)).await;
        h.donations(1).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        assert!(h.provider.save_token(OTHER_TOKEN).await.is_ok());
        let again = h.next().await.unwrap();

        assert_eq!(
            (again.donation_id.as_str(), again.origin),
            ("D-000", DonationOrigin::History)
        );
    }

    #[tokio::test]
    async fn removing_token_moves_poller_to_awaiting_token() {
        let mut h = Harness::start(Order::NewestFirst, donates(1)).await;
        h.donations(1).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        assert!(matches!(h.provider.remove_token().await, Ok(true)));
        let failure = h.next().await;

        assert!(
            matches!(failure, Err(PlatformError::Auth { .. })),
            "{failure:?}"
        );
        assert_eq!(h.provider.poll_status().phase, PollerPhase::AwaitingToken);
    }
}
