use forge_platform_youtube::vocabulary::event_kinds as youtube_kinds;
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use forge_emulator::EmulatorError;
use forge_emulator::fakes::youtube::{
    FakeYouTube, FakeYouTubeConfig, FakeYouTubeSetup, LIVE_BROADCASTS_PATH,
    LIVE_CHAT_MESSAGES_PATH, TOKEN_PATH, YouTubeChatter, YouTubeCredentialCheck,
    YouTubeRefreshAnswer, YouTubeRequest, YouTubeSubscriber,
};
use forge_emulator::fixture::YouTubeAccount;
use forge_emulator::vocabulary::REDACTED;
use forge_events::{Event, EventSubscription};
use forge_platform_core::EndpointSurface;
use forge_platform_core::{ChatPlatform, PlatformEndpoints, PlatformError};
use forge_platform_youtube::endpoint_surfaces::{
    YOUTUBE_DATA_API, YOUTUBE_OAUTH, YOUTUBE_UPLOAD_API,
};
use forge_platform_youtube::{ChatPollTimings, LiveChatIdHandle, YouTubePlatform, YouTubeSendChat};
use rstest::rstest;
use serde_json::{Map, Value, json};
use tokio::time::timeout;

use crate::support;
use support::http_status;

use support::{
    endpoints_from, static_token_source, youtube_data_api, youtube_manager, youtube_platform,
};

const WAIT: Duration = Duration::from_secs(30);

async fn start(setup: FakeYouTubeSetup) -> FakeYouTube {
    FakeYouTube::start(FakeYouTubeConfig::for_account(
        &YouTubeAccount::default(),
        &setup,
    ))
    .await
    .unwrap()
}

async fn start_live() -> FakeYouTube {
    start(FakeYouTubeSetup {
        live_at_boot: true,
        ..FakeYouTubeSetup::default()
    })
    .await
}

fn endpoints(fake: &FakeYouTube) -> PlatformEndpoints {
    endpoints_from(&fake.endpoint_overrides())
}

fn data_api(fake: &FakeYouTube, route: &str) -> String {
    format!(
        "{}{route}",
        endpoints(fake).base_url(forge_platform_youtube::endpoint_surfaces::YOUTUBE_DATA_API)
    )
}

fn alice() -> YouTubeChatter {
    YouTubeChatter {
        channel_id: "UCaliceViewer00000000001".to_owned(),
        display_name: "Alice".to_owned(),
        sponsor: false,
        moderator: false,
    }
}

async fn get(fake: &FakeYouTube, route: &str, query: &[(&str, &str)]) -> (u16, Value) {
    let response = reqwest::Client::new()
        .get(data_api(fake, route))
        .bearer_auth(fake.access_token())
        .query(query)
        .send()
        .await
        .unwrap();
    (response.status().as_u16(), response.json().await.unwrap())
}

async fn insert(fake: &FakeYouTube, body: Value) -> (u16, Value) {
    let response = reqwest::Client::new()
        .post(data_api(fake, "/liveChat/messages"))
        .bearer_auth(fake.access_token())
        .query(&[("part", "snippet")])
        .json(&body)
        .send()
        .await
        .unwrap();
    (response.status().as_u16(), response.json().await.unwrap())
}

