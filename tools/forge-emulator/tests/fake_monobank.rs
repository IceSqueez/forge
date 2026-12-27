use std::ffi::OsString;
use std::sync::Arc;
use std::time::Duration;

use forge_emulator::fakes::monobank::{
    FakeJar, FakeMonobank, FakeMonobankConfig, FakeTransaction, MAX_STATEMENT_ITEMS,
    MAX_STATEMENT_WINDOW_SECS, MonobankEndpoint, TOO_MANY_REQUESTS_MESSAGE, UNKNOWN_TOKEN_MESSAGE,
};
use forge_emulator::vocabulary::FAKE_MONOBANK_TOKEN;
use forge_monobank::{JarId, MonobankConfig, MonobankProvider, MonobankRateLimits};
use forge_net::TokenBucketRateLimiter;
use forge_platform_core::{
    BuiltinControl, DonationProvider, DonationStream, PlatformEndpoints, PlatformError,
};
use forge_types::{Donation, DonationOrigin, Donor};
use futures_util::{FutureExt, StreamExt};
use rstest::rstest;
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::support;
use support::http_status;

use forge_storage::test_support::MemoryCredentials;

const WAIT: Duration = Duration::from_secs(30);
const JAR: &str = "fakeJar001";
const OTHER_JAR: &str = "fakeJar002";
const T0: i64 = 1_790_000_000;

fn jars() -> Vec<FakeJar> {
    vec![
        FakeJar::new(JAR, "На стрім").with_goal(1_000_000),
        FakeJar::new(OTHER_JAR, "Інша банка"),
    ]
}

fn unlimited() -> FakeMonobankConfig {
    FakeMonobankConfig {
        jars: jars(),
        call_window: Duration::ZERO,
        ..FakeMonobankConfig::default()
    }
}

fn top_up(index: i64) -> (String, FakeTransaction) {
    (
        JAR.to_owned(),
        FakeTransaction::top_up(&format!("TX-{index:04}"), T0 + index, 100, "Олена"),
    )
}

async fn fake_with(config: FakeMonobankConfig) -> FakeMonobank {
    FakeMonobank::start(config).await.unwrap()
}

async fn get(fake: &FakeMonobank, path: &str, token: Option<&str>) -> reqwest::Response {
    let mut request = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(format!("{}{path}", fake.base_url()));
    if let Some(token) = token {
        request = request.header("X-Token", token);
    }
    request.send().await.unwrap()
}

async fn statement(fake: &FakeMonobank, jar: &str, from: i64, to: i64) -> (u16, Value) {
    let response = get(
        fake,
        &format!("/personal/statement/{jar}/{from}/{to}"),
        Some(FAKE_MONOBANK_TOKEN),
    )
    .await;
    let status = response.status().as_u16();
    (status, response.json().await.unwrap())
}

fn ids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

const CLIENT_INFO: &str = "/personal/client-info";

fn statement_path() -> String {
    format!("/personal/statement/{JAR}/{T0}/{}", T0 + 60)
}

async fn fake_listing(count: i64) -> FakeMonobank {
    fake_with(FakeMonobankConfig {
        transactions: (0..count).map(top_up).collect(),
        ..unlimited()
    })
    .await
}

async fn rate_limited() -> FakeMonobank {
    fake_with(FakeMonobankConfig {
        jars: jars(),
        ..FakeMonobankConfig::default()
    })
    .await
}

fn endpoints_addressing(fake: &FakeMonobank) -> PlatformEndpoints {
    let (variable, value) = fake.endpoint_override();
    PlatformEndpoints::resolve(&forge_emulator::endpoint_surfaces(), move |name| {
        (name == variable).then(|| OsString::from(&value))
    })
    .unwrap()
}

fn generous_limits() -> MonobankRateLimits {
    let bucket = || Arc::new(TokenBucketRateLimiter::new(100, Duration::from_secs(1)));
    MonobankRateLimits {
        client_info: bucket(),
        statement: bucket(),
    }
}

fn provider_against(fake: &FakeMonobank, limits: MonobankRateLimits) -> MonobankProvider {
    let config = MonobankConfig::new(&endpoints_addressing(fake));
    let gateways = forge_monobank::monobank_gateways(&config, limits).unwrap();
    MonobankProvider::new(
        config,
        Arc::new(MemoryCredentials::default()),
        gateways,
        Arc::new(forge_events::test_support::NullPublisher),
    )
}

