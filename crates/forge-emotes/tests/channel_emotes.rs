#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::ffi::OsString;
use std::time::Duration;

use forge_emotes::endpoint_surfaces::ENDPOINT_SURFACES;
use forge_emotes::{ChannelEmotes, EmoteRefreshCadence};
use forge_platform_core::PlatformEndpoints;
use rstest::rstest;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BROADCASTER: &str = "12826";
const HANG_GUARD: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(5);
const SHORT_WAIT: Duration = Duration::from_millis(10);
const LONG_WAIT: Duration = Duration::from_secs(3_600);
const FIRST_ANSWER: u8 = 1;
const LATER_ANSWERS: u8 = 2;
const USUAL_ANSWER: u8 = 3;

const SEVEN_TV_CHANNEL: &str = "/users/twitch/12826";
const SEVEN_TV_GLOBAL: &str = "/emote-sets/global";
const BETTER_TTV_CHANNEL: &str = "/cached/users/twitch/12826";
const BETTER_TTV_GLOBAL: &str = "/cached/emotes/global";
const FRANKER_FACE_Z_CHANNEL: &str = "/room/id/12826";
const FRANKER_FACE_Z_GLOBAL: &str = "/set/global";

fn seven_tv_set(code: &str) -> Value {
    json!({
        "id": "62cdd34e72a832540de95857",
        "name": "Set",
        "emotes": [{
            "id": "60ae958e229664e8667aea38",
            "name": code,
            "data": {
                "id": "60ae958e229664e8667aea38",
                "name": code,
                "host": {
                    "url": "//cdn.7tv.app/emote/60ae958e229664e8667aea38",
                    "files": [{ "name": "1x.webp" }, { "name": "2x.webp" }],
                },
            },
        }],
    })
}

fn seven_tv_user(code: &str) -> Value {
    json!({ "id": "01FCJ7QDJ80006EHDKGM5M9T6V", "platform": "TWITCH", "emote_set": seven_tv_set(code) })
}

fn better_ttv_list(code: &str) -> Value {
    json!([{ "id": "54fa925e01e468494b85b54d", "code": code, "imageType": "png", "animated": false }])
}

fn better_ttv_user(code: &str) -> Value {
    json!({ "id": "5f1b2d3c4a5e6f7a8b9c0d1e", "bots": [], "channelEmotes": better_ttv_list(code), "sharedEmotes": [] })
}

fn franker_face_z_set(code: &str) -> Value {
    json!({ "id": 3, "emoticons": [{ "id": 25927, "name": code, "urls": { "2": "https://cdn.frankerfacez.com/emote/25927/2" } }] })
}

fn franker_face_z_global(code: &str) -> Value {
    json!({ "default_sets": [3], "sets": { "3": franker_face_z_set(code) } })
}