fn reason(body: &Value) -> &str {
    body.pointer("/error/errors/0/reason")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn last_request(fake: &FakeYouTube) -> YouTubeRequest {
    fake.ledger().requests.last().cloned().unwrap()
}

async fn list_chat(fake: &FakeYouTube, page_token: Option<&str>) -> (u16, Value) {
    let live_chat_id = fake.config().live_chat_id.clone();
    let mut query = vec![
        ("liveChatId", live_chat_id.as_str()),
        ("part", "snippet,authorDetails"),
    ];
    if let Some(token) = page_token {
        query.push(("pageToken", token));
    }
    get(fake, "/liveChat/messages", &query).await
}

struct ForgePoller {
    events: EventSubscription,
    _platform: YouTubePlatform,
}

impl ForgePoller {
    async fn start(fake: &FakeYouTube) -> Self {
        Self::start_with(fake, ChatPollTimings::DEFAULT).await
    }

    async fn start_with(fake: &FakeYouTube, timings: ChatPollTimings) -> Self {
        let platform = youtube_platform(fake, timings).await;
        let events = platform.events();
        platform.connect().await.unwrap();
        Self {
            events,
            _platform: platform,
        }
    }

    async fn next_of(&mut self, kind: &str) -> Event {
        timeout(WAIT, async {
            loop {
                let event = self.events.recv().await.unwrap();
                if event.kind == kind {
                    return event;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("forge's poller published no {kind}"))
    }
}

async fn chat_polled(fake: &FakeYouTube) {
    fake.wait_for("a chat poll", WAIT, |ledger| {
        ledger
            .requests
            .iter()
            .any(|request| {
                request.path == LIVE_CHAT_MESSAGES_PATH && request.status == http_status::OK
            })
            .then_some(())
    })
    .await
    .unwrap();
}

fn long_expired() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(60)
}

fn far_future() -> SystemTime {
    SystemTime::now() + Duration::from_secs(3600)
}
fn subscriber(channel_id: &str, private: bool) -> YouTubeSubscriber {
    YouTubeSubscriber {
        channel_id: channel_id.to_owned(),
        subscribed_at: "2023-04-05T06:07:08Z".to_owned(),
        private,
    }
}

mod overrides {
    use super::*;

    #[tokio::test]
    async fn cover_every_surface() {
        let fake = start(FakeYouTubeSetup::default()).await;

        let overridden: BTreeSet<&str> = endpoints(&fake)
            .overridden()
            .map(|(surface, _)| surface.env_var())
            .collect();

        assert_eq!(
            overridden,
            forge_platform_youtube::endpoint_surfaces::ENDPOINT_SURFACES
                .iter()
                .map(|surface| surface.env_var())
                .collect::<BTreeSet<_>>()
        );
    }
}

mod start {
    use super::*;

    #[rstest]
    #[case::broadcast_id(FakeYouTubeSetup {
        broadcast_id: " ".to_owned(),
        ..FakeYouTubeSetup::default()
    })]
    #[case::chat_id(FakeYouTubeSetup {
        live_chat_id: String::new(),
        ..FakeYouTubeSetup::default()
    })]
    #[tokio::test]
    async fn refuses_blank_id(#[case] setup: FakeYouTubeSetup) {
        let started = FakeYouTube::start(FakeYouTubeConfig::for_account(
            &YouTubeAccount::default(),
            &setup,
        ))
        .await;

        assert!(
            matches!(started, Err(EmulatorError::InvalidFakeConfig { .. })),
            "{setup:?}"
        );
    }
}

mod forge_poller {
    use super::*;

    #[tokio::test]
    async fn announces_live_broadcast() {
        let fake = start_live().await;
        let mut forge = ForgePoller::start(&fake).await;

        let online = forge.next_of(youtube_kinds::STREAM_ONLINE).await;

        assert_eq!(
            online.payload["broadcast_id"].as_str(),
            Some(fake.config().broadcast_id.as_str())
        );
    }

    #[tokio::test]
    async fn reads_injected_message() {
        let fake = start_live().await;
        let mut forge = ForgePoller::start(&fake).await;
        forge.next_of(youtube_kinds::STREAM_ONLINE).await;
        chat_polled(&fake).await;

        fake.inject_chat_message(&alice(), "hello from the fake")
            .unwrap();
        let message = forge.next_of(youtube_kinds::CHAT_MESSAGE).await;

        assert_eq!(
            (
                message.payload["message_text"].as_str(),
                message.payload["author"]["channel_id"].as_str(),
            ),
            (
                Some("hello from the fake"),
                Some(alice().channel_id.as_str())
            )
        );
    }

    #[tokio::test]
    async fn learns_chat_end_before_next_broadcast_poll() {
        let fake = start_live().await;
        let mut forge = ForgePoller::start(&fake).await;
        forge.next_of(youtube_kinds::STREAM_ONLINE).await;
        chat_polled(&fake).await;

        fake.set_live(false);
        forge.next_of(youtube_kinds::STREAM_OFFLINE).await;

        let broadcast_polls = fake
            .ledger()
            .requests
            .iter()
            .filter(|request| request.path == LIVE_BROADCASTS_PATH)
            .count();
        assert_eq!(broadcast_polls, 1);
    }
}

