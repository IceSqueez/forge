use std::ffi::OsString;
use std::sync::Arc;
use std::time::Duration;

use forge_donatello::{DONATELLO_CREDENTIAL_ID, DonatelloConfig, DonatelloProvider};
use forge_emulator::fakes::donatello::{
    DonatesFault, FakeDonatello, FakeDonatelloConfig, FakeDonation, PROFILE_INCOMPLETE_MESSAGE,
    UNAUTHORIZED_MESSAGE,
};
use forge_emulator::harness::scenario::DonatelloGift;
use forge_emulator::vocabulary::FAKE_DONATELLO_TOKEN;
use forge_platform_core::{DonationProvider, DonationStream, PlatformEndpoints, PlatformError};
use forge_storage::{CredentialId, CredentialsRepo};
use forge_types::{Donation, DonationOrigin};
use futures_util::StreamExt;
use rstest::rstest;
use serde_json::{Value, json};

use crate::support;
use support::http_status;

use forge_storage::test_support::MemoryCredentials;

const WAIT: Duration = Duration::from_secs(30);

fn donation(index: usize) -> FakeDonation {
    FakeDonation::new(
        &format!("DN-{index:03}"),
        &format!("viewer {index}"),
        "50",
        &format!("2026-10-03 {:02}:{:02}:00", 10 + index / 60, index % 60),
    )
}

async fn fake_with(config: FakeDonatelloConfig) -> FakeDonatello {
    FakeDonatello::start(config).await.unwrap()
}

async fn get(fake: &FakeDonatello, path: &str, token: Option<&str>) -> reqwest::Response {
    let mut request = reqwest::Client::new().get(format!("{}{path}", fake.base_url()));
    if let Some(token) = token {
        request = request.header("X-Token", token);
    }
    request.send().await.unwrap()
}

async fn page(fake: &FakeDonatello, page: u64, size: u64) -> Value {
    get(
        fake,
        &format!("/donates?page={page}&size={size}"),
        Some(FAKE_DONATELLO_TOKEN),
    )
    .await
    .json()
    .await
    .unwrap()
}