fn franker_face_z_room(code: &str) -> Value {
    json!({ "room": { "_id": 1, "twitch_id": 12826, "set": 3 }, "sets": { "3": franker_face_z_set(code) } })
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn instead(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .with_priority(LATER_ANSWERS)
        .mount(server)
        .await;
}

async fn usual(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .with_priority(USUAL_ANSWER)
        .mount(server)
        .await;
}

async fn first(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .up_to_n_times(1)
        .with_priority(FIRST_ANSWER)
        .mount(server)
        .await;
}

async fn every_layer_answers(server: &MockServer) {
    usual(server, SEVEN_TV_CHANNEL, ok(seven_tv_user("SevenChannel"))).await;
    usual(server, SEVEN_TV_GLOBAL, ok(seven_tv_set("SevenGlobal"))).await;
    usual(
        server,
        BETTER_TTV_CHANNEL,
        ok(better_ttv_user("BetterChannel")),
    )
    .await;
    usual(
        server,
        BETTER_TTV_GLOBAL,
        ok(better_ttv_list("BetterGlobal")),
    )
    .await;
    usual(
        server,
        FRANKER_FACE_Z_CHANNEL,
        ok(franker_face_z_room("FrankerChannel")),
    )
    .await;
    usual(
        server,
        FRANKER_FACE_Z_GLOBAL,
        ok(franker_face_z_global("FrankerGlobal")),
    )
    .await;
}

fn emotes_on(server: &MockServer) -> ChannelEmotes {
    emotes_with_cadence(server, EmoteRefreshCadence::default())
}

fn emotes_with_cadence(server: &MockServer, cadence: EmoteRefreshCadence) -> ChannelEmotes {
    let uri = server.uri();
    let endpoints =
        PlatformEndpoints::resolve(ENDPOINT_SURFACES, |_| Some(OsString::from(uri.clone())))
            .unwrap();
    ChannelEmotes::new(&endpoints, cadence).unwrap()
}

fn has(emotes: &ChannelEmotes, code: &str) -> bool {
    emotes.book().emote_image(code).is_some()
}

async fn until(what: &str, condition: impl Fn() -> bool) {
    let waited = tokio::time::timeout(HANG_GUARD, async {
        while !condition() {
            tokio::time::sleep(POLL_STEP).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "never saw {what}");
}

async fn asked(server: &MockServer, route: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == route)
        .count()
}

fn follow(emotes: &ChannelEmotes) -> JoinHandle<()> {
    tokio::spawn(emotes.follow(BROADCASTER.to_owned()))
}

#[tokio::test]
async fn catalog_carries_every_provider_layer() {
    let server = MockServer::start().await;
    every_layer_answers(&server).await;
    let emotes = emotes_on(&server);
    let task = follow(&emotes);

    until("the first catalog", || emotes.shown().is_some()).await;
    task.abort();

    let codes = [
        "SevenChannel",
        "SevenGlobal",
        "BetterChannel",
        "BetterGlobal",
        "FrankerChannel",
        "FrankerGlobal",
    ];
    let missing: Vec<&str> = codes
        .into_iter()
        .filter(|code| !has(&emotes, code))
        .collect();
    assert!(missing.is_empty(), "missing {missing:?}");
}

#[tokio::test]
async fn forget_clears_shown_catalog() {
    let server = MockServer::start().await;
    every_layer_answers(&server).await;
    let emotes = emotes_on(&server);
    let task = follow(&emotes);
    until("the first catalog", || has(&emotes, "SevenGlobal")).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());

    emotes.forget();

    assert_eq!(
        (emotes.shown(), emotes.book().emote_image("SevenGlobal")),
        (None, None)
    );
}

mod unknown_channel {
    use super::*;

    async fn seven_tv_unknown(server: &MockServer) {
        instead(server, SEVEN_TV_CHANNEL, ResponseTemplate::new(404)).await;
        first(
            server,
            BETTER_TTV_CHANNEL,
            ok(better_ttv_user("BetterChannel")),
        )
        .await;
        instead(server, BETTER_TTV_CHANNEL, ok(better_ttv_user("Refreshed"))).await;
        every_layer_answers(server).await;
    }

    #[tokio::test]
    async fn shows_other_layers() {
        let server = MockServer::start().await;
        seven_tv_unknown(&server).await;
        let emotes = emotes_on(&server);
        let task = follow(&emotes);

        until("the first catalog", || emotes.shown().is_some()).await;
        task.abort();

        assert_eq!(
            (has(&emotes, "SevenGlobal"), has(&emotes, "SevenChannel")),
            (true, false)
        );
    }

    #[tokio::test]
    async fn is_asked_again_only_on_refresh() {
        let server = MockServer::start().await;
        seven_tv_unknown(&server).await;
        let emotes = emotes_with_cadence(
            &server,
            EmoteRefreshCadence {
                full_refresh: SHORT_WAIT * 20,
                failed_source_retry: SHORT_WAIT,
            },
        );
        let task = follow(&emotes);

        until("the refreshed catalog", || has(&emotes, "Refreshed")).await;
        task.abort();

        assert_eq!(asked(&server, SEVEN_TV_CHANNEL).await, 2);
    }
}

mod failing_layer {
    use super::*;

    fn server_error() -> ResponseTemplate {
        ResponseTemplate::new(500)
    }

    fn unavailable() -> ResponseTemplate {
        ResponseTemplate::new(503)
    }

    fn html_body() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_string("<html>maintenance</html>")
    }

    async fn retried_after_failure(failure: ResponseTemplate) -> (MockServer, ChannelEmotes) {
        let server = MockServer::start().await;
        first(&server, SEVEN_TV_CHANNEL, failure).await;
        every_layer_answers(&server).await;
        let emotes = emotes_with_cadence(
            &server,
            EmoteRefreshCadence {
                full_refresh: LONG_WAIT,
                failed_source_retry: SHORT_WAIT,
            },
        );
        let task = follow(&emotes);

        until("the retried layer", || has(&emotes, "SevenChannel")).await;
        task.abort();
        (server, emotes)
    }

    #[rstest]
    #[case::server_error(server_error())]
    #[case::unavailable(unavailable())]
    #[case::html_body(html_body())]
    #[tokio::test]
    async fn is_asked_again_after_failure_pause(#[case] failure: ResponseTemplate) {
        let (_server, emotes) = retried_after_failure(failure).await;

        assert!(has(&emotes, "SevenChannel"));
    }

    #[tokio::test]
    async fn retry_does_not_ask_answered_layers() {
        let (server, _emotes) = retried_after_failure(server_error()).await;

        assert_eq!(asked(&server, BETTER_TTV_CHANNEL).await, 1);
    }
}