mod chat_list {
    use super::*;

    #[tokio::test]
    async fn page_token_serves_only_newer_messages() {
        let fake = start_live().await;
        fake.inject_chat_message(&alice(), "first").unwrap();
        let (_, first_page) = list_chat(&fake, None).await;
        let token = first_page["nextPageToken"].as_str().unwrap().to_owned();
        let (_, empty_page) = list_chat(&fake, Some(&token)).await;
        fake.inject_chat_message(&alice(), "second").unwrap();
        let (_, next_page) = list_chat(&fake, Some(&token)).await;

        let texts = |page: &Value| -> Vec<String> {
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| {
                    item["snippet"]["displayMessage"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect()
        };
        assert_eq!(
            (texts(&first_page), texts(&empty_page), texts(&next_page)),
            (
                vec!["first".to_owned()],
                Vec::new(),
                vec!["second".to_owned()]
            )
        );
    }

    #[tokio::test]
    async fn carries_configured_polling_interval() {
        let fake = start(FakeYouTubeSetup {
            live_at_boot: true,
            polling_interval_ms: 4321,
            ..FakeYouTubeSetup::default()
        })
        .await;

        let (status, page) = list_chat(&fake, None).await;

        assert_eq!(
            (status, page["pollingIntervalMillis"].as_u64()),
            (http_status::OK, Some(4321))
        );
    }

    #[tokio::test]
    async fn refuses_never_live_chat_as_ended() {
        let never_live = start(FakeYouTubeSetup::default()).await;

        let (status, body) = list_chat(&never_live, None).await;

        assert_eq!(
            (status, reason(&body)),
            (http_status::FORBIDDEN, "liveChatEnded")
        );
    }

    #[tokio::test]
    async fn refuses_page_past_ended_chat_as_ended() {
        let ended = start_live().await;
        ended.set_live(false);
        let (_, last_page) = list_chat(&ended, None).await;
        let past_end = last_page["nextPageToken"].as_str().unwrap().to_owned();

        let (status, body) = list_chat(&ended, Some(&past_end)).await;

        assert_eq!(
            (status, reason(&body)),
            (http_status::FORBIDDEN, "liveChatEnded")
        );
    }

    #[tokio::test]
    async fn refuses_unknown_chat_id_as_not_found() {
        let fake = start_live().await;

        let (status, body) = get(
            &fake,
            "/liveChat/messages",
            &[("liveChatId", "other"), ("part", "snippet")],
        )
        .await;

        assert_eq!(
            (status, reason(&body)),
            (http_status::NOT_FOUND, "liveChatNotFound")
        );
    }

    #[tokio::test]
    async fn refuses_foreign_page_token_as_bad_request() {
        let fake = start_live().await;

        let (status, body) = list_chat(&fake, Some("not-ours")).await;

        assert_eq!(
            (status, reason(&body)),
            (http_status::BAD_REQUEST, "badRequest")
        );
    }

    #[tokio::test]
    async fn ended_chat_delivers_chat_ended_event_with_offline_at() {
        let fake = start_live().await;
        fake.set_live(false);
        let (status, page) = list_chat(&fake, None).await;
        assert_eq!(
            (
                status,
                page["items"][0]["snippet"]["type"].as_str(),
                page["offlineAt"].is_string()
            ),
            (http_status::OK, Some("chatEndedEvent"), true)
        );
    }
}

mod inject {
    use super::*;

    #[tokio::test]
    async fn refuses_offline_chat() {
        let fake = start(FakeYouTubeSetup::default()).await;

        let refused = fake.inject_chat_message(&alice(), "anyone there?");

        assert!(
            matches!(refused, Err(EmulatorError::YouTubeChatNotLive { .. })),
            "{refused:?}"
        );
    }

    async fn injected_super_chat() -> (FakeYouTube, Value) {
        let fake = start_live().await;
        let mut snippet = Map::new();
        snippet.insert("type".to_owned(), json!("superChatEvent"));
        snippet.insert(
            "superChatDetails".to_owned(),
            json!({ "amountMicros": "2000000", "currency": "EUR" }),
        );
        fake.inject_chat_event(&alice(), snippet).unwrap();

        let (_, page) = list_chat(&fake, None).await;
        let item = page["items"][0].clone();
        (fake, item)
    }

    #[tokio::test]
    async fn keeps_given_snippet() {
        let (fake, item) = injected_super_chat().await;

        assert_eq!(
            (
                item["snippet"]["superChatDetails"]["amountMicros"].as_str(),
                item["snippet"]["liveChatId"].as_str(),
            ),
            (Some("2000000"), Some(fake.config().live_chat_id.as_str()))
        );
    }

    #[tokio::test]
    async fn names_author() {
        let (_fake, item) = injected_super_chat().await;

        assert_eq!(
            (
                item["snippet"]["authorChannelId"].as_str(),
                item["authorDetails"]["displayName"].as_str(),
            ),
            (Some(alice().channel_id.as_str()), Some("Alice"))
        );
    }
}

mod forge_send {
    use super::*;

    fn sender(fake: &FakeYouTube) -> YouTubeSendChat {
        let live_chat = LiveChatIdHandle::new();
        live_chat.set(Some(fake.config().live_chat_id.clone()));
        YouTubeSendChat::new(
            youtube_data_api(&endpoints(fake)),
            static_token_source(fake.access_token()),
            live_chat,
        )
    }

    #[tokio::test]
    async fn inserts_text_message_echoed_as_owner() {
        let fake = start_live().await;

        sender(&fake).send("hello chat").await.unwrap();
        let (_, page) = list_chat(&fake, None).await;

        assert_eq!(
            (
                page["items"][0]["snippet"]["textMessageDetails"]["messageText"].as_str(),
                page["items"][0]["authorDetails"]["isChatOwner"].as_bool(),
            ),
            (Some("hello chat"), Some(true))
        );
    }

    #[tokio::test]
    async fn refuses_ended_chat_as_live_chat_ended() {
        let fake = start_live().await;
        fake.set_live(false);

        let refused = sender(&fake).send("too late").await;

        assert!(
            matches!(refused.as_ref().map_err(forge_platform_core::ChatSendFailure::cause), Err(PlatformError::Http { status: http_status::FORBIDDEN, body }) if body.contains("liveChatEnded")),
            "{refused:?}"
        );
    }
}

mod insert {
    use super::*;

    #[rstest]
    #[case::no_chat_id(
        |_: &str| json!({ "snippet": { "type": "textMessageEvent", "textMessageDetails": { "messageText": "x" } } }),
        (http_status::BAD_REQUEST, "liveChatIdRequired")
    )]
    #[case::foreign_chat(
        |_: &str| json!({ "snippet": { "liveChatId": "other", "type": "textMessageEvent", "textMessageDetails": { "messageText": "x" } } }),
        (http_status::NOT_FOUND, "liveChatNotFound")
    )]
    #[case::no_type(
        |chat: &str| json!({ "snippet": { "liveChatId": chat, "textMessageDetails": { "messageText": "x" } } }),
        (http_status::BAD_REQUEST, "typeRequired")
    )]
    #[case::blank_text(
        |chat: &str| json!({ "snippet": { "liveChatId": chat, "type": "textMessageEvent", "textMessageDetails": { "messageText": " " } } }),
        (http_status::BAD_REQUEST, "messageTextRequired")
    )]
    #[tokio::test]
    async fn refuses_malformed_with_documented_reason(
        #[case] body: fn(&str) -> Value,
        #[case] expected: (u16, &str),
    ) {
        let fake = start_live().await;

        let (status, answer) = insert(&fake, body(&fake.config().live_chat_id)).await;

        assert_eq!((status, reason(&answer)), expected);
    }

    #[tokio::test]
    async fn flags_unmodeled_type_unexpected() {
        let fake = start_live().await;
        let chat = fake.config().live_chat_id.clone();

        insert(
            &fake,
            json!({ "snippet": { "liveChatId": chat, "type": "pollEvent", "pollDetails": {} } }),
        )
        .await;

        assert_eq!(fake.ledger().unexpected_requests().count(), 1);
    }
}

