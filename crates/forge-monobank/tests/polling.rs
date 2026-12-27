mod support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use forge_monobank::{MonobankRateLimits, PollFailure};
use forge_net::RateLimitOutcome;
use forge_platform_core::{BuiltinControl, DonationProvider, PlatformError, PollerPhase};
use forge_types::DonationOrigin;
use rstest::rstest;
use serde_json::json;
use support::{
    Bank, CLIENT_INFO, Harness, JAR, MemoryCredentials, OTHER_JAR, STATEMENT_PREFIX,
    ScriptedLimiter, TOKEN, creds_with, jar_id, now_unix, top_up,
};
use wiremock::ResponseTemplate;

const HOUR: i64 = 3_600;
const STEADY_POLLS: usize = 3;

mod baseline {
    use super::*;

    #[tokio::test]
    async fn recent_top_up_is_history() {
        let bank = Bank::new(&[JAR]);
        bank.add(JAR, top_up("OLD", now_unix() - 600));
        let mut h = Harness::start(bank).await;

        let history = h.next().await.unwrap();

        assert_eq!(
            (history.donation_id.as_str(), history.origin),
            ("OLD", DonationOrigin::History)
        );
    }

    #[tokio::test]
    async fn top_up_beyond_history_horizon_is_skipped() {
        let bank = Bank::new(&[JAR]);
        bank.add(JAR, top_up("ANCIENT", now_unix() - 2 * HOUR));
        bank.add(JAR, top_up("RECENT", now_unix() - 60));
        let mut h = Harness::start(bank).await;

        let first = h.next().await.unwrap();
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        assert_eq!(first.donation_id, "RECENT");
        h.assert_only_a_later_arrival_is_reported_next().await;
    }

    #[tokio::test]
    async fn non_positive_transactions_are_not_reported() {
        let bank = Bank::new(&[JAR]);
        let mut outgoing = top_up("OUT", now_unix() - 30);
        outgoing["amount"] = json!(-50_000);
        let mut zero = top_up("ZERO", now_unix() - 20);
        zero["amount"] = json!(0);
        bank.add(JAR, outgoing);
        bank.add(JAR, zero);
        bank.add(JAR, top_up("IN", now_unix() - 10));
        let mut h = Harness::start(bank).await;

        let only = h.next().await.unwrap();
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        assert_eq!(only.donation_id, "IN");
        h.assert_only_a_later_arrival_is_reported_next().await;
    }
}

mod live {
    use super::*;

    #[tokio::test]
    async fn new_top_up_is_reported_once() {
        let bank = Bank::new(&[JAR]);
        bank.add(JAR, top_up("OLD", now_unix() - 600));
        let mut h = Harness::start(bank).await;
        h.next().await.unwrap();
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        h.bank.add(JAR, top_up("NEW", now_unix()));
        h.poll_now().await;
        let live = h.next().await.unwrap();
        h.poll_now().await;

        assert_eq!(
            (live.donation_id.as_str(), live.origin),
            ("NEW", DonationOrigin::Live)
        );
        h.assert_only_a_later_arrival_is_reported_next().await;
    }
}

mod statement {
    use super::*;

    #[tokio::test]
    async fn requests_selected_jar() {
        let mut h = Harness::start(Bank::new(&[JAR])).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;
        h.poll_now().await;

        let calls = h.bank.statement_calls();

        assert!(
            !calls.is_empty() && calls.iter().all(|call| call.jar == JAR),
            "{calls:?}"
        );
    }

    #[tokio::test]
    async fn steady_polling_reads_jar_list_once() {
        let h = Harness::ticking(Bank::new(&[JAR])).await;

        h.wait_for_statement_calls(STEADY_POLLS).await;

        assert_eq!(h.bank.client_info_calls(), 1);
    }
}

mod backfill {
    use super::*;

    #[tokio::test]
    async fn full_page_reports_every_top_up_in_window() {
        let bank = Bank::new(&[JAR]);
        let newest = now_unix() - 5;
        let ids: BTreeSet<String> = (0..620).map(|index| format!("TX-{index:03}")).collect();
        for (index, id) in ids.iter().enumerate() {
            bank.add(JAR, top_up(id, newest - 5 * i64::try_from(index).unwrap()));
        }
        let mut h = Harness::start(bank).await;

        let mut reported = h.donations(500).await;
        h.wait_for("first page", |s| s.last_poll_at.is_some()).await;
        h.wake_poller().await;
        reported.extend(h.donations(120).await);

        let calls = h.bank.statement_calls();
        assert_eq!(
            reported
                .iter()
                .map(|d| d.donation_id.clone())
                .collect::<BTreeSet<_>>(),
            ids
        );
        assert!(reported.iter().all(|d| d.origin == DonationOrigin::History));
        assert!(calls[1].to < calls[0].to, "{calls:?}");
        assert_eq!(calls[1].from, calls[0].from, "{calls:?}");
    }
}

mod rejection {
    use super::*;