async fn next(stream: &mut DonationStream) -> Result<Donation, PlatformError> {
    tokio::time::timeout(WAIT, stream.next())
        .await
        .expect("no donation in time")
        .expect("stream ended")
}

fn now_unix() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

mod client_info {
    use super::*;

    #[tokio::test]
    async fn lists_configured_jars() {
        let fake = fake_with(unlimited()).await;

        let response = get(&fake, CLIENT_INFO, Some(FAKE_MONOBANK_TOKEN)).await;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();

        assert_eq!(
            (status, &body["jars"][0]),
            (
                http_status::OK,
                &json!({
                    "id": JAR,
                    "sendId": format!("jar/{JAR}"),
                    "title": "На стрім",
                    "description": "",
                    "currencyCode": 980,
                    "balance": 0,
                    "goal": 1_000_000,
                })
            )
        );
    }
}

mod auth {
    use super::*;

    #[rstest]
    #[case::missing_on_client_info(CLIENT_INFO.to_owned(), None)]
    #[case::wrong_on_client_info(CLIENT_INFO.to_owned(), Some("other-token"))]
    #[case::wrong_on_statement(statement_path(), Some("other-token"))]
    #[tokio::test]
    async fn refuses_token_with_forbidden(#[case] path: String, #[case] token: Option<&str>) {
        let fake = fake_with(unlimited()).await;

        let response = get(&fake, &path, token).await;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();

        assert_eq!(
            (status, body),
            (
                http_status::FORBIDDEN,
                json!({ "errorDescription": UNKNOWN_TOKEN_MESSAGE })
            )
        );
    }
}

mod statement {
    use super::*;

    #[tokio::test]
    async fn lists_newest_first() {
        let fake = fake_listing(4).await;

        let (status, items) = statement(&fake, JAR, T0, T0 + 10).await;

        assert_eq!(
            (status, ids(&items)),
            (
                http_status::OK,
                vec![
                    "TX-0003".to_owned(),
                    "TX-0002".to_owned(),
                    "TX-0001".to_owned(),
                    "TX-0000".to_owned()
                ]
            )
        );
    }

    #[rstest]
    #[case::from(T0 + 2, T0 + 2)]
    #[case::to(T0 + 5, T0 + 5)]
    #[tokio::test]
    async fn includes_bound(#[case] from: i64, #[case] to: i64) {
        let fake = fake_listing(10).await;

        let (_, items) = statement(&fake, JAR, from, to).await;

        assert_eq!(ids(&items), [format!("TX-{:04}", from - T0)]);
    }

    #[tokio::test]
    async fn caps_at_page_limit_keeping_newest() {
        let total = i64::try_from(MAX_STATEMENT_ITEMS).unwrap() + 20;
        let fake = fake_listing(total).await;

        let (_, items) = statement(&fake, JAR, T0, T0 + total).await;

        let listed = ids(&items);
        assert_eq!(
            (listed.len(), listed.last().map(String::as_str)),
            (MAX_STATEMENT_ITEMS, Some("TX-0020"))
        );
    }

    #[tokio::test]
    async fn lists_only_requested_jar() {
        let mut transactions: Vec<_> = (0..3).map(top_up).collect();
        transactions.push((
            OTHER_JAR.to_owned(),
            FakeTransaction::top_up("ELSEWHERE", T0 + 1, 100, "Петро"),
        ));
        let fake = fake_with(FakeMonobankConfig {
            transactions,
            ..unlimited()
        })
        .await;

        let (_, items) = statement(&fake, OTHER_JAR, T0, T0 + 10).await;

        assert_eq!(ids(&items), ["ELSEWHERE"]);
    }

    #[tokio::test]
    async fn keeps_ids_across_reads() {
        let fake = fake_listing(5).await;

        let first = ids(&statement(&fake, JAR, T0, T0 + 10).await.1);
        let second = ids(&statement(&fake, JAR, T0, T0 + 10).await.1);

        assert_eq!(first, second);
    }