mod data_api {
    use super::*;

    #[rstest]
    #[case::missing_bearer(None, YouTubeCredentialCheck::MissingBearer)]
    #[case::wrong_bearer(Some("stale-token"), YouTubeCredentialCheck::WrongBearer)]
    #[tokio::test]
    async fn refuses_stale_token_unauthorized(
        #[case] bearer: Option<&str>,
        #[case] expected: YouTubeCredentialCheck,
    ) {
        let fake = start_live().await;
        let mut request = reqwest::Client::new().get(data_api(&fake, "/liveBroadcasts"));
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }

        let status = request.send().await.unwrap().status().as_u16();

        assert_eq!(
            (status, last_request(&fake).credentials),
            (http_status::UNAUTHORIZED, expected)
        );
    }
}

mod broadcasts {
    use super::*;

    const ACTIVE: [(&str, &str); 2] = [
        ("part", "snippet,contentDetails"),
        ("broadcastStatus", "active"),
    ];

    #[tokio::test]
    async fn active_list_empty_while_offline() {
        let fake = start(FakeYouTubeSetup::default()).await;

        let (_, offline) = get(&fake, "/liveBroadcasts", &ACTIVE).await;

        assert_eq!(offline["items"].as_array().map(Vec::len), Some(0));
    }

    #[tokio::test]
    async fn active_list_names_live_chat_once_live() {
        let fake = start(FakeYouTubeSetup::default()).await;
        fake.set_live(true);

        let (_, live) = get(&fake, "/liveBroadcasts", &ACTIVE).await;

        assert_eq!(
            (
                live["items"][0]["snippet"]["liveChatId"].as_str(),
                live["items"][0]["contentDetails"].is_object(),
                live["items"][0].get("status").is_none(),
            ),
            (Some(fake.config().live_chat_id.as_str()), true, true)
        );
    }
}