    #[tokio::test]
    async fn unreadable_top_ups_do_not_block_others() {
        let bank = Bank::new(&[JAR]);
        let mut foreign = top_up("RUB", now_unix() - 30);
        foreign["currencyCode"] = json!(643);
        let mut broken = top_up("BROKEN", now_unix() - 20);
        broken["amount"] = json!("100");
        let mut no_id = top_up("ignored", now_unix() - 15);
        no_id.as_object_mut().unwrap().remove("id");
        bank.add(JAR, foreign);
        bank.add(JAR, broken);
        bank.add(JAR, no_id);
        bank.add(JAR, top_up("GOOD", now_unix() - 10));
        let mut h = Harness::start(bank).await;

        let good = h.next().await.unwrap();
        let rejected = [h.next().await, h.next().await];
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;
        h.poll_now().await;

        assert_eq!(good.donation_id, "GOOD");
        assert!(
            rejected
                .iter()
                .all(|r| matches!(r, Err(PlatformError::MalformedResponse { .. }))),
            "{rejected:?}"
        );
        h.assert_only_a_later_arrival_is_reported_next().await;
    }
}

mod failure {
    use super::*;

    #[tokio::test]
    async fn server_error_reaches_stream_as_http_error() {
        let bank = Bank::new(&[JAR]);
        bank.fail_next(
            STATEMENT_PREFIX,
            ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE),
        );
        let mut h = Harness::start(bank).await;

        let failure = h.next().await;

        assert!(
            matches!(failure, Err(PlatformError::Http { status: 503, .. })),
            "{failure:?}"
        );
    }

    struct UserFixable {
        creds: Arc<MemoryCredentials>,
        reject_token: bool,
    }

    fn no_token() -> UserFixable {
        UserFixable {
            creds: Arc::default(),
            reject_token: false,
        }
    }

    fn no_jar() -> UserFixable {
        UserFixable {
            creds: creds_with(TOKEN, None),
            reject_token: false,
        }
    }

    fn jar_gone() -> UserFixable {
        UserFixable {
            creds: creds_with(TOKEN, Some(OTHER_JAR)),
            reject_token: false,
        }
    }

    fn token_rejected() -> UserFixable {
        UserFixable {
            creds: creds_with(TOKEN, Some(JAR)),
            reject_token: true,
        }
    }

    async fn harness(case: UserFixable) -> Harness {
        let bank = Bank::new(&[JAR]);
        if case.reject_token {
            bank.fail_next(
                CLIENT_INFO,
                ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN),
            );
        }
        Harness::with_creds(bank, case.creds).await
    }

    type Streamed = Result<forge_types::Donation, PlatformError>;

    #[rstest]
    #[case::no_token(no_token(), |r: &Streamed| matches!(r, Err(PlatformError::Auth { .. })))]
    #[case::no_jar(no_jar(), |r: &Streamed| matches!(r, Err(PlatformError::Auth { .. })))]
    #[case::jar_gone(jar_gone(), |r: &Streamed| matches!(r, Err(PlatformError::Auth { .. })))]
    #[case::token_rejected(
        token_rejected(),
        |r: &Streamed| matches!(r, Err(PlatformError::ReauthRequired { platform }) if platform == "monobank")
    )]
    #[tokio::test]
    async fn user_fixable_error_reaches_stream_as(
        #[case] case: UserFixable,
        #[case] expected: fn(&Streamed) -> bool,
    ) {
        let mut h = harness(case).await;

        let failure = h.next().await;

        assert!(expected(&failure), "{failure:?}");
    }

    #[rstest]
    #[case::no_token(no_token(), PollerPhase::AwaitingToken, PollFailure::MissingToken)]
    #[case::no_jar(no_jar(), PollerPhase::ActionRequired, PollFailure::JarNotSelected)]
    #[case::jar_gone(jar_gone(), PollerPhase::ActionRequired, PollFailure::JarMissing)]
    #[case::token_rejected(
        token_rejected(),
        PollerPhase::ActionRequired,
        PollFailure::TokenRejected
    )]
    #[tokio::test]
    async fn user_fixable_error_stops_polling(
        #[case] case: UserFixable,
        #[case] phase: PollerPhase,
        #[case] failure: PollFailure,
    ) {
        let mut h = harness(case).await;
        let _failure = h.next().await;

        let status = h.provider.poll_status();

        assert_eq!((status.phase, status.last_error), (phase, Some(failure)));
    }
}

mod rate_limit {
    use super::*;

    async fn statement_throttled() -> Harness {
        let bank = Bank::new(&[JAR]);
        bank.fail_next(
            STATEMENT_PREFIX,
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
                .insert_header("Retry-After", "90"),
        );
        Harness::start(bank).await
    }

    #[tokio::test]
    async fn statement_throttle_reaches_stream_as_rate_limited() {
        let mut h = statement_throttled().await;

        let failure = h.next().await;

        assert!(
            matches!(
                failure,
                Err(PlatformError::RateLimited { retry_after }) if retry_after == Duration::from_secs(90)
            ),
            "{failure:?}"
        );
    }