mod refresh {
    use super::*;

    fn refreshing_soon() -> EmoteRefreshCadence {
        EmoteRefreshCadence {
            full_refresh: SHORT_WAIT,
            failed_source_retry: LONG_WAIT,
        }
    }

    #[tokio::test]
    async fn keeps_last_good_list_when_layer_fails() {
        let server = MockServer::start().await;
        first(&server, SEVEN_TV_CHANNEL, ok(seven_tv_user("SevenChannel"))).await;
        instead(&server, SEVEN_TV_CHANNEL, ResponseTemplate::new(500)).await;
        first(
            &server,
            BETTER_TTV_CHANNEL,
            ok(better_ttv_user("BetterChannel")),
        )
        .await;
        instead(
            &server,
            BETTER_TTV_CHANNEL,
            ok(better_ttv_user("Refreshed")),
        )
        .await;
        every_layer_answers(&server).await;
        let emotes = emotes_with_cadence(&server, refreshing_soon());
        let task = follow(&emotes);
        until("the first catalog", || has(&emotes, "SevenChannel")).await;

        until("the refreshed catalog", || has(&emotes, "Refreshed")).await;
        task.abort();

        assert!(has(&emotes, "SevenChannel"));
    }

    #[tokio::test]
    async fn replaces_answered_layer_list() {
        let server = MockServer::start().await;
        first(
            &server,
            BETTER_TTV_CHANNEL,
            ok(better_ttv_user("BetterChannel")),
        )
        .await;
        instead(
            &server,
            BETTER_TTV_CHANNEL,
            ok(better_ttv_user("Refreshed")),
        )
        .await;
        every_layer_answers(&server).await;
        let emotes = emotes_with_cadence(&server, refreshing_soon());
        let task = follow(&emotes);
        until("the first catalog", || has(&emotes, "BetterChannel")).await;

        until("the refreshed catalog", || has(&emotes, "Refreshed")).await;
        task.abort();

        assert!(!has(&emotes, "BetterChannel"));
    }
}

mod broadcaster_id {
    use super::*;

    #[rstest]
    #[case::empty(String::new())]
    #[case::letters("12a".to_owned())]
    #[case::traversal("../12826".to_owned())]
    #[case::nested_traversal("12826/../1".to_owned())]
    #[case::encoded_dots("%2e%2e".to_owned())]
    #[case::negative("-1".to_owned())]
    #[case::leading_space(" 12826".to_owned())]
    #[case::arabic_digits("١٢٣".to_owned())]
    #[case::past_length_cap("1".repeat(33))]
    #[tokio::test]
    async fn is_not_requested_when_invalid(#[case] id: String) {
        let server = MockServer::start().await;
        every_layer_answers(&server).await;
        let emotes = emotes_on(&server);

        let finished = tokio::time::timeout(HANG_GUARD, emotes.follow(id)).await;

        assert_eq!(
            (
                finished.is_ok(),
                server.received_requests().await.unwrap_or_default().len(),
                emotes.shown().is_none()
            ),
            (true, 0, true)
        );
    }

    #[tokio::test]
    async fn is_requested_at_length_cap() {
        let server = MockServer::start().await;
        every_layer_answers(&server).await;
        let at_cap = "1".repeat(32);
        let emotes = emotes_on(&server);
        let task = tokio::spawn(emotes.follow(at_cap.clone()));

        until("the first catalog", || emotes.shown().is_some()).await;
        task.abort();

        assert_eq!(asked(&server, &format!("/users/twitch/{at_cap}")).await, 1);
    }
}