mod videos {
    use super::*;

    async fn live_fake() -> FakeYouTube {
        start(FakeYouTubeSetup {
            live_at_boot: true,
            concurrent_viewers: 77,
            ..FakeYouTubeSetup::default()
        })
        .await
    }

    async fn streaming_details(fake: &FakeYouTube) -> (Option<String>, Option<String>, bool) {
        let broadcast_id = fake.config().broadcast_id.clone();
        let (_, body) = get(
            fake,
            "/videos",
            &[
                ("part", "snippet,liveStreamingDetails"),
                ("id", broadcast_id.as_str()),
            ],
        )
        .await;
        let streaming = &body["items"][0]["liveStreamingDetails"];
        (
            streaming["concurrentViewers"]
                .as_str()
                .map(ToOwned::to_owned),
            streaming["activeLiveChatId"]
                .as_str()
                .map(ToOwned::to_owned),
            streaming.get("actualEndTime").is_some(),
        )
    }

    #[tokio::test]
    async fn details_name_viewers_with_live_chat_while_live() {
        let fake = live_fake().await;

        assert_eq!(
            streaming_details(&fake).await,
            (
                Some("77".to_owned()),
                Some(fake.config().live_chat_id.clone()),
                false
            )
        );
    }

    #[tokio::test]
    async fn details_carry_only_end_time_after_end() {
        let fake = live_fake().await;
        fake.set_live(false);

        assert_eq!(streaming_details(&fake).await, (None, None, true));
    }
}

mod channels {
    use super::*;

    #[tokio::test]
    async fn forge_backfills_handle_from_own_channel() {
        let fake = start(FakeYouTubeSetup::default()).await;
        let manager = youtube_manager(&fake, far_future(), None).await;

        let creds = manager.ensure_channel_handle().await.unwrap();

        assert_eq!(
            creds.channel_handle,
            Some(YouTubeAccount::default().channel_handle)
        );
    }