    #[tokio::test]
    async fn statement_throttle_cools_only_statement_limiter() {
        let mut h = statement_throttled().await;
        let _failure = h.next().await;

        assert_eq!(
            (
                h.limits.statement.throttles(),
                h.limits.client_info.throttles()
            ),
            (vec![Duration::from_secs(90)], vec![])
        );
    }

    #[tokio::test]
    async fn local_cooldown_waits_without_request() {
        let bank = Bank::new(&[JAR]);
        let server = wiremock::MockServer::start().await;
        support::mount(&server, &bank).await;
        let cooling_down = ScriptedLimiter::answering(RateLimitOutcome::Throttled {
            wait_for: Duration::from_secs(30),
        });
        let limits = MonobankRateLimits {
            client_info: ScriptedLimiter::open(),
            statement: cooling_down.clone(),
        };
        let provider = support::provider_on(&server.uri(), creds_with(TOKEN, Some(JAR)), limits);
        let mut stream = provider.donations();

        cooling_down.wait_for_acquires(1).await;
        assert!(provider.reconnect().await.is_ok());
        cooling_down.wait_for_acquires(2).await;
        let buffered =
            tokio::time::timeout(Duration::ZERO, tokio_stream::StreamExt::next(&mut stream))
                .await
                .is_ok();

        assert!(!buffered, "a local cooldown surfaced as a stream item");
        assert!(bank.statement_calls().is_empty());
        assert_eq!(provider.poll_status().last_error, None);
    }
}

mod jar {
    use super::*;

    #[tokio::test]
    async fn selecting_jar_resumes_stopped_poller() {
        let bank = Bank::new(&[JAR]);
        bank.add(JAR, top_up("D-1", now_unix() - 10));
        let mut h = Harness::with_creds(bank, creds_with(TOKEN, None)).await;
        let _missing_jar = h.next().await;

        h.provider.select_jar(jar_id(JAR)).await.unwrap();
        let donation = h.next().await.unwrap();

        assert_eq!(donation.donation_id, "D-1");
    }

    #[tokio::test]
    async fn switching_jar_takes_fresh_baseline() {
        let bank = Bank::new(&[JAR, OTHER_JAR]);
        bank.add(JAR, top_up("FIRST-JAR", now_unix() - 10));
        bank.add(OTHER_JAR, top_up("SECOND-JAR", now_unix() - 10));
        let mut h = Harness::start(bank).await;
        h.next().await.unwrap();
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        h.provider.select_jar(jar_id(OTHER_JAR)).await.unwrap();
        let other = h.next().await.unwrap();

        assert_eq!(
            (other.donation_id.as_str(), other.origin),
            ("SECOND-JAR", DonationOrigin::History)
        );
    }
}

mod lifecycle {
    use super::*;

    #[tokio::test]
    async fn resume_after_pause_reports_only_new_top_ups() {
        let bank = Bank::new(&[JAR]);
        bank.add(JAR, top_up("SEEN", now_unix() - 10));
        let mut h = Harness::start(bank).await;
        h.next().await.unwrap();
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        assert!(h.provider.disconnect().await.is_ok());
        h.wait_for("paused", |s| s.phase == PollerPhase::Paused)
            .await;
        h.bank.add(JAR, top_up("NEW", now_unix()));
        assert!(h.provider.reconnect().await.is_ok());
        let next = h.next().await.unwrap();

        assert_eq!(
            (next.donation_id.as_str(), next.origin),
            ("NEW", DonationOrigin::Live)
        );
    }

    #[rstest]
    #[case::pause_then_reconnect(true)]
    #[case::reconnect_only(false)]
    #[tokio::test]
    async fn stalled_statement_call_is_abandoned(#[case] pause_first: bool) {
        let bank = Bank::new(&[JAR]);
        let mut h = Harness::start(bank).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;
        let calls = h.bank.statement_calls().len();
        h.bank.fail_next(
            STATEMENT_PREFIX,
            ResponseTemplate::new(reqwest::StatusCode::OK).set_delay(support::WAIT * 10),
        );
        h.bank.add(JAR, top_up("NEW", now_unix()));

        h.wake_poller().await;
        h.wait_for_statement_calls(calls + 1).await;
        if pause_first {
            assert!(h.provider.disconnect().await.is_ok());
            h.wait_for("paused", |s| s.phase == PollerPhase::Paused)
                .await;
        }
        assert!(h.provider.reconnect().await.is_ok());
        let next = h.next().await.unwrap();

        assert_eq!(
            (next.donation_id.as_str(), next.origin),
            ("NEW", DonationOrigin::Live)
        );
    }
}

mod token {
    use super::*;

    #[tokio::test]
    async fn removing_token_moves_poller_to_awaiting_token() {
        let mut h = Harness::start(Bank::new(&[JAR])).await;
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

mod status {
    use super::*;

    #[tokio::test]
    async fn subject_is_selected_jar_once_polling() {
        let h = Harness::start(Bank::new(&[JAR])).await;
        h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
            .await;

        let jar = h.provider.poll_status().subject.unwrap();

        assert_eq!(
            (jar.id.as_str(), jar.currency.map(|c| c.as_str().to_owned())),
            (JAR, Some("UAH".to_owned()))
        );
    }
}