    #[rstest]
    #[case::unknown_jar("missing", T0, T0 + 60)]
    #[case::reversed_window(JAR, T0 + 60, T0)]
    #[case::window_over_max(JAR, T0, T0 + MAX_STATEMENT_WINDOW_SECS + 1)]
    #[tokio::test]
    async fn refuses(#[case] jar: &str, #[case] from: i64, #[case] to: i64) {
        let fake = fake_with(unlimited()).await;

        let (status, body) = statement(&fake, jar, from, to).await;

        assert!(
            status == http_status::BAD_REQUEST && body["errorDescription"].is_string(),
            "{status} {body}"
        );
    }

    #[tokio::test]
    async fn serves_longest_allowed_window() {
        let fake = fake_with(unlimited()).await;

        let (status, _) = statement(&fake, JAR, T0, T0 + MAX_STATEMENT_WINDOW_SECS).await;

        assert_eq!(status, http_status::OK);
    }

    #[rstest]
    #[case::with_comment(0, "comment", Some(json!("дякую")))]
    #[case::without_comment(1, "comment", None)]
    #[case::outgoing(2, "amount", Some(json!(-500)))]
    #[case::foreign_currency(3, "currencyCode", Some(json!(643)))]
    #[tokio::test]
    async fn serves_variant(
        #[case] index: usize,
        #[case] field: &str,
        #[case] expected: Option<Value>,
    ) {
        let fake = fake_with(FakeMonobankConfig {
            transactions: vec![
                (
                    JAR.to_owned(),
                    FakeTransaction::top_up("WITH", T0 + 3, 100, "Олена").with_comment("дякую"),
                ),
                (
                    JAR.to_owned(),
                    FakeTransaction::top_up("WITHOUT", T0 + 2, 100, "Олена"),
                ),
                (
                    JAR.to_owned(),
                    FakeTransaction::outgoing("OUT", T0 + 1, 500),
                ),
                (
                    JAR.to_owned(),
                    FakeTransaction::top_up("RUB", T0, 100, "Іван").with_currency(643),
                ),
            ],
            ..unlimited()
        })
        .await;

        let (_, items) = statement(&fake, JAR, T0, T0 + 10).await;

        assert_eq!(
            items[index].get(field).cloned(),
            expected,
            "{}",
            items[index]
        );
    }
}

mod rate_limit {
    use super::*;

    #[rstest]
    #[case::client_info(CLIENT_INFO.to_owned())]
    #[case::statement(statement_path())]
    #[tokio::test]
    async fn refuses_repeat_call_within_window(#[case] path: String) {
        let fake = rate_limited().await;
        get(&fake, &path, Some(FAKE_MONOBANK_TOKEN)).await;

        let again = get(&fake, &path, Some(FAKE_MONOBANK_TOKEN)).await;

        let status = again.status().as_u16();
        let body: Value = again.json().await.unwrap();
        assert_eq!(
            (status, body),
            (
                http_status::TOO_MANY_REQUESTS,
                json!({ "errorDescription": TOO_MANY_REQUESTS_MESSAGE })
            )
        );
    }

    #[tokio::test]
    async fn keeps_separate_window_per_endpoint() {
        let fake = rate_limited().await;
        get(&fake, CLIENT_INFO, Some(FAKE_MONOBANK_TOKEN)).await;

        let other_endpoint = get(&fake, &statement_path(), Some(FAKE_MONOBANK_TOKEN)).await;

        assert_eq!(other_endpoint.status().as_u16(), http_status::OK);
    }

    #[tokio::test]
    async fn answers_again_after_window() {
        const SHORT_WINDOW: Duration = Duration::from_millis(50);
        let fake = fake_with(FakeMonobankConfig {
            jars: jars(),
            call_window: SHORT_WINDOW,
            ..FakeMonobankConfig::default()
        })
        .await;
        let first = get(&fake, CLIENT_INFO, Some(FAKE_MONOBANK_TOKEN)).await;

        tokio::time::sleep(SHORT_WINDOW).await;
        let later = get(&fake, CLIENT_INFO, Some(FAKE_MONOBANK_TOKEN)).await;

        assert_eq!(
            (first.status().as_u16(), later.status().as_u16()),
            (http_status::OK, http_status::OK)
        );
    }