    #[rstest]
    #[case::mine("mine", "true".to_owned(), 1)]
    #[case::own_id("id", YouTubeAccount::default().channel_id, 1)]
    #[case::own_handle("forHandle", "forge_emulator".to_owned(), 1)]
    #[case::foreign_handle("forHandle", "@someone_else".to_owned(), 0)]
    #[case::foreign_id("id", "UCsomeoneElse00000000001".to_owned(), 0)]
    #[tokio::test]
    async fn list_finds_only_seeded_channel(
        #[case] key: &str,
        #[case] value: String,
        #[case] expected: usize,
    ) {
        let fake = start(FakeYouTubeSetup::default()).await;

        let (_, body) = get(&fake, "/channels", &[("part", "snippet"), (key, &value)]).await;

        assert_eq!(body["items"].as_array().map(Vec::len), Some(expected));
    }
}

mod subscriptions {
    use super::*;

    const PUBLIC: &str = "UCpublicSubscriber000001";
    const PRIVATE: &str = "UCprivateSubscriber00001";

    async fn list(fake: &FakeYouTube, viewer: &str, for_channel: &str) -> (u16, Value) {
        get(
            fake,
            "/subscriptions",
            &[
                ("part", "snippet"),
                ("channelId", viewer),
                ("forChannelId", for_channel),
            ],
        )
        .await
    }

    #[rstest]
    #[case::public_subscriber(PUBLIC, YouTubeAccount::default().channel_id, http_status::OK, Some(1), "")]
    #[case::private_subscriber(
        PRIVATE,
        YouTubeAccount::default().channel_id,
        http_status::FORBIDDEN,
        None,
        "subscriptionForbidden"
    )]
    #[case::unknown_viewer(
        "UCnotSubscribed000000001",
        YouTubeAccount::default().channel_id,
        http_status::OK,
        Some(0),
        ""
    )]
    #[case::foreign_channel(
        PUBLIC,
        "UCsomeoneElse00000000001".to_owned(),
        http_status::OK,
        Some(0),
        ""
    )]
    #[tokio::test]
    async fn list_answers_from_seeded_subscribers(
        #[case] viewer: &str,
        #[case] for_channel: String,
        #[case] expected_status: u16,
        #[case] expected_items: Option<usize>,
        #[case] expected_reason: &str,
    ) {
        let fake = start(FakeYouTubeSetup {
            subscribers: vec![subscriber(PUBLIC, false), subscriber(PRIVATE, true)],
            ..FakeYouTubeSetup::default()
        })
        .await;

        let (status, body) = list(&fake, viewer, &for_channel).await;

        assert_eq!(
            (
                status,
                body["items"].as_array().map(Vec::len),
                reason(&body),
                fake.ledger().unexpected_requests().count()
            ),
            (expected_status, expected_items, expected_reason, 0)
        );
    }

    #[tokio::test]
    async fn item_carries_seeded_fields() {
        let fake = start(FakeYouTubeSetup {
            subscribers: vec![subscriber(PUBLIC, false)],
            ..FakeYouTubeSetup::default()
        })
        .await;
        let channel_id = YouTubeAccount::default().channel_id;

        let (_, body) = list(&fake, PUBLIC, &channel_id).await;

        assert_eq!(
            (
                body.pointer("/items/0/snippet/publishedAt"),
                body.pointer("/items/0/snippet/channelId"),
                body.pointer("/items/0/snippet/resourceId/channelId"),
            ),
            (
                Some(&json!("2023-04-05T06:07:08Z")),
                Some(&json!(PUBLIC)),
                Some(&json!(channel_id)),
            )
        );
    }
}

mod refresh {
    use super::*;

    #[tokio::test]
    async fn issues_token_fake_accepts() {
        let fake = start(FakeYouTubeSetup::default()).await;
        let manager = youtube_manager(&fake, long_expired(), Some("@forge_emulator")).await;

        let served = manager.get_valid_access_token().await.unwrap();

        assert_eq!(
            (
                served.clone(),
                served == YouTubeAccount::default().access_token
            ),
            (fake.access_token(), false)
        );
    }