fn ids(page: &Value) -> Vec<String> {
    page["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["pubId"].as_str().unwrap().to_owned())
        .collect()
}

fn nudge_poll(provider: &DonatelloProvider) {
    const ANY_OTHER_CADENCE: Duration = Duration::from_secs(11);
    provider.set_poll_interval(ANY_OTHER_CADENCE);
}

const DONATES: &str = "/donates?page=0&size=20";

async fn fake_listing(count: usize) -> FakeDonatello {
    fake_with(FakeDonatelloConfig {
        donations: (0..count).map(donation).collect(),
        ..FakeDonatelloConfig::default()
    })
    .await
}

fn endpoints_addressing(fake: &FakeDonatello) -> PlatformEndpoints {
    let (variable, value) = fake.endpoint_override();
    PlatformEndpoints::resolve(&forge_emulator::endpoint_surfaces(), move |name| {
        (name == variable).then(|| OsString::from(&value))
    })
    .unwrap()
}

async fn provider_against(fake: &FakeDonatello) -> (DonatelloProvider, DonationStream) {
    let creds = Arc::new(MemoryCredentials::default());
    creds
        .store(
            &CredentialId::new(DONATELLO_CREDENTIAL_ID),
            &json!({ "token": FAKE_DONATELLO_TOKEN }).to_string(),
        )
        .await
        .unwrap();
    let config = DonatelloConfig::new(&endpoints_addressing(fake));
    let gateway =
        forge_donatello::donatello_gateway(&config, forge_donatello::default_rate_limiter())
            .unwrap();
    let provider = DonatelloProvider::new(
        config,
        creds,
        gateway,
        Arc::new(forge_events::test_support::NullPublisher),
    );
    let stream = provider.donations();
    (provider, stream)
}

async fn next(stream: &mut DonationStream) -> Result<Donation, PlatformError> {
    tokio::time::timeout(WAIT, stream.next())
        .await
        .expect("no donation in time")
        .expect("stream ended")
}

mod me {
    use super::*;

    #[tokio::test]
    async fn answers_configured_account() {
        let fake = fake_with(FakeDonatelloConfig::default()).await;

        let response = get(&fake, "/me", Some(FAKE_DONATELLO_TOKEN)).await;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();

        assert_eq!(
            (status, &body["nickname"]),
            (
                http_status::OK,
                &json!(FakeDonatelloConfig::default().nickname)
            )
        );
    }

    #[tokio::test]
    async fn answers_not_found_for_incomplete_profile() {
        let fake = fake_with(FakeDonatelloConfig {
            profile_complete: false,
            ..FakeDonatelloConfig::default()
        })
        .await;

        let response = get(&fake, "/me", Some(FAKE_DONATELLO_TOKEN)).await;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();

        assert_eq!(
            (status, body["message"].as_str()),
            (http_status::NOT_FOUND, Some(PROFILE_INCOMPLETE_MESSAGE))
        );
    }
}

mod auth {
    use super::*;

    #[rstest]
    #[case::missing_on_me("/me", None)]
    #[case::wrong_on_me("/me", Some("other-token"))]
    #[case::wrong_on_donates(DONATES, Some("other-token"))]
    #[tokio::test]
    async fn refuses_token_with_documented_body(#[case] path: &str, #[case] token: Option<&str>) {
        let fake = fake_with(FakeDonatelloConfig::default()).await;

        let response = get(&fake, path, token).await;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();

        assert_eq!(
            (status, body),
            (
                http_status::UNAUTHORIZED,
                json!({ "success": false, "message": UNAUTHORIZED_MESSAGE })
            )
        );
    }
}

mod donates {
    use super::*;

    #[tokio::test]
    async fn first_page_carries_list_metadata() {
        let fake = fake_listing(45).await;

        let first = page(&fake, 0, 20).await;

        assert_eq!(
            [
                &first["pages"],
                &first["total"],
                &first["first"],
                &first["last"]
            ],
            [&json!(3), &json!(45), &json!(true), &json!(false)]
        );
    }

    #[tokio::test]
    async fn last_page_carries_remainder() {
        let fake = fake_listing(45).await;

        let last = page(&fake, 2, 20).await;

        assert_eq!(
            [&last["first"], &last["last"], &json!(ids(&last).len())],
            [&json!(false), &json!(true), &json!(5)]
        );
    }

    #[tokio::test]
    async fn lists_newest_first() {
        let fake = fake_listing(45).await;

        let listed = ids(&page(&fake, 0, 20).await);

        assert_eq!(listed.first().map(String::as_str), Some("DN-044"));
    }

    #[tokio::test]
    async fn includes_injected_donation_on_next_read() {
        let fake = fake_with(FakeDonatelloConfig::default()).await;
        assert_eq!(page(&fake, 0, 20).await["total"], 0);

        fake.donate(donation(7).with_message("hello"));

        assert_eq!(page(&fake, 0, 20).await["content"][0]["message"], "hello");
    }

    #[tokio::test]
    async fn refuses_non_numeric_paging() {
        let fake = fake_with(FakeDonatelloConfig::default()).await;

        let response = get(&fake, "/donates?page=x&size=20", Some(FAKE_DONATELLO_TOKEN)).await;

        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn records_non_numeric_paging() {
        let fake = fake_with(FakeDonatelloConfig::default()).await;

        get(&fake, "/donates?page=x&size=20", Some(FAKE_DONATELLO_TOKEN)).await;

        assert_eq!(
            fake.requests()
                .iter()
                .map(|r| (r.page, r.size, r.status))
                .collect::<Vec<_>>(),
            [(None, Some(20), http_status::BAD_REQUEST)]
        );
    }
}

mod faults {
    use super::*;

    async fn faulted(fault: DonatesFault) -> (FakeDonatello, reqwest::Response) {
        let fake = fake_with(FakeDonatelloConfig::default()).await;
        fake.fail_next_donates(fault);
        let response = get(&fake, DONATES, Some(FAKE_DONATELLO_TOKEN)).await;
        (fake, response)
    }

    #[tokio::test]
    async fn rate_limit_answers_429_with_retry_after() {
        let (_fake, limited) = faulted(DonatesFault::TooManyRequests {
            retry_after_secs: Some(9),
        })
        .await;

        assert_eq!(
            (
                limited.status(),
                limited
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
            ),
            (reqwest::StatusCode::TOO_MANY_REQUESTS, Some("9"))
        );
    }

    #[tokio::test]
    async fn server_error_answers_its_status() {
        let (_fake, failing) = faulted(DonatesFault::ServerError {
            status: http_status::SERVICE_UNAVAILABLE,
        })
        .await;

        assert_eq!(failing.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn malformed_answers_unparseable_body() {
        let (_fake, malformed) = faulted(DonatesFault::MalformedJson).await;

        assert!(serde_json::from_slice::<Value>(&malformed.bytes().await.unwrap()).is_err());
    }

    #[tokio::test]
    async fn queue_answers_one_request_per_fault() {
        let fake = fake_with(FakeDonatelloConfig::default()).await;
        fake.fail_next_donates(DonatesFault::TooManyRequests {
            retry_after_secs: Some(9),
        });
        fake.fail_next_donates(DonatesFault::ServerError {
            status: http_status::SERVICE_UNAVAILABLE,
        });

        let mut statuses = Vec::new();
        for _ in 0..3 {
            statuses.push(
                get(&fake, DONATES, Some(FAKE_DONATELLO_TOKEN))
                    .await
                    .status(),
            );
        }

        assert_eq!(
            statuses,
            [
                reqwest::StatusCode::TOO_MANY_REQUESTS,
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                reqwest::StatusCode::OK
            ]
        );
    }
}

mod config {
    use super::*;

    #[tokio::test]
    async fn refuses_blank_token() {
        let started = FakeDonatello::start(FakeDonatelloConfig {
            token: " ".to_owned(),
            ..FakeDonatelloConfig::default()
        })
        .await;

        assert!(started.is_err());
    }
}

mod endpoint_override {
    use super::*;

    #[tokio::test]
    async fn points_provider_at_fake() {
        let fake = fake_with(FakeDonatelloConfig::default()).await;

        let config = DonatelloConfig::new(&endpoints_addressing(&fake));

        assert_eq!(config.base_url, fake.base_url());
    }
}

mod real_provider {
    use super::*;

    async fn provider_with_backlog() -> (FakeDonatello, DonatelloProvider, DonationStream) {
        let fake = fake_with(FakeDonatelloConfig {
            donations: vec![donation(0)],
            ..FakeDonatelloConfig::default()
        })
        .await;
        let (provider, stream) = provider_against(&fake).await;
        (fake, provider, stream)
    }

    #[tokio::test]
    async fn reads_backlog_as_history() {
        let (_fake, _provider, mut stream) = provider_with_backlog().await;

        let history = next(&mut stream).await.unwrap();

        assert_eq!(
            (history.donation_id.as_str(), history.origin),
            ("DN-000", DonationOrigin::History)
        );
    }

    #[tokio::test]
    async fn reads_new_donation_as_live() {
        let (fake, provider, mut stream) = provider_with_backlog().await;
        next(&mut stream).await.unwrap();

        fake.donate(donation(1).with_message("gl hf"));
        nudge_poll(&provider);
        let live = next(&mut stream).await.unwrap();

        assert_eq!(
            (
                live.donation_id.as_str(),
                live.origin,
                live.message.as_deref()
            ),
            ("DN-001", DonationOrigin::Live, Some("gl hf"))
        );
    }

    #[tokio::test]
    async fn surfaces_rate_limit() {
        let fake = fake_with(FakeDonatelloConfig::default()).await;
        fake.fail_next_donates(DonatesFault::TooManyRequests {
            retry_after_secs: Some(4),
        });

        let (_provider, mut stream) = provider_against(&fake).await;
        let failure = next(&mut stream).await;

        assert!(
            matches!(
                failure,
                Err(PlatformError::RateLimited { retry_after })
                    if retry_after == std::time::Duration::from_secs(4)
            ),
            "{failure:?}"
        );
    }

    #[rstest]
    #[case::summer(time::macros::datetime!(2026-07-01 12:00:00 UTC))]
    #[case::winter(time::macros::datetime!(2026-12-01 12:00:00 UTC))]
    #[tokio::test]
    async fn keeps_scenario_gift_instant(#[case] now: time::OffsetDateTime) {
        let gift = DonatelloGift {
            id: "gift".to_owned(),
            donor: None,
            amount: "10".to_owned(),
            message: None,
            minutes_ago: 90,
        };
        let fake = fake_with(FakeDonatelloConfig {
            donations: vec![gift.to_fake(now).unwrap()],
            ..FakeDonatelloConfig::default()
        })
        .await;
        let (_provider, mut stream) = provider_against(&fake).await;

        let read = next(&mut stream).await.unwrap();

        assert_eq!(
            read.occurred_at.unix_timestamp(),
            (now - time::Duration::minutes(90)).unix_timestamp()
        );
    }
}