    #[tokio::test]
    async fn real_provider_connects_within_call_limit() {
        let fake = rate_limited().await;
        let provider = provider_against(&fake, MonobankRateLimits::official());

        let jars = provider.verify_token(FAKE_MONOBANK_TOKEN).await.unwrap();
        provider
            .save_token(FAKE_MONOBANK_TOKEN, JarId::parse(JAR).unwrap())
            .await
            .unwrap();
        let mut stream = provider.donations();
        fake.wait_for("first statement", WAIT, |requests| {
            requests
                .iter()
                .any(|r| r.endpoint == Some(MonobankEndpoint::Statement))
                .then_some(())
        })
        .await
        .unwrap();

        assert_eq!(jars.len(), 2);
        assert!(
            fake.requests().iter().all(|r| r.status == http_status::OK),
            "{:?}",
            fake.requests()
        );
        assert!(stream.next().now_or_never().is_none());
    }
}

mod redirect {
    use super::*;

    #[tokio::test]
    async fn points_calls_at_foreign_origin() {
        let fake = fake_with(unlimited()).await;
        fake.redirect_all_to(Some("http://203.0.113.7"));

        let response = get(&fake, CLIENT_INFO, Some(FAKE_MONOBANK_TOKEN)).await;

        assert_eq!(
            (
                response.status().as_u16(),
                response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
            ),
            (
                http_status::FOUND,
                Some("http://203.0.113.7/personal/client-info")
            )
        );
    }
}

mod config {
    use super::*;

    #[rstest]
    #[case::blank_token(FakeMonobankConfig {
        token: " ".to_owned(),
        ..unlimited()
    })]
    #[case::transaction_for_unknown_jar(FakeMonobankConfig {
        transactions: vec![(
            "unknown".to_owned(),
            FakeTransaction::top_up("TX", T0, 1, "x"),
        )],
        ..unlimited()
    })]
    #[tokio::test]
    async fn refuses(#[case] config: FakeMonobankConfig) {
        assert!(FakeMonobank::start(config).await.is_err());
    }
}

mod endpoint_override {
    use super::*;

    #[tokio::test]
    async fn points_provider_at_fake() {
        let fake = fake_with(unlimited()).await;

        let config = MonobankConfig::new(&endpoints_addressing(&fake));

        assert_eq!(config.base_url, fake.base_url());
    }
}

mod real_provider {
    use super::*;

    async fn provider_with_backlog() -> (FakeMonobank, MonobankProvider, DonationStream) {
        let fake = fake_with(FakeMonobankConfig {
            jars: jars(),
            transactions: vec![(
                JAR.to_owned(),
                FakeTransaction::top_up("HIST", now_unix() - 600, 5_000, "Олена"),
            )],
            call_window: Duration::ZERO,
            ..FakeMonobankConfig::default()
        })
        .await;
        let provider = provider_against(&fake, generous_limits());
        provider
            .save_token(FAKE_MONOBANK_TOKEN, JarId::parse(JAR).unwrap())
            .await
            .unwrap();
        let stream = provider.donations();
        (fake, provider, stream)
    }

    #[tokio::test]
    async fn reads_backlog_as_history() {
        let (_fake, _provider, mut stream) = provider_with_backlog().await;

        let history = next(&mut stream).await.unwrap();

        assert_eq!(
            (history.donation_id.as_str(), history.origin),
            ("HIST", DonationOrigin::History)
        );
    }

    #[tokio::test]
    async fn reads_new_top_up_as_live() {
        let (fake, provider, mut stream) = provider_with_backlog().await;
        next(&mut stream).await.unwrap();

        fake.top_up(
            JAR,
            FakeTransaction::top_up("LIVE", now_unix(), 2_550, "Петро").with_comment("gl hf"),
        );
        assert!(provider.reconnect().await.is_ok());
        let live = next(&mut stream).await.unwrap();

        assert_eq!(
            (
                live.donation_id.as_str(),
                live.origin,
                live.donor.clone(),
                live.message.as_deref(),
                live.amount.micros(),
            ),
            (
                "LIVE",
                DonationOrigin::Live,
                Donor::Named("Петро".to_owned()),
                Some("gl hf"),
                25_500_000,
            )
        );
    }
}