    #[tokio::test]
    async fn retires_old_token() {
        let fake = start_live().await;
        let manager = youtube_manager(&fake, long_expired(), Some("@forge_emulator")).await;
        manager.get_valid_access_token().await.unwrap();

        let status = reqwest::Client::new()
            .get(data_api(&fake, "/liveBroadcasts"))
            .bearer_auth(YouTubeAccount::default().access_token)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16();

        assert_eq!(status, http_status::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn refusal_requires_reauthentication() {
        let fake = start(FakeYouTubeSetup {
            refresh: YouTubeRefreshAnswer::Reject,
            ..FakeYouTubeSetup::default()
        })
        .await;
        let manager = youtube_manager(&fake, long_expired(), Some("@forge_emulator")).await;

        let refused = manager.get_valid_access_token().await;

        assert!(
            matches!(&refused, Err(PlatformError::ReauthRequired { platform }) if platform == "youtube"),
            "{refused:?}"
        );
    }

    async fn recorded_refresh() -> YouTubeRequest {
        let fake = start(FakeYouTubeSetup::default()).await;
        let manager = youtube_manager(&fake, long_expired(), Some("@forge_emulator")).await;
        manager.get_valid_access_token().await.unwrap();
        last_request(&fake)
    }

    #[tokio::test]
    async fn records_form() {
        let refresh = recorded_refresh().await;

        assert_eq!(
            (
                refresh.path.as_str(),
                refresh.body.as_ref().and_then(|body| body.get("client_id")),
            ),
            (TOKEN_PATH, Some(&json!(support::YOUTUBE_CLIENT_ID)))
        );
    }

    #[tokio::test]
    async fn omits_client_secret() {
        let refresh = recorded_refresh().await;

        assert_eq!(
            refresh
                .body
                .as_ref()
                .and_then(|body| body.get("client_secret")),
            Some(&json!(REDACTED))
        );
    }

    #[rstest]
    #[case::no_client_id(
        vec![
            ("grant_type", "refresh_token".to_owned()),
            ("refresh_token", YouTubeAccount::default().refresh_token),
        ],
        "invalid_request"
    )]
    #[case::unsupported_grant(
        vec![
            ("client_id", support::YOUTUBE_CLIENT_ID.to_owned()),
            ("grant_type", "password".to_owned()),
        ],
        "unsupported_grant_type"
    )]
    #[case::spent_refresh_token(
        vec![
            ("client_id", support::YOUTUBE_CLIENT_ID.to_owned()),
            ("grant_type", "refresh_token".to_owned()),
            ("refresh_token", "spent".to_owned()),
        ],
        "invalid_grant"
    )]
    #[tokio::test]
    async fn refuses_malformed_form(#[case] form: Vec<(&str, String)>, #[case] expected: &str) {
        let fake = start(FakeYouTubeSetup::default()).await;
        let url = format!("{}/token", endpoints(&fake).base_url(YOUTUBE_OAUTH));

        let response = reqwest::Client::new()
            .post(&url)
            .body(serde_urlencoded::to_string(&form).unwrap())
            .header("content-type", "application/x-www-form-urlencoded")
            .send()
            .await
            .unwrap();

        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();
        assert_eq!(
            (status, body["error"].as_str()),
            (http_status::BAD_REQUEST, Some(expected))
        );
    }
}

mod unmodeled {
    use super::*;

    #[rstest]
    #[case::video_update(YOUTUBE_DATA_API, reqwest::Method::PUT, "/videos")]
    #[case::thumbnail_set(YOUTUBE_UPLOAD_API, reqwest::Method::POST, "/thumbnails/set")]
    #[case::token_revoke(YOUTUBE_OAUTH, reqwest::Method::GET, "/revoke")]
    #[tokio::test]
    async fn records_route_as_unexpected_not_found(
        #[case] surface: EndpointSurface,
        #[case] method: reqwest::Method,
        #[case] route: &str,
    ) {
        let fake = start_live().await;
        let url = format!("{}{route}", endpoints(&fake).base_url(surface));

        let status = reqwest::Client::new()
            .request(method, url)
            .bearer_auth(fake.access_token())
            .send()
            .await
            .unwrap()
            .status()
            .as_u16();

        assert_eq!(
            (status, fake.ledger().unexpected_requests().count()),
            (http_status::NOT_FOUND, 1)
        );
    }
}

mod config {
    use super::*;

    #[test]
    fn debug_omits_tokens() {
        let account = YouTubeAccount::default();

        let text = format!("{:?}", FakeYouTubeConfig::default());

        assert!(
            !text.contains(&account.access_token) && !text.contains(&account.refresh_token),
            "{text}"
        );
    }
}
