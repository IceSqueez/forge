use std::time::Duration;

use crate::chat_platform::EVENT_CHANNEL_CAPACITY;
use crate::config::ChatTiming;
use crate::test_support::MockCreds;
use crate::test_support::bot_account::RecordingBus;
use forge_events::EventChannel;
use forge_events::{EventSource, EventSubscription};
use forge_events::{PlatformConnectionChanged, TypedEvent};
use forge_platform_core::{RestrictionChange, RestrictionTerm};
use forge_types::ChatPayload;
use tokio::sync::mpsc;

use super::*;

mod prime_pairing;
mod receive_health;
mod typed_payloads;

fn make_session(bus: &Arc<EventChannel>) -> ChatSession {
    session_over_creds(bus, Arc::new(MockCreds::with_identity()))
}

fn session_config(endpoints: PlatformEndpoints) -> ChatSessionConfig {
    ChatSessionConfig {
        client_id: "client".to_owned(),
        broadcaster: crate::account::broadcaster::BroadcasterIdentity::new("bcast", "streamer")
            .unwrap(),
        endpoints,
        timing: ChatTiming::default(),
    }
}

mod ws_error_reason {
    use super::*;

    #[test]
    fn omits_connect_url() {
        const SESSION_URL: &str =
            "wss://eventsub.wss.twitch.tv/ws?reconnect_token=SESSION_SCOPED_SENTINEL_j7x";
        let err = tokio_tungstenite::tungstenite::Error::Url(
            tokio_tungstenite::tungstenite::error::UrlError::UnableToConnect(
                SESSION_URL.to_owned(),
            ),
        );
        assert!(
            err.to_string().contains(SESSION_URL),
            "fixture must reproduce the leak the mapper exists to prevent; \
                 tungstenite Display changed: {err}"
        );

        let reason = ws_error_reason(&err);

        assert!(
            !reason.contains("SESSION_SCOPED_SENTINEL_j7x"),
            "url-error reason must not carry the connect URL; got: {reason}"
        );
    }

    #[test]
    fn keeps_detail_of_non_url_error() {
        let err = tokio_tungstenite::tungstenite::Error::Utf8("bad frame at byte 12".to_owned());

        let reason = ws_error_reason(&err);

        assert!(reason.contains("bad frame at byte 12"), "got: {reason}");
    }
}

const EVENTSUB_ENDPOINT: &str = "wss://eventsub.wss.twitch.tv/ws";

mod is_under_endpoint {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::same_host("wss://eventsub.wss.twitch.tv/ws?reconnect_token=abc")]
    #[case::uppercase_host("wss://EVENTSUB.WSS.Twitch.TV/ws")]
    #[case::subdomain("wss://edge-7.eventsub.wss.twitch.tv/ws")]
    fn trusts_endpoint_host_or_subdomain(#[case] candidate: &str) {
        assert!(is_under_endpoint(candidate, EVENTSUB_ENDPOINT));
    }

    #[rstest]
    #[case::other_host("wss://evil.com/ws")]
    #[case::plain_ws_scheme("ws://eventsub.wss.twitch.tv/ws")]
    #[case::prefix_lookalike("wss://evileventsub.wss.twitch.tv/ws")]
    #[case::suffix_lookalike("wss://eventsub.wss.twitch.tv.evil.com/ws")]
    #[case::userinfo_trick("wss://eventsub.wss.twitch.tv@evil.com/ws")]
    #[case::parent_domain("wss://wss.twitch.tv/ws")]
    #[case::relative("/ws?reconnect_token=abc")]
    #[case::spaces("wss://eventsub wss twitch tv/ws")]
    #[case::empty("")]
    fn refuses_url_outside_endpoint(#[case] candidate: &str) {
        assert!(!is_under_endpoint(candidate, EVENTSUB_ENDPOINT));
    }
}

mod extract_roles_from_badges {
    use rstest::rstest;

    use super::*;

    #[test]
    fn returns_set_ids_skipping_malformed_entries() {
        let badges = serde_json::json!([
            {"set_id": "moderator", "id": "1", "info": ""},
            {"set_id": "subscriber", "id": "3012", "info": "36"},
            {"id": "no-set-id"}
        ]);

        assert_eq!(
            extract_roles_from_badges(Some(&badges)),
            vec!["moderator", "subscriber"]
        );
    }

    #[rstest]
    #[case::missing(None)]
    #[case::empty(Some(serde_json::json!([])))]
    #[case::not_array(Some(serde_json::json!("not-an-array")))]
    fn returns_empty_without_badge_array(#[case] badges: Option<serde_json::Value>) {
        assert!(extract_roles_from_badges(badges.as_ref()).is_empty());
    }
}

fn next_chat_payload(sub: &mut EventSubscription) -> ChatPayload {
    serde_json::from_value(next_published(sub).payload[ChatPayload::KEY].clone())
        .expect("a chat line must carry its chat payload")
}

fn next_published(sub: &mut EventSubscription) -> Event {
    sub.try_recv()
        .expect("the bus must stay open")
        .expect("the ingest must publish before it returns")
}

fn published(mut sub: EventSubscription) -> Event {
    next_published(&mut sub)
}

fn published_chat_line(event_data: &serde_json::Value) -> Event {
    let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
    let session = make_session(&bus);
    let sub = bus.subscribe();
    session.publish_chat_message(event_data);
    published(sub)
}

mod chat_message {
    use rstest::rstest;

    use super::*;

    #[tokio::test]
    async fn publishes_exactly_shared_fixture_payload() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/published_chat_message.json"
        ))
        .unwrap();

        let ev = published_chat_line(&fixture["raw"]);

        let actual =
            serde_json::json!({ "source": ev.source, "kind": ev.kind, "payload": ev.payload });
        let expected = serde_json::json!({
            "source": fixture["source"],
            "kind": fixture["kind"],
            "payload": fixture["payload"],
        });
        assert_eq!(
            actual,
            expected,
            "published chat event drifted from the fixture; actual:\n{}",
            serde_json::to_string_pretty(&actual).unwrap()
        );
    }

    #[rstest]
    #[case::broadcaster_id("bcast", AuthorAccount::Streamer)]
    #[case::empty_id("", AuthorAccount::Streamer)]
    #[case::bot_id(
        crate::test_support::bot_account::BOT_USER_ID,
        AuthorAccount::ConnectedBot
    )]
    #[case::other_id("67890", AuthorAccount::Other)]
    #[tokio::test]
    async fn author_account_follows_chatter_id(
        #[case] chatter_id: &str,
        #[case] expected: AuthorAccount,
    ) {
        let harness = crate::test_support::bot_account::BotHarness::connected().await;
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus).with_bot(Some(Arc::clone(&harness.bot)));
        let mut sub = bus.subscribe();

        session.publish_chat_message(&serde_json::json!({
            "broadcaster_user_login": "streamer_channel",
            "broadcaster_user_id": "bcast",
            "chatter_user_id": chatter_id,
            "chatter_user_login": "someone",
            "message": {"text": "hi"},
        }));

        assert_eq!(next_chat_payload(&mut sub).author_account, expected);
    }

    #[tokio::test]
    async fn author_account_is_other_for_bot_id_without_connected_bot() {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let mut sub = bus.subscribe();

        session.publish_chat_message(&serde_json::json!({
            "broadcaster_user_login": "streamer_channel",
            "chatter_user_id": crate::test_support::bot_account::BOT_USER_ID,
            "chatter_user_login": "helper_bot",
            "message": {"text": "hi"},
        }));

        assert_eq!(
            next_chat_payload(&mut sub).author_account,
            AuthorAccount::Other
        );
    }

    #[tokio::test]
    async fn author_account_is_streamer_when_bot_signed_in_as_broadcaster() {
        use crate::test_support::bot_account::{BOT_USER_ID, BotHarness};

        let harness = BotHarness::connected().await;
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let (session, _state, _shutdown) = session_with_config(
            &bus,
            Arc::new(MockCreds::with_identity()),
            ChatSessionConfig {
                broadcaster: crate::account::broadcaster::BroadcasterIdentity::new(
                    BOT_USER_ID,
                    "streamer",
                )
                .unwrap(),
                ..session_config(crate::test_support::unreachable_twitch_endpoints())
            },
        );
        let session = session.with_bot(Some(Arc::clone(&harness.bot)));
        let mut sub = bus.subscribe();

        session.publish_chat_message(&serde_json::json!({
            "broadcaster_user_login": "streamer_channel",
            "chatter_user_id": BOT_USER_ID,
            "chatter_user_login": "streamer",
            "message": {"text": "hi"},
        }));

        assert_eq!(
            next_chat_payload(&mut sub).author_account,
            AuthorAccount::Streamer
        );
    }

    #[rstest]
    #[case::other_channel(Some("200"), true)]
    #[case::own_channel(Some("100"), false)]
    #[case::empty_source(Some(""), false)]
    #[case::no_source(None, false)]
    #[tokio::test]
    async fn mirrored_only_when_source_channel_differs(
        #[case] source: Option<&str>,
        #[case] expected: bool,
    ) {
        let mut event_data = serde_json::json!({
            "broadcaster_user_login": "host",
            "broadcaster_user_id": "100",
            "chatter_user_id": "42",
            "chatter_user_login": "guest_viewer",
            "message": {"text": "hello"},
        });
        if let Some(source) = source {
            event_data["source_broadcaster_user_id"] = serde_json::json!(source);
        }

        let ev = published_chat_line(&event_data);
        let chat: ChatPayload = serde_json::from_value(ev.payload[ChatPayload::KEY].clone())
            .expect("a chat line must carry its chat payload");

        assert_eq!(chat.mirrored, expected);
    }

    #[tokio::test]
    async fn cheer_carries_bits_without_anonymity_signal() {
        let ev = published_chat_line(&serde_json::json!({
            "broadcaster_user_login": "streamer",
            "chatter_user_id": "67890",
            "chatter_user_login": "viewer",
            "message": {"text": "cheer100 gg"},
            "cheer": {"bits": 100},
            "badges": []
        }));

        assert_eq!(ev.payload["cheer"], serde_json::json!({"bits": 100}));
    }

    #[rstest]
    #[case::guest_channel(
        "200",
        "other_chan",
        "OtherChan",
        Some(serde_json::json!({"login": "other_chan", "display_name": "OtherChan"}))
    )]
    #[case::own_channel_echo("100", "host", "Host", None)]
    #[case::empty_source_id("", "", "", None)]
    #[tokio::test]
    async fn from_channel_names_only_other_source_channel(
        #[case] source_id: &str,
        #[case] source_login: &str,
        #[case] source_name: &str,
        #[case] expected: Option<serde_json::Value>,
    ) {
        let ev = published_chat_line(&serde_json::json!({
            "broadcaster_user_login": "host",
            "broadcaster_user_id": "100",
            "chatter_user_id": "42",
            "chatter_user_login": "guest_viewer",
            "message": {"text": "hello"},
            "source_broadcaster_user_id": source_id,
            "source_broadcaster_user_login": source_login,
            "source_broadcaster_user_name": source_name,
            "badges": []
        }));

        assert_eq!(ev.payload.get("from_channel").cloned(), expected);
    }

    #[rstest]
    #[case::empty(serde_json::json!(""))]
    #[case::null(serde_json::json!(null))]
    #[tokio::test]
    async fn display_name_falls_back_to_login(#[case] absent: serde_json::Value) {
        let ev = published_chat_line(&serde_json::json!({
            "broadcaster_user_login": "streamer",
            "chatter_user_id": "222",
            "chatter_user_login": "loyalfan",
            "chatter_user_name": absent,
            "message": { "text": "hello there" },
        }));

        assert_eq!(
            ev.payload["user"]["display_name"].as_str(),
            Some("loyalfan")
        );
    }

    #[rstest]
    #[case::chat_message(crate::vocabulary::trigger_ids::CHAT_MESSAGE)]
    #[case::chat_command(crate::vocabulary::trigger_ids::CHAT_COMMAND)]
    #[case::chat_cheer_message(crate::vocabulary::trigger_ids::CHAT_CHEER_MESSAGE)]
    #[case::shared_chat_message(crate::vocabulary::trigger_ids::SHARED_CHAT_MESSAGE_RECEIVED)]
    #[tokio::test]
    async fn message_id_reaches_chat_line_trigger(
        #[case] trigger: &str,
        #[values("message_id", "chat.message_id")] variable: &str,
    ) {
        let event = published_chat_line(&serde_json::json!({
            "broadcaster_user_id": "bcast",
            "broadcaster_user_login": "streamer",
            "chatter_user_id": "222",
            "chatter_user_login": "loyalfan",
            "chatter_user_name": "LoyalFan",
            "message_id": "cc106a89-1814-919d-454c-f4f2f970aae7",
            "message": { "text": "!quote cheer100 hello" },
            "cheer": { "bits": 100 },
            "source_broadcaster_user_id": "other",
            "source_broadcaster_user_login": "other_chan",
            "source_broadcaster_user_name": "OtherChan",
        }));
        let mut registry = forge_registry::TriggerRegistry::new();
        crate::triggers::register_twitch_triggers(&mut registry).unwrap();

        let stack = registry.get(trigger).unwrap().build_arg_stack(&event);

        assert_eq!(
            stack.get(variable),
            Some(&forge_types::Variant::String(
                "cc106a89-1814-919d-454c-f4f2f970aae7".to_owned()
            ))
        );
    }
}

mod event_line {
    use rstest::rstest;

    use super::*;

    fn subscribe(session: &ChatSession) {
        session.publish_subscribe_event(
            &serde_json::json!({
                "user_id": "111",
                "user_login": "newbie",
                "user_name": "Newbie",
                "tier": "1000",
                "is_gift": false
            }),
            "meta-msg-001",
        );
    }

    fn raid(session: &ChatSession) {
        session.publish_raid_event(
            &serde_json::json!({
                "from_broadcaster_user_id": "666",
                "from_broadcaster_user_login": "big_streamer",
                "from_broadcaster_user_name": "BigStreamer",
                "to_broadcaster_user_id": "bcast",
                "viewers": 500u64
            }),
            "meta-raid-001",
        );
    }

    #[rstest]
    #[case::subscribe(subscribe)]
    #[case::raid(raid)]
    #[tokio::test]
    async fn carries_chat_payload_marked_as_event(#[case] publish: fn(&ChatSession)) {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let mut sub = bus.subscribe();

        publish(&session);

        assert!(next_chat_payload(&mut sub).is_event);
    }

    #[tokio::test]
    async fn gift_total_is_zero_when_wire_omits_total() {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let sub = bus.subscribe();

        session.publish_gift_sub_event(
            &serde_json::json!({
                "user_id": "333",
                "user_login": "generous_viewer",
                "user_name": "GenerousViewer",
                "tier": "1000",
                "is_anonymous": false,
            }),
            "meta-gift-001",
        );

        assert_eq!(published(sub).payload["gift_total"].as_i64(), Some(0));
    }
}

fn published_restriction(
    publish: fn(&ChatSession, &serde_json::Value, &str),
    event_data: serde_json::Value,
) -> Option<RestrictionChange> {
    let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
    let session = make_session(&bus);
    let mut sub = bus.subscribe();

    publish(&session, &event_data, "meta-restriction-1");

    RestrictionChange::read(&next_published(&mut sub).payload)
}

mod ban {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::permanent(
        serde_json::json!({ "user_id": "777", "user_name": "ViewerOne", "is_permanent": true }),
        Some("777"),
        UserRemoval::Ban
    )]
    #[case::timeout(
        serde_json::json!({ "user_id": "777", "user_name": "ViewerOne", "is_permanent": false }),
        Some("777"),
        UserRemoval::Timeout
    )]
    #[case::empty_user_id(
        serde_json::json!({ "user_id": "", "user_name": "ViewerOne", "is_permanent": true }),
        None,
        UserRemoval::Ban
    )]
    #[case::missing_user_id(
        serde_json::json!({ "user_name": "ViewerOne", "is_permanent": false }),
        None,
        UserRemoval::Timeout
    )]
    #[tokio::test]
    async fn attaches_user_removal_keyed_by_banned_user_id(
        #[case] event_data: serde_json::Value,
        #[case] user_id: Option<&str>,
        #[case] removal: UserRemoval,
    ) {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let mut sub = bus.subscribe();

        session.publish_ban_event(&event_data, "meta-ban-003");

        let attached: ChatModerationPayload = serde_json::from_value(
            next_published(&mut sub).payload[ChatModerationPayload::KEY].clone(),
        )
        .unwrap();
        assert_eq!(
            attached.action,
            ChatModerationAction::RemoveUser {
                user_id: user_id.map(str::to_string),
                user_name: "ViewerOne".to_string(),
                removal,
            }
        );
    }

    #[rstest]
    #[case::permanent(
        serde_json::json!({ "user_id": "777", "is_permanent": true, "ends_at": null }),
        RestrictionTerm::Permanent
    )]
    #[case::until_end(
        serde_json::json!({ "user_id": "777", "is_permanent": false, "ends_at": "2026-10-29T18:30:00Z" }),
        RestrictionTerm::Until {
            ends_at: time::OffsetDateTime::from_unix_timestamp(1_793_298_600).unwrap()
        }
    )]
    #[case::unparsable_end(
        serde_json::json!({ "user_id": "777", "is_permanent": false, "ends_at": "half an hour" }),
        RestrictionTerm::Unknown
    )]
    #[case::missing_end(
        serde_json::json!({ "user_id": "777", "is_permanent": false }),
        RestrictionTerm::Unknown
    )]
    fn attaches_restriction_term_from_wire_fields(
        #[case] event_data: serde_json::Value,
        #[case] term: RestrictionTerm,
    ) {
        assert_eq!(
            published_restriction(ChatSession::publish_ban_event, event_data),
            Some(RestrictionChange {
                viewer_id: "777".to_owned(),
                term,
            })
        );
    }
}

mod restriction {
    use rstest::rstest;

    use super::*;

    #[test]
    fn unban_attaches_lifted_restriction() {
        let restriction = published_restriction(
            ChatSession::publish_unban_event,
            serde_json::json!({ "user_id": "777", "user_name": "ViewerOne" }),
        );

        assert_eq!(
            restriction,
            Some(RestrictionChange {
                viewer_id: "777".to_owned(),
                term: RestrictionTerm::Lifted,
            })
        );
    }

    #[rstest]
    #[case::ban(ChatSession::publish_ban_event)]
    #[case::unban(ChatSession::publish_unban_event)]
    fn omitted_without_viewer_id(#[case] publish: fn(&ChatSession, &serde_json::Value, &str)) {
        let restriction = published_restriction(
            publish,
            serde_json::json!({ "user_id": "", "user_name": "ViewerOne", "is_permanent": true }),
        );

        assert_eq!(restriction, None);
    }
}

mod automod {
    use rstest::rstest;

    use super::*;

    #[tokio::test]
    async fn hold_keeps_only_terms_carrying_string_term_id() {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let mut sub = bus.subscribe();

        session.publish_automod_hold_event(
            &serde_json::json!({
                "user_login": "viewer_one",
                "message_id": "hold-blocked-2",
                "message": {"text": "a banned phrase"},
                "reason": "blocked_term",
                "blocked_term": {
                    "terms_found": [
                        {"term_id": "term-1"},
                        {"boundary": {"start_pos": 0, "end_pos": 3}},
                        {"term_id": 42},
                        "term-loose",
                        {"term_id": "term-2"}
                    ]
                }
            }),
            "meta-automod-malformed",
        );

        assert_eq!(
            next_published(&mut sub).payload["blocked_term"]["terms_found"],
            serde_json::json!(["term-1", "term-2"])
        );
    }

    #[tokio::test]
    async fn update_for_blocked_term_nulls_classifier_fields() {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let mut sub = bus.subscribe();

        session.publish_automod_message_update_event(
            &serde_json::json!({
                "user_login": "viewer_one",
                "message_id": "msg-blocked-1",
                "message": {"text": "a banned phrase"},
                "status": "Denied",
                "reason": "blocked_term",
                "blocked_term": {
                    "terms_found": [{"term_id": "term-9"}]
                }
            }),
            "meta-automod-msg-blocked",
        );

        let automod = &next_published(&mut sub).payload["automod"];
        assert_eq!(
            (&automod["category"], &automod["level"]),
            (&serde_json::Value::Null, &serde_json::Value::Null)
        );
    }

    #[rstest]
    #[case::object_form(serde_json::json!({"text": "held words"}), "held words")]
    #[case::plain_string_ignored(serde_json::json!("held words"), "")]
    #[tokio::test]
    async fn hold_reads_message_text_from_object_form(
        #[case] message: serde_json::Value,
        #[case] expected: &str,
    ) {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let mut sub = bus.subscribe();

        session.publish_automod_hold_event(
            &serde_json::json!({
                "user_login": "viewer_one",
                "message_id": "hold-1",
                "message": message,
                "automod": {"category": "harassment", "level": 1}
            }),
            "meta",
        );

        assert_eq!(
            next_published(&mut sub).payload["message_text"].as_str(),
            Some(expected)
        );
    }
}

mod guest_star_guest_update {
    use super::*;

    #[tokio::test]
    async fn nulls_guest_identity_when_keys_absent() {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let session = make_session(&bus);
        let mut sub = bus.subscribe();

        session.publish_guest_star_guest_update_event(
            &serde_json::json!({
                "session_id": "sess-7",
                "slot_id": "3",
                "state": "removed",
            }),
            "meta-gs-slot-only",
        );

        assert_eq!(
            next_published(&mut sub).payload["guest"],
            serde_json::json!({"id": null, "login": null, "display_name": null})
        );
    }
}

const SESSION_WELCOME_FRAME: &str = r#"{"metadata":{"message_type":"session_welcome","message_id":"abc"},"payload":{"session":{"id":"sess-123","reconnect_url":null}}}"#;
const EVENTSUB_SUBSCRIPTIONS_PATH: &str = "/helix/eventsub/subscriptions";

fn session_over_creds(
    bus: &Arc<EventChannel>,
    repo: Arc<dyn forge_storage::CredentialsRepo>,
) -> ChatSession {
    let (session, _state_rx, _shutdown_tx) = session_with(
        bus,
        repo,
        crate::test_support::unreachable_twitch_endpoints(),
    );
    session
}

fn session_with(
    bus: &Arc<EventChannel>,
    repo: Arc<dyn forge_storage::CredentialsRepo>,
    endpoints: PlatformEndpoints,
) -> (
    ChatSession,
    watch::Receiver<ChatSessionState>,
    oneshot::Sender<()>,
) {
    session_with_config(bus, repo, session_config(endpoints))
}

fn session_with_config(
    bus: &Arc<EventChannel>,
    repo: Arc<dyn forge_storage::CredentialsRepo>,
    config: ChatSessionConfig,
) -> (
    ChatSession,
    watch::Receiver<ChatSessionState>,
    oneshot::Sender<()>,
) {
    let manager = Arc::new(TwitchCredentialsManager::new(
        crate::test_support::unreachable_oauth_client("client"),
        repo,
    ));
    let publisher: Arc<dyn EventPublisher> = bus.clone();
    ChatSession::new(
        manager,
        helix_over(&config.endpoints, Arc::clone(&publisher)),
        config,
        publisher,
        crate::subscriptions::SubscriptionTracker::default(),
        TwitchLifecycle::new(),
    )
}

fn helix_over(endpoints: &PlatformEndpoints, bus: Arc<dyn EventPublisher>) -> Gateway {
    crate::helix_gateway::helix_gateway(
        endpoints,
        Arc::new(forge_net::TokenBucketRateLimiter::new(
            crate::config::HELIX_BUDGET_CAPACITY,
            crate::config::HELIX_BUDGET_WINDOW,
        )),
        bus,
    )
    .unwrap()
}

struct FailingCreds;

#[async_trait::async_trait]
impl forge_storage::CredentialsRepo for FailingCreds {
    async fn store(
        &self,
        _: &forge_storage::CredentialId,
        _: &str,
    ) -> Result<(), forge_storage::StorageError> {
        Ok(())
    }

    async fn load(
        &self,
        _: &forge_storage::CredentialId,
    ) -> Result<Option<String>, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "backend offline".to_owned(),
        })
    }

    async fn delete(
        &self,
        _: &forge_storage::CredentialId,
    ) -> Result<bool, forge_storage::StorageError> {
        Ok(false)
    }

    async fn list_ids(
        &self,
    ) -> Result<Vec<forge_storage::CredentialId>, forge_storage::StorageError> {
        Ok(Vec::new())
    }

    async fn last_refresh(
        &self,
        _: &forge_storage::CredentialId,
    ) -> Result<Option<time::OffsetDateTime>, forge_storage::StorageError> {
        Ok(None)
    }

    async fn mark_refreshed(
        &self,
        _: &forge_storage::CredentialId,
    ) -> Result<(), forge_storage::StorageError> {
        Ok(())
    }
}

const TOKEN_BODY_SENTINEL: &str = "SESSION_TOKEN_BODY_SENTINEL_m2";

async fn welcome_verdict(session: &mut ChatSession) -> Verdict {
    match session.handle_frame(SESSION_WELCOME_FRAME, &mut None).await {
        FrameAction::Subscribe(pass) => Verdict::from(pass.await),
        _ => panic!("a welcome must start a subscription pass"),
    }
}

fn session_welcome_over_failing_token_endpoint()
-> (Verdict, Vec<forge_test_support::log_capture::CapturedLine>) {
    forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async {
        let server = wiremock::MockServer::builder().start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/token"))
            .respond_with(
                wiremock::ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE)
                    .set_body_json(serde_json::json!({
                        "message": TOKEN_BODY_SENTINEL,
                    })),
            )
            .mount(&server)
            .await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path(EVENTSUB_SUBSCRIPTIONS_PATH))
            .respond_with(wiremock::ResponseTemplate::new(
                reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            ))
            .expect(0)
            .mount(&server)
            .await;

        let manager = Arc::new(TwitchCredentialsManager::new(
            crate::test_support::oauth_client_at(&server.uri(), "client"),
            crate::credentials_manager::tests::seeded_repo(
                &crate::credentials_manager::tests::stub_cred(
                    std::time::SystemTime::now() + Duration::from_secs(60),
                ),
            ),
        ));
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let publisher: Arc<dyn EventPublisher> = bus.clone();
        let endpoints = crate::test_support::endpoints_with(&[(
            crate::endpoint_surfaces::TWITCH_API,
            &server.uri(),
        )]);
        let (mut session, _state_rx, _shutdown_tx) = ChatSession::new(
            manager,
            helix_over(&endpoints, Arc::clone(&publisher)),
            session_config(endpoints),
            publisher,
            crate::subscriptions::SubscriptionTracker::default(),
            TwitchLifecycle::new(),
        );

        welcome_verdict(&mut session).await
    })
}

mod welcome {
    use rstest::rstest;

    use super::*;

    fn welcome_frame_with(welcome_session: serde_json::Value) -> String {
        serde_json::json!({
            "metadata": { "message_type": "session_welcome", "message_id": "w" },
            "payload": { "session": welcome_session },
        })
        .to_string()
    }

    #[test]
    fn token_failure_logs_no_response_body() {
        let (verdict, lines) = session_welcome_over_failing_token_endpoint();
        assert_eq!(verdict, Verdict::TokenUnavailable);

        let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
        assert!(
            !forge_lines.is_empty(),
            "the session_welcome path must have logged something to inspect"
        );
        let leaks: Vec<_> = forge_lines
            .iter()
            .filter(|line| line.mentions(TOKEN_BODY_SENTINEL))
            .map(|line| (line.level, &line.fields))
            .collect();
        assert!(
            leaks.is_empty(),
            "token-endpoint body reached logs: {leaks:?}"
        );
    }

    #[test]
    fn token_failure_warns_with_upstream_status() {
        let (_, lines) = session_welcome_over_failing_token_endpoint();

        let session_warns: Vec<_> = forge_test_support::log_capture::forge_lines(&lines)
            .into_iter()
            .filter(|line| {
                line.level == tracing::Level::WARN
                    && line.target.ends_with("chat::session::subscription_pass")
            })
            .collect();

        assert!(
            session_warns
                .iter()
                .any(|line| line.field("status") == Some("503")),
            "got {:?}",
            session_warns.iter().map(|l| &l.fields).collect::<Vec<_>>()
        );
    }

    #[rstest]
    #[case::no_credential_left(Arc::new(MockCreds::empty()), Verdict::ReauthRequired)]
    #[case::storage_failure(Arc::new(FailingCreds), Verdict::TokenUnavailable)]
    #[tokio::test]
    async fn pass_verdict_follows_credential_load(
        #[case] repo: Arc<dyn forge_storage::CredentialsRepo>,
        #[case] expected: Verdict,
    ) {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let mut session = session_over_creds(&bus, repo);

        assert_eq!(welcome_verdict(&mut session).await, expected);
    }

    #[rstest]
    #[case::minimum(
        serde_json::json!({ "id": "s", "keepalive_timeout_seconds": 10 }),
        Duration::from_secs(10) + crate::config::KEEPALIVE_GRACE
    )]
    #[case::typical(
        serde_json::json!({ "id": "s", "keepalive_timeout_seconds": 30 }),
        Duration::from_secs(30) + crate::config::KEEPALIVE_GRACE
    )]
    #[case::maximum(
        serde_json::json!({ "id": "s", "keepalive_timeout_seconds": 600 }),
        Duration::from_secs(600) + crate::config::KEEPALIVE_GRACE
    )]
    #[case::absent(serde_json::json!({ "id": "s" }), crate::config::KEEPALIVE_TIMEOUT)]
    #[case::null(
        serde_json::json!({ "id": "s", "keepalive_timeout_seconds": null }),
        crate::config::KEEPALIVE_TIMEOUT
    )]
    #[tokio::test]
    async fn sets_keepalive_timeout_to_value_plus_grace(
        #[case] welcome_session: serde_json::Value,
        #[case] expected: Duration,
    ) {
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let mut session = session_over_creds(&bus, Arc::new(MockCreds::with_identity()));

        let action = session
            .handle_frame(&welcome_frame_with(welcome_session), &mut None)
            .await;

        assert!(matches!(action, FrameAction::Subscribe(_)));
        assert_eq!(session.keepalive_timeout, expected);
    }

    #[rstest]
    #[case::zero(0)]
    #[case::below_minimum(9)]
    #[case::above_maximum(601)]
    #[case::u64_max(u64::MAX)]
    #[tokio::test]
    async fn keeps_current_timeout_for_keepalive_out_of_range(#[case] seconds: u64) {
        let current = Duration::from_secs(45);
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let mut session = session_over_creds(&bus, Arc::new(MockCreds::with_identity()));
        session.keepalive_timeout = current;

        let action = session
            .handle_frame(
                &welcome_frame_with(
                    serde_json::json!({ "id": "s", "keepalive_timeout_seconds": seconds }),
                ),
                &mut None,
            )
            .await;

        assert!(matches!(action, FrameAction::Subscribe(_)));
        assert_eq!(session.keepalive_timeout, current);
    }

    #[tokio::test]
    async fn subscribes_welcomed_session_on_api_override() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path(EVENTSUB_SUBSCRIPTIONS_PATH))
            .respond_with(
                wiremock::ResponseTemplate::new(reqwest::StatusCode::ACCEPTED).set_body_json(
                    serde_json::json!({
                        "data": [{ "id": "sub-1", "type": "generic", "condition": {} }]
                    }),
                ),
            )
            .mount(&server)
            .await;
        let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
        let endpoints = crate::test_support::endpoints_with(&[
            (crate::endpoint_surfaces::TWITCH_API, &server.uri()),
            (
                crate::endpoint_surfaces::TWITCH_EVENTSUB_SOCKET,
                "ws://127.0.0.1:1",
            ),
        ]);
        let (mut session, _state_rx, _shutdown_tx) =
            session_with(&bus, Arc::new(MockCreds::with_identity()), endpoints);

        let mut session_id = None;
        if let FrameAction::Subscribe(pass) = session
            .handle_frame(SESSION_WELCOME_FRAME, &mut session_id)
            .await
        {
            pass.await;
        }

        let requests = server.received_requests().await.unwrap();
        assert!(
            requests.iter().any(|request| {
                request.url.path() == EVENTSUB_SUBSCRIPTIONS_PATH
                    && serde_json::from_slice::<serde_json::Value>(&request.body).is_ok_and(
                        |body| body["transport"]["session_id"].as_str() == Some("sess-123"),
                    )
            }),
            "subscription creation for the welcomed session must reach the TwitchApi override; \
                 got {} request(s)",
            requests.len()
        );
    }
}

const FAKE_WAIT: Duration = Duration::from_secs(30);

async fn within_hang_guard<T>(
    bound: Duration,
    work: impl Future<Output = T>,
) -> Result<T, Duration> {
    tokio::time::timeout(bound, work).await.map_err(|_| bound)
}
const CHAT_MESSAGE_KIND: &str = "twitch.channel.chat.message";

enum PeerCommand {
    Text(String),
    Ping,
    Close,
}

struct Peer {
    commands: mpsc::UnboundedSender<PeerCommand>,
    closed: oneshot::Receiver<()>,
    pongs: mpsc::UnboundedReceiver<()>,
}

impl Peer {
    fn send(&self, frame: String) {
        self.commands
            .send(PeerCommand::Text(frame))
            .expect("the fake socket must outlive the frames the test sends");
    }

    fn close(&self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self.commands.send(PeerCommand::Close);
    }

    async fn wait_until_forge_read_everything(&mut self) {
        self.commands
            .send(PeerCommand::Ping)
            .expect("the fake socket must outlive the barrier");
        let answered = within_hang_guard(FAKE_WAIT, self.pongs.recv()).await;
        assert!(
            answered.is_ok_and(|pong| pong.is_some()),
            "forge must keep reading its socket"
        );
    }

    fn closed_by_forge(&mut self) -> bool {
        self.closed.try_recv().is_ok()
    }

    async fn wait_closed_by_forge(&mut self) -> bool {
        within_hang_guard(FAKE_WAIT, &mut self.closed)
            .await
            .is_ok_and(|closed| closed.is_ok())
    }
}

struct FakeEventSub {
    url: String,
    peers: mpsc::UnboundedReceiver<Peer>,
}

impl FakeEventSub {
    async fn bind() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (peer_tx, peers) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(socket) = tokio_tungstenite::accept_async(stream).await else {
                    continue;
                };
                let (commands, command_rx) = mpsc::unbounded_channel();
                let (closed_tx, closed) = oneshot::channel();
                let (pong_tx, pongs) = mpsc::unbounded_channel();
                let peer = Peer {
                    commands,
                    closed,
                    pongs,
                };
                if peer_tx.send(peer).is_err() {
                    return;
                }
                tokio::spawn(serve_peer(socket, command_rx, closed_tx, pong_tx));
            }
        });
        Self { url, peers }
    }

    async fn accept(&mut self) -> Peer {
        within_hang_guard(FAKE_WAIT, self.peers.recv())
            .await
            .expect("forge must dial this socket")
            .expect("the accept loop must outlive the test")
    }

    fn no_dial_pending(&mut self) -> bool {
        matches!(self.peers.try_recv(), Err(mpsc::error::TryRecvError::Empty))
    }
}

async fn serve_peer(
    socket: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    mut commands: mpsc::UnboundedReceiver<PeerCommand>,
    closed: oneshot::Sender<()>,
    pongs: mpsc::UnboundedSender<()>,
) {
    use futures_util::SinkExt;
    let mut closed = Some(closed);
    let (mut sink, mut source) = socket.split();
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(PeerCommand::Text(frame)) => {
                    if sink.send(Message::Text(frame.into())).await.is_err() {
                        return;
                    }
                }
                Some(PeerCommand::Ping) => {
                    if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                        return;
                    }
                }
                Some(PeerCommand::Close) | None => {
                    #[expect(clippy::let_underscore_must_use, reason = "a failed close does not affect the scenario")]
                    let _ = sink.close().await;
                    return;
                }
            },
            frame = source.next() => match frame {
                Some(Ok(Message::Close(_))) | None => {
                    if let Some(closed) = closed.take() {
                        #[expect(clippy::let_underscore_must_use, reason = "the receiver may already be gone")]
                        let _ = closed.send(());
                    }
                    return;
                }
                Some(Err(_)) => return,
                Some(Ok(Message::Pong(_))) => {
                    #[expect(clippy::let_underscore_must_use, reason = "the receiver may already be gone")]
                    let _ = pongs.send(());
                }
                Some(Ok(_)) => {}
            },
        }
    }
}

fn unreachable_ws_url() -> String {
    "ws://127.0.0.1:0".to_owned()
}

struct RunningSession {
    bus: Arc<EventChannel>,
    state: watch::Receiver<ChatSessionState>,
    task: tokio::task::JoinHandle<()>,
    _shutdown: oneshot::Sender<()>,
}

impl Drop for RunningSession {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn spawn_session(socket_url: &str, api_url: &str) -> RunningSession {
    spawn_session_timed(socket_url, api_url, ChatTiming::default())
}

fn spawn_session_timed(socket_url: &str, api_url: &str, timing: ChatTiming) -> RunningSession {
    let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
    let endpoints = crate::test_support::endpoints_with(&[
        (crate::endpoint_surfaces::TWITCH_API, api_url),
        (crate::endpoint_surfaces::TWITCH_EVENTSUB_SOCKET, socket_url),
    ]);
    let (session, state, shutdown) = session_with_config(
        &bus,
        Arc::new(MockCreds::with_identity()),
        ChatSessionConfig {
            timing,
            ..session_config(endpoints)
        },
    );
    RunningSession {
        bus,
        state,
        task: tokio::spawn(session.run()),
        _shutdown: shutdown,
    }
}

fn welcome_frame(session_id: &str) -> String {
    serde_json::json!({
        "metadata": {
            "message_type": "session_welcome",
            "message_id": format!("welcome-{session_id}"),
        },
        "payload": { "session": { "id": session_id, "reconnect_url": null } },
    })
    .to_string()
}

fn reconnect_frame(reconnect_url: &str) -> String {
    serde_json::json!({
        "metadata": { "message_type": "session_reconnect", "message_id": "reconnect" },
        "payload": { "session": { "id": "sess-1", "reconnect_url": reconnect_url } },
    })
    .to_string()
}

fn reconnect_frame_without_url() -> String {
    serde_json::json!({
        "metadata": { "message_type": "session_reconnect", "message_id": "reconnect-no-url" },
        "payload": { "session": { "id": "sess-1", "reconnect_url": null } },
    })
    .to_string()
}

fn chat_frame(message_id: &str, text: &str) -> String {
    serde_json::json!({
        "metadata": {
            "message_type": "notification",
            "message_id": message_id,
            "subscription_type": "channel.chat.message",
        },
        "payload": { "event": {
            "broadcaster_user_login": "streamer",
            "chatter_user_id": "42",
            "chatter_user_login": "viewer",
            "message": { "text": text },
        }},
    })
    .to_string()
}

async fn next_event(events: &mut EventSubscription, kind: &str) -> Event {
    let found = within_hang_guard(FAKE_WAIT, async {
        loop {
            let event = events.recv().await.expect("the bus must stay open");
            if event.kind == kind {
                return event;
            }
        }
    })
    .await;

    assert!(
        found.is_ok(),
        "no {kind} event arrived within {FAKE_WAIT:?}"
    );
    found.expect("asserted just above")
}

async fn next_chat_text(events: &mut EventSubscription) -> String {
    next_event(events, CHAT_MESSAGE_KIND).await.payload["message"]
        .as_str()
        .expect("a chat event must carry its message text")
        .to_owned()
}

async fn kinds_until_chat(events: &mut EventSubscription, text: &str) -> Vec<String> {
    let mut kinds = Vec::new();
    let arrived = within_hang_guard(FAKE_WAIT, async {
        loop {
            let event = events.recv().await.expect("the bus must stay open");
            let awaited =
                event.kind == CHAT_MESSAGE_KIND && event.payload["message"].as_str() == Some(text);
            kinds.push(event.kind);
            if awaited {
                return;
            }
        }
    })
    .await;

    assert!(
        arrived.is_ok(),
        "the chat message {text:?} never arrived; saw {kinds:?}"
    );
    kinds
}

async fn chat_texts_until(events: &mut EventSubscription, last: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let arrived = within_hang_guard(FAKE_WAIT, async {
        loop {
            let event = events.recv().await.expect("the bus must stay open");
            if event.kind != CHAT_MESSAGE_KIND {
                continue;
            }
            let text = event.payload["message"]
                .as_str()
                .expect("a chat event must carry its message text")
                .to_owned();
            let awaited = text == last;
            texts.push(text);
            if awaited {
                return;
            }
        }
    })
    .await;

    assert!(
        arrived.is_ok(),
        "the chat message {last:?} never arrived; saw {texts:?}"
    );
    texts
}

async fn next_retry_attempt(state: &mut watch::Receiver<ChatSessionState>) -> u8 {
    let reported = within_hang_guard(FAKE_WAIT, async {
        loop {
            state
                .changed()
                .await
                .expect("the session task must outlive the state it reports");
            if let ChatSessionState::Reconnecting { attempt } = *state.borrow_and_update() {
                return attempt;
            }
        }
    })
    .await;

    reported.expect("the session must report a retry after its socket drops")
}

async fn connection_states_until(
    events: &mut EventSubscription,
    last: ConnectionState,
) -> Vec<ConnectionState> {
    let mut states = Vec::new();
    let arrived = within_hang_guard(FAKE_WAIT, async {
        loop {
            let event = events.recv().await.expect("the bus must stay open");
            if event.kind != PlatformConnectionChanged::KIND {
                continue;
            }
            let state: ConnectionState = serde_json::from_value(event.payload["state"].clone())
                .expect("a connection-state event must carry a known state");
            states.push(state);
            if state == last {
                return;
            }
        }
    })
    .await;

    assert!(
        arrived.is_ok(),
        "the session never reported {last:?}; saw {states:?}"
    );
    states
}

fn subscription_accepted() -> wiremock::ResponseTemplate {
    wiremock::ResponseTemplate::new(reqwest::StatusCode::ACCEPTED.as_u16()).set_body_json(
        serde_json::json!({
            "data": [{ "id": "sub-1", "type": "generic", "condition": {} }]
        }),
    )
}

async fn eventsub_api() -> wiremock::MockServer {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path(EVENTSUB_SUBSCRIPTIONS_PATH))
        .respond_with(subscription_accepted())
        .mount(&server)
        .await;
    server
}

async fn eventsub_api_accepting_only(live_kinds: &[&str]) -> wiremock::MockServer {
    let server = wiremock::MockServer::start().await;
    for kind in live_kinds {
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path(EVENTSUB_SUBSCRIPTIONS_PATH))
            .and(wiremock::matchers::body_string_contains(format!(
                r#""type":"{kind}""#
            )))
            .respond_with(subscription_accepted())
            .with_priority(1)
            .mount(&server)
            .await;
    }
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path(EVENTSUB_SUBSCRIPTIONS_PATH))
        .respond_with(wiremock::ResponseTemplate::new(
            reqwest::StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
        ))
        .mount(&server)
        .await;
    server
}

async fn subscription_posts(server: &wiremock::MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.url.path() == EVENTSUB_SUBSCRIPTIONS_PATH)
        .count()
}

struct Live {
    api: wiremock::MockServer,
    base: FakeEventSub,
    session: RunningSession,
    tracker: SubscriptionTracker,
    events: EventSubscription,
    predecessor: Peer,
}

async fn live_session() -> Live {
    let api = eventsub_api().await;
    let mut base = FakeEventSub::bind().await;
    let (session, tracker) = spawn_tracked_session(&base.url, &api.uri());
    let mut events = session.bus.subscribe();
    let predecessor = base.accept().await;

    predecessor.send(welcome_frame("sess-1"));
    predecessor.send(chat_frame("first", "before any reconnect"));
    assert_eq!(
        next_chat_text(&mut events).await,
        "before any reconnect",
        "the first session must be delivering chat before a test drives a reconnect"
    );

    Live {
        api,
        base,
        session,
        tracker,
        events,
        predecessor,
    }
}

async fn overlapping_session() -> (Live, FakeEventSub, Peer) {
    let live = live_session().await;
    let mut successor_socket = FakeEventSub::bind().await;

    live.predecessor
        .send(reconnect_frame(&successor_socket.url));
    let successor = successor_socket.accept().await;

    (live, successor_socket, successor)
}

enum SuccessorFailure {
    DialRefused,
    ClosedBeforeWelcome,
}

const BUFFERED_OVERLAP_FRAMES: usize = 8;

mod handover {
    use rstest::rstest;

    use super::*;

    #[tokio::test]
    async fn successor_runs_no_second_subscription_pass() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;
        let first_pass = subscription_posts(&live.api).await;
        assert!(first_pass > 0, "the first session must have subscribed");

        successor.send(welcome_frame("sess-2"));
        successor.send(chat_frame("after", "on the successor"));
        assert_eq!(next_chat_text(&mut live.events).await, "on the successor");

        assert_eq!(
            subscription_posts(&live.api).await,
            first_pass,
            "the successor inherits the predecessor's subscriptions, so a second pass is only \
                 one HTTP 409 per topic"
        );
    }

    #[tokio::test]
    async fn predecessor_delivers_until_successor_welcomes() {
        let (mut live, _successor_socket, _successor) = overlapping_session().await;

        live.predecessor
            .send(chat_frame("overlap", "sent during the overlap"));

        assert_eq!(
            (
                next_chat_text(&mut live.events).await,
                live.predecessor.closed_by_forge()
            ),
            ("sent during the overlap".to_owned(), false)
        );
    }

    #[tokio::test]
    async fn predecessor_closes_when_successor_welcomes() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;

        successor.send(welcome_frame("sess-2"));

        assert!(live.predecessor.wait_closed_by_forge().await);
    }

    async fn session_after_failed_successor(failure: SuccessorFailure) -> Live {
        let live = live_session().await;
        match failure {
            SuccessorFailure::DialRefused => {
                live.predecessor
                    .send(reconnect_frame(&unreachable_ws_url()));
            }
            SuccessorFailure::ClosedBeforeWelcome => {
                let mut successor_socket = FakeEventSub::bind().await;
                live.predecessor
                    .send(reconnect_frame(&successor_socket.url));
                successor_socket.accept().await.close();
            }
        }
        live
    }

    #[rstest]
    #[case::dial_refused(SuccessorFailure::DialRefused)]
    #[case::closed_before_welcome(SuccessorFailure::ClosedBeforeWelcome)]
    #[tokio::test]
    async fn failed_successor_keeps_predecessor_delivering(#[case] failure: SuccessorFailure) {
        let mut live = session_after_failed_successor(failure).await;

        live.predecessor.send(chat_frame(
            "after-failure",
            "the predecessor still delivers",
        ));

        assert_eq!(
            next_chat_text(&mut live.events).await,
            "the predecessor still delivers"
        );
    }

    #[rstest]
    #[case::dial_refused(SuccessorFailure::DialRefused)]
    #[case::closed_before_welcome(SuccessorFailure::ClosedBeforeWelcome)]
    #[tokio::test]
    async fn predecessor_loss_after_failed_successor_redials_base(
        #[case] failure: SuccessorFailure,
    ) {
        let mut live = session_after_failed_successor(failure).await;
        live.predecessor.send(chat_frame(
            "after-failure",
            "the predecessor still delivers",
        ));
        next_chat_text(&mut live.events).await;

        live.predecessor.close();
        let fresh = live.base.accept().await;
        fresh.send(welcome_frame("sess-2"));
        fresh.send(chat_frame("fresh", "the replacement session"));

        assert_eq!(
            next_chat_text(&mut live.events).await,
            "the replacement session"
        );
    }

    #[tokio::test]
    async fn repeated_notification_counts_once() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;
        let pass_started = within_hang_guard(FAKE_WAIT, async {
            while live.tracker.snapshot().is_empty() {
                tokio::task::yield_now().await;
            }
        });
        assert!(
            pass_started.await.is_ok(),
            "the pass must record its topics"
        );
        let chat_count = |tracker: &SubscriptionTracker| {
            tracker
                .event_counts()
                .get(crate::vocabulary::topics::CHANNEL_CHAT_MESSAGE)
                .copied()
        };
        live.predecessor.send(chat_frame("dup", "delivered twice"));
        assert_eq!(next_chat_text(&mut live.events).await, "delivered twice");
        let counted = chat_count(&live.tracker).expect("the notification was counted");

        successor.send(welcome_frame("sess-2"));
        successor.send(chat_frame("dup", "delivered twice"));
        successor.send(chat_frame("next", "the one after"));
        assert_eq!(next_chat_text(&mut live.events).await, "the one after");

        assert_eq!(
            chat_count(&live.tracker),
            Some(counted + 1),
            "the resend must not count, the next notification must"
        );
    }

    #[tokio::test]
    async fn successor_loss_redials_base_with_full_pass() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;
        successor.send(welcome_frame("sess-2"));
        successor.send(chat_frame("after", "on the successor"));
        assert_eq!(next_chat_text(&mut live.events).await, "on the successor");
        let posts_before = subscription_posts(&live.api).await;

        successor.close();

        let fresh = live.base.accept().await;
        fresh.send(welcome_frame("sess-3"));
        fresh.send(chat_frame("fresh", "the replacement session"));
        assert_eq!(
            next_chat_text(&mut live.events).await,
            "the replacement session"
        );
        assert!(
            subscription_posts(&live.api).await > posts_before,
            "a session Twitch did not hand the subscriptions to must run a full pass"
        );
    }

    #[test]
    fn failed_successor_dial_logs_no_reconnect_url() {
        const RECONNECT_TOKEN: &str = "RECONNECT_TOKEN_SENTINEL_q4";
        let (_, lines) =
            forge_test_support::log_capture::capture_blocking(tracing::Level::TRACE, async {
                let mut live = live_session().await;
                let dead = unreachable_ws_url();
                live.predecessor.send(reconnect_frame(&format!(
                    "{dead}/?reconnect_token={RECONNECT_TOKEN}"
                )));
                live.predecessor.close();
                live.base.accept().await;
            });

        let forge_lines = forge_test_support::log_capture::forge_lines(&lines);
        assert!(
            forge_lines
                .iter()
                .any(|line| line.message() == "successor eventsub connection failed"),
            "the fixture must have driven the failing dial it exists to inspect"
        );
        for line in forge_lines {
            assert!(
                !line.mentions(RECONNECT_TOKEN),
                "the reconnect URL reached a {} line: {:?}",
                line.level,
                line.fields
            );
        }
    }

    #[tokio::test]
    async fn ignores_repeated_reconnect_while_successor_dials() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;
        let mut second_socket = FakeEventSub::bind().await;

        live.predecessor.send(reconnect_frame(&second_socket.url));
        successor.send(welcome_frame("sess-2"));
        successor.send(chat_frame("after", "on the first successor"));

        assert_eq!(
            next_chat_text(&mut live.events).await,
            "on the first successor",
            "the dial already in flight must stay the one the session adopts"
        );
        assert!(
            second_socket.no_dial_pending(),
            "a reconnect arriving while a successor dials must not open a second connection"
        );
    }

    #[tokio::test]
    async fn never_dials_reconnect_outside_endpoint() {
        let mut live = live_session().await;
        let mut foreign = FakeEventSub::bind().await;
        let foreign_url = foreign.url.replace("127.0.0.1", "localhost");
        let mut successor_socket = FakeEventSub::bind().await;

        live.predecessor.send(reconnect_frame(&foreign_url));
        live.predecessor
            .send(reconnect_frame(&successor_socket.url));
        let successor = successor_socket.accept().await;
        successor.send(welcome_frame("sess-2"));
        successor.send(chat_frame("after", "on the trusted successor"));

        assert_eq!(
            next_chat_text(&mut live.events).await,
            "on the trusted successor",
            "a refused reconnect must leave the session free to follow the next trusted one"
        );
        assert!(
            foreign.no_dial_pending(),
            "a reconnect URL outside the configured endpoint must never be dialed"
        );
    }

    #[tokio::test]
    async fn keeps_connected_state() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;
        assert_eq!(
            *live.session.state.borrow_and_update(),
            ChatSessionState::Connected
        );

        successor.send(welcome_frame("sess-2"));
        successor.send(chat_frame("after", "on the successor"));
        let kinds = kinds_until_chat(&mut live.events, "on the successor").await;

        assert!(
            !kinds
                .iter()
                .any(|kind| kind == PlatformConnectionChanged::KIND),
            "moving to the successor is invisible to a connected viewer, so it must publish no \
                 connection-state event; saw {kinds:?}"
        );
        assert!(
            !live.session.state.has_changed().unwrap(),
            "the switchover must not blip the connection state"
        );
    }

    #[tokio::test]
    async fn buffered_predecessor_frames_publish_once() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;
        let buffered: Vec<String> = (0..BUFFERED_OVERLAP_FRAMES)
            .map(|n| format!("buffered {n}"))
            .collect();

        for (n, text) in buffered.iter().enumerate() {
            live.predecessor
                .send(chat_frame(&format!("buffered-{n}"), text));
        }
        successor.send(welcome_frame("sess-2"));
        successor.send(chat_frame("buffered-0", &buffered[0]));
        successor.send(chat_frame("after", "on the successor"));

        let expected: Vec<String> = buffered
            .iter()
            .cloned()
            .chain(std::iter::once("on the successor".to_owned()))
            .collect();
        assert_eq!(
            chat_texts_until(&mut live.events, "on the successor").await,
            expected,
            "frames the predecessor delivered before the successor welcomed must survive the \
                 switchover, and Twitch's resend of one of them on the successor must not repeat it"
        );
    }

    #[tokio::test]
    async fn buffered_predecessor_disconnect_ends_session() {
        let (mut live, _successor_socket, successor) = overlapping_session().await;

        let ahead: Vec<String> = (0..BUFFERED_OVERLAP_FRAMES)
            .map(|n| format!("ahead {n}"))
            .collect();

        for (n, text) in ahead.iter().enumerate() {
            live.predecessor
                .send(chat_frame(&format!("ahead-{n}"), text));
        }
        live.predecessor.send(reconnect_frame_without_url());
        successor.send(welcome_frame("sess-2"));

        let fresh = live.base.accept().await;
        fresh.send(welcome_frame("sess-3"));
        fresh.send(chat_frame("fresh", "the replacement session"));

        let expected: Vec<String> = ahead
            .iter()
            .cloned()
            .chain(std::iter::once("the replacement session".to_owned()))
            .collect();
        assert_eq!(
            chat_texts_until(&mut live.events, "the replacement session").await,
            expected,
            "a disconnect the predecessor buffered must end the session rather than retire with \
                 the socket that carried it, and the frames queued ahead of it must publish first"
        );
    }
}

mod retry_count {
    use super::*;

    #[tokio::test]
    async fn restarts_after_subscribed_session() {
        let mut live = live_session().await;

        live.predecessor.close();
        assert_eq!(
            next_retry_attempt(&mut live.session.state).await,
            1,
            "the first dial owns `Connecting`, so the drop after it retries as attempt one"
        );

        let second = live.base.accept().await;
        second.send(welcome_frame("sess-2"));
        second.send(chat_frame("second", "on the second session"));
        assert_eq!(
            next_chat_text(&mut live.events).await,
            "on the second session"
        );

        second.close();
        assert_eq!(
            next_retry_attempt(&mut live.session.state).await,
            1,
            "a session that welcomed and subscribed proves the endpoint healthy, so the drop \
                 after it must retry from the same attempt as the very first drop"
        );
    }

    #[tokio::test]
    async fn keeps_growing_while_every_topic_fails() {
        let api = eventsub_api_accepting_only(&[]).await;
        let mut base = FakeEventSub::bind().await;
        let mut session = spawn_session(&base.url, &api.uri());

        let first = base.accept().await;
        first.send(welcome_frame("sess-1"));
        assert_eq!(next_retry_attempt(&mut session.state).await, 1);

        let second = base.accept().await;
        second.send(welcome_frame("sess-2"));
        assert_eq!(
            next_retry_attempt(&mut session.state).await,
            2,
            "a welcome that subscribed to nothing is no proof of a healthy endpoint, so the \
                 retry count must keep climbing instead of restarting"
        );
    }
}

mod topic_failure {
    use super::*;

    #[tokio::test]
    async fn never_connected_when_every_topic_fails() {
        let api = eventsub_api_accepting_only(&[]).await;
        let mut base = FakeEventSub::bind().await;
        let session = spawn_session(&base.url, &api.uri());
        let mut events = session.bus.subscribe();
        let welcomed = base.accept().await;

        welcomed.send(welcome_frame("sess-1"));

        let states = connection_states_until(&mut events, ConnectionState::Reconnecting).await;
        assert!(
            !states.contains(&ConnectionState::Connected),
            "a socket holding no subscription receives nothing but keepalives, so claiming \
                 Connected would light the health dot on a dead session; saw {states:?}"
        );
    }

    #[tokio::test]
    async fn connects_with_one_live_topic_among_failures() {
        let api = eventsub_api_accepting_only(&["channel.chat.message"]).await;
        let mut base = FakeEventSub::bind().await;
        let session = spawn_session(&base.url, &api.uri());
        let mut events = session.bus.subscribe();
        let welcomed = base.accept().await;

        welcomed.send(welcome_frame("sess-1"));

        let states = connection_states_until(&mut events, ConnectionState::Connected).await;
        assert!(
            !states.contains(&ConnectionState::Reconnecting),
            "one live topic is a healthy session, so it must connect without being retired and \
                 redialled first; saw {states:?}"
        );
    }
}

struct HeldHttpEndpoint {
    url: String,
    requests: mpsc::UnboundedReceiver<()>,
    gate: watch::Sender<bool>,
}

impl HeldHttpEndpoint {
    async fn bind() -> Self {
        Self::bind_answering(
            reqwest::StatusCode::ACCEPTED,
            serde_json::json!({
                "data": [{ "id": "sub-1", "type": "generic", "condition": {} }]
            })
            .to_string(),
        )
        .await
    }

    async fn bind_answering(status: reqwest::StatusCode, body: String) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (gate, released) = watch::channel(false);
        let (request_tx, requests) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer_once_released(
                    stream,
                    status,
                    body.clone(),
                    released.clone(),
                    request_tx.clone(),
                ));
            }
        });
        Self {
            url,
            requests,
            gate,
        }
    }

    fn ws_url(&self) -> String {
        self.url.replacen("http://", "ws://", 1)
    }

    async fn wait_for_a_request(&mut self) {
        let arrived = within_hang_guard(FAKE_WAIT, self.requests.recv()).await;
        assert!(
            arrived.is_ok_and(|request| request.is_some()),
            "forge must send a request to this endpoint"
        );
    }

    fn release(&self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self.gate.send(true);
    }
}

async fn answer_once_released(
    mut stream: tokio::net::TcpStream,
    status: reqwest::StatusCode,
    body: String,
    mut released: watch::Receiver<bool>,
    requests: mpsc::UnboundedSender<()>,
) {
    use tokio::io::AsyncWriteExt;
    let response = format!(
        "HTTP/1.1 {} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        status.as_u16(),
        status.canonical_reason().unwrap_or_default(),
        body.len()
    );
    let mut buffered = Vec::new();
    while let Some(request_len) = read_one_request(&mut stream, &mut buffered).await {
        buffered.drain(..request_len);
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = requests.send(());
        if released.wait_for(|open| *open).await.is_err()
            || stream.write_all(response.as_bytes()).await.is_err()
        {
            return;
        }
    }
}

async fn read_one_request(
    stream: &mut tokio::net::TcpStream,
    buffered: &mut Vec<u8>,
) -> Option<usize> {
    use tokio::io::AsyncReadExt;
    const HEAD_END: &[u8] = b"\r\n\r\n";
    loop {
        if let Some(head_len) = buffered
            .windows(HEAD_END.len())
            .position(|window| window == HEAD_END)
        {
            let head = String::from_utf8_lossy(&buffered[..head_len]).to_ascii_lowercase();
            let body_len = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let request_len = head_len + HEAD_END.len() + body_len;
            if buffered.len() >= request_len {
                return Some(request_len);
            }
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(read) => buffered.extend_from_slice(&chunk[..read]),
        }
    }
}

impl RecordingBus {
    fn chat_texts(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| event.kind == CHAT_MESSAGE_KIND)
            .filter_map(|event| event.payload["message"].as_str().map(str::to_owned))
            .collect()
    }

    fn kinds_published(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .map(|event| event.kind.clone())
            .collect()
    }

    fn connected_and_chat_timeline(&self) -> Vec<String> {
        let connected = serde_json::json!(ConnectionState::Connected);
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event.kind.as_str() {
                PlatformConnectionChanged::KIND if event.payload["state"] == connected => {
                    Some("connected".to_owned())
                }
                CHAT_MESSAGE_KIND => event.payload["message"].as_str().map(str::to_owned),
                _ => None,
            })
            .collect()
    }

    async fn wait_until(&self, what: &str, reached: impl Fn(&Self) -> bool) {
        let arrived = within_hang_guard(FAKE_WAIT, async {
            while !reached(self) {
                self.published.notified().await;
            }
        })
        .await;
        assert!(arrived.is_ok(), "{what} never arrived");
    }

    async fn chat_texts_until(&self, last: &str) -> Vec<String> {
        self.wait_until(&format!("the chat message {last:?}"), |bus| {
            bus.chat_texts().iter().any(|text| text == last)
        })
        .await;
        self.chat_texts()
    }
}

fn session_over(
    publisher: Arc<dyn EventPublisher>,
    repo: Arc<dyn forge_storage::CredentialsRepo>,
    oauth_base: Option<String>,
    tracker: SubscriptionTracker,
    endpoints: PlatformEndpoints,
) -> (
    ChatSession,
    watch::Receiver<ChatSessionState>,
    oneshot::Sender<()>,
) {
    let manager = match oauth_base {
        Some(oauth_base) => TwitchCredentialsManager::new(
            crate::test_support::oauth_client_at(&oauth_base, "client"),
            repo,
        ),
        None => TwitchCredentialsManager::new(
            crate::test_support::unreachable_oauth_client("client"),
            repo,
        ),
    };
    ChatSession::new(
        Arc::new(manager),
        helix_over(&endpoints, Arc::clone(&publisher)),
        session_config(endpoints),
        publisher,
        tracker,
        TwitchLifecycle::new(),
    )
}

fn socket_and_api(socket_url: &str, api_url: &str) -> PlatformEndpoints {
    crate::test_support::endpoints_with(&[
        (crate::endpoint_surfaces::TWITCH_API, api_url),
        (crate::endpoint_surfaces::TWITCH_EVENTSUB_SOCKET, socket_url),
    ])
}

fn chat_over(socket_url: &str, api_url: &str) -> (crate::chat::TwitchChat, Arc<EventChannel>) {
    chat_over_timed(socket_url, api_url, ChatTiming::default())
}

fn chat_over_timed(
    socket_url: &str,
    api_url: &str,
    timing: ChatTiming,
) -> (crate::chat::TwitchChat, Arc<EventChannel>) {
    let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
    let manager = Arc::new(TwitchCredentialsManager::new(
        crate::test_support::unreachable_oauth_client("client"),
        Arc::new(MockCreds::with_identity()),
    ));
    let endpoints = socket_and_api(socket_url, api_url);
    let chat = crate::chat::TwitchChat::new(
        manager,
        helix_over(&endpoints, bus.clone()),
        ChatSessionConfig {
            timing,
            ..session_config(endpoints)
        },
        bus.clone(),
        SubscriptionTracker::default(),
        TwitchLifecycle::new(),
    );
    (chat, bus)
}

async fn live_handle(
    base: &mut FakeEventSub,
    api: &wiremock::MockServer,
) -> (crate::chat::TwitchChatHandle, Peer, EventSubscription) {
    let (chat, bus) = chat_over(&base.url, &api.uri());
    let mut events = bus.subscribe();
    let handle = chat.start();
    let peer = base.accept().await;
    peer.send(welcome_frame("sess-1"));
    peer.send(chat_frame("first", "on the live session"));
    assert_eq!(next_chat_text(&mut events).await, "on the live session");
    (handle, peer, events)
}

const ABORTED_AFTER_THE_GRACE: &str = "did not stop within the grace period";

struct StoreSignallingRepo {
    inner: Arc<forge_storage::test_support::MemoryCredentials>,
    stored: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl forge_storage::CredentialsRepo for StoreSignallingRepo {
    async fn store(
        &self,
        id: &forge_storage::CredentialId,
        plaintext: &str,
    ) -> Result<(), forge_storage::StorageError> {
        let stored = self.inner.store(id, plaintext).await;
        self.stored.notify_one();
        stored
    }

    async fn load(
        &self,
        id: &forge_storage::CredentialId,
    ) -> Result<Option<String>, forge_storage::StorageError> {
        self.inner.load(id).await
    }

    async fn delete(
        &self,
        id: &forge_storage::CredentialId,
    ) -> Result<bool, forge_storage::StorageError> {
        self.inner.delete(id).await
    }

    async fn list_ids(
        &self,
    ) -> Result<Vec<forge_storage::CredentialId>, forge_storage::StorageError> {
        self.inner.list_ids().await
    }

    async fn last_refresh(
        &self,
        id: &forge_storage::CredentialId,
    ) -> Result<Option<time::OffsetDateTime>, forge_storage::StorageError> {
        self.inner.last_refresh(id).await
    }

    async fn mark_refreshed(
        &self,
        id: &forge_storage::CredentialId,
    ) -> Result<(), forge_storage::StorageError> {
        self.inner.mark_refreshed(id).await
    }
}

const ROTATED_ACCESS_TOKEN: &str = "access_rotated_during_shutdown";
const NEVER_REACHED_GRACE: Duration = Duration::from_secs(3600);

struct ShutDownMidRefresh {
    bus: Arc<RecordingBus>,
    state: watch::Receiver<ChatSessionState>,
    manager: Arc<TwitchCredentialsManager>,
    repo: Arc<StoreSignallingRepo>,
    token_endpoint: HeldHttpEndpoint,
    _peer: Peer,
}

async fn held_rotating_token_endpoint() -> HeldHttpEndpoint {
    HeldHttpEndpoint::bind_answering(
        reqwest::StatusCode::OK,
        serde_json::json!({
            "access_token": ROTATED_ACCESS_TOKEN,
            "refresh_token": "refresh_rotated_during_shutdown",
            "expires_in": 14400,
        })
        .to_string(),
    )
    .await
}

fn near_expiry_manager(
    token_url: &str,
) -> (Arc<TwitchCredentialsManager>, Arc<StoreSignallingRepo>) {
    let near_expiry = std::time::SystemTime::now() + Duration::from_secs(60);
    let repo = Arc::new(StoreSignallingRepo {
        inner: crate::credentials_manager::tests::seeded_repo(
            &crate::credentials_manager::tests::stub_cred(near_expiry),
        ),
        stored: tokio::sync::Notify::new(),
    });
    let manager = Arc::new(TwitchCredentialsManager::new(
        crate::test_support::oauth_client_at(token_url, "client"),
        repo.clone(),
    ));
    (manager, repo)
}

async fn shut_down_while_refreshing_the_token() -> ShutDownMidRefresh {
    let mut token_endpoint = held_rotating_token_endpoint().await;
    let mut base = FakeEventSub::bind().await;
    let (manager, repo) = near_expiry_manager(&token_endpoint.url);
    let bus = Arc::new(RecordingBus::default());
    let publisher: Arc<dyn EventPublisher> = bus.clone();
    let endpoints = socket_and_api(&base.url, &token_endpoint.url);
    let (session, state, shutdown) = ChatSession::new(
        Arc::clone(&manager),
        helix_over(&endpoints, Arc::clone(&publisher)),
        session_config(endpoints),
        publisher,
        SubscriptionTracker::default(),
        TwitchLifecycle::new(),
    );
    let handle =
        crate::chat::TwitchChatHandle::spawn(session, state.clone(), shutdown, NEVER_REACHED_GRACE);
    let peer = base.accept().await;
    peer.send(welcome_frame("sess-1"));
    token_endpoint.wait_for_a_request().await;

    let stopped = within_hang_guard(FAKE_WAIT, handle.shutdown()).await;
    assert!(
        stopped.is_ok(),
        "the held token fetch must not keep the session from stopping on request"
    );

    ShutDownMidRefresh {
        bus,
        state,
        manager,
        repo,
        token_endpoint,
        _peer: peer,
    }
}

impl RecordingBus {
    fn disconnect_flags(&self) -> Vec<Option<bool>> {
        let disconnected = serde_json::json!(ConnectionState::Disconnected);
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| {
                event.kind == PlatformConnectionChanged::KIND
                    && event.payload["state"] == disconnected
            })
            .map(|event| event.payload["expected"].as_bool())
            .collect()
    }
}

async fn next_link_announcement(events: &mut EventSubscription) -> (ConnectionState, Option<bool>) {
    within_hang_guard(FAKE_WAIT, async {
        loop {
            let event = events.recv().await.expect("the bus must stay open");
            if event.kind == PlatformConnectionChanged::KIND {
                return (
                    serde_json::from_value(event.payload["state"].clone())
                        .expect("a connection-state event must carry a known state"),
                    event.payload["expected"].as_bool(),
                );
            }
        }
    })
    .await
    .expect("the session never announced leaving connected")
}

#[derive(Debug, Clone, Copy)]
enum LeaveConnected {
    ShutdownRequested,
    TwitchClosesTheSocket,
}

mod shutdown {
    use super::*;

    #[test]
    fn closes_live_socket_before_grace() {
        let ((), lines) =
            forge_test_support::log_capture::capture_blocking(tracing::Level::WARN, async {
                let api = eventsub_api().await;
                let mut base = FakeEventSub::bind().await;
                let (handle, mut peer, _events) = live_handle(&mut base, &api).await;

                handle.shutdown().await;

                assert!(peer.wait_closed_by_forge().await);
            });

        assert!(
            !lines
                .iter()
                .any(|line| line.mentions(ABORTED_AFTER_THE_GRACE))
        );
    }

    #[tokio::test]
    async fn never_redials_after_shutdown() {
        let api = eventsub_api().await;
        let mut base = FakeEventSub::bind().await;
        let (handle, mut peer, _events) = live_handle(&mut base, &api).await;

        handle.shutdown().await;
        peer.wait_closed_by_forge().await;

        assert!(base.no_dial_pending());
    }

    #[test]
    fn ends_session_while_handshake_hangs() {
        let ((), lines) =
            forge_test_support::log_capture::capture_blocking(tracing::Level::WARN, async {
                let mut hung = HeldHttpEndpoint::bind().await;
                let (chat, bus) = chat_over(&hung.ws_url(), &hung.url);
                let mut events = bus.subscribe();
                let handle = chat.start();
                hung.wait_for_a_request().await;

                handle.shutdown().await;

                connection_states_until(&mut events, ConnectionState::Disconnected).await;
            });

        assert!(
            !lines
                .iter()
                .any(|line| line.mentions(ABORTED_AFTER_THE_GRACE)),
            "a dial that never completes must not hold the session past a shutdown request"
        );
    }

    #[tokio::test]
    async fn skips_remaining_reconnect_backoff() {
        const LONG_BACKOFF: Duration = Duration::from_secs(3_600);
        const HANG_GUARD: Duration = Duration::from_secs(20);
        let dead = unreachable_ws_url();
        let (chat, bus) = chat_over_timed(
            &dead,
            &dead.replacen("ws://", "http://", 1),
            ChatTiming {
                reconnect_backoff_base: LONG_BACKOFF,
                reconnect_backoff_cap: LONG_BACKOFF,
                shutdown_grace: LONG_BACKOFF,
                ..ChatTiming::default()
            },
        );
        let mut events = bus.subscribe();
        let handle = chat.start();
        connection_states_until(&mut events, ConnectionState::Connecting).await;

        let shut_down = tokio::time::timeout(HANG_GUARD, handle.shutdown()).await;

        assert!(
            shut_down.is_ok(),
            "a shutdown during the backoff must end the session without sleeping out the delay"
        );
    }

    #[tokio::test]
    async fn dropping_handle_closes_socket() {
        let api = eventsub_api().await;
        let mut base = FakeEventSub::bind().await;
        let (handle, mut peer, _events) = live_handle(&mut base, &api).await;

        drop(handle);

        assert!(
            peer.wait_closed_by_forge().await,
            "a session whose handle is gone can never be stopped again, so it must stop now"
        );
    }

    #[tokio::test]
    async fn stops_gracefully_during_welcome_token_fetch() {
        let stopped = shut_down_while_refreshing_the_token().await;

        assert_eq!(*stopped.state.borrow(), ChatSessionState::Disconnected);
        assert_eq!(stopped.bus.disconnect_flags(), [Some(true)]);
    }

    #[tokio::test]
    async fn drop_after_request_reports_expected_disconnect() {
        let bus = Arc::new(RecordingBus::default());
        let (session, state, shutdown) = session_over(
            bus.clone(),
            Arc::new(MockCreds::with_identity()),
            None,
            SubscriptionTracker::default(),
            crate::test_support::unreachable_twitch_endpoints(),
        );
        assert!(shutdown.send(()).is_ok());

        drop(session);

        assert_eq!(*state.borrow(), ChatSessionState::Disconnected);
        assert_eq!(bus.disconnect_flags(), [Some(true)]);
    }

    #[tokio::test]
    async fn in_flight_refresh_stores_rotated_token() {
        let stopped = shut_down_while_refreshing_the_token().await;

        stopped.token_endpoint.release();
        let stored = within_hang_guard(FAKE_WAIT, stopped.repo.stored.notified()).await;

        assert!(
            stored.is_ok(),
            "Twitch already rotated the refresh token, so the shutdown must not drop the save"
        );
        let saved = stopped.manager.load().await.unwrap().unwrap();
        assert_eq!(saved.access_token.expose(), ROTATED_ACCESS_TOKEN);
    }

    #[test]
    fn reports_disconnected_once_for_live_session() {
        let ((), lines) = forge_test_support::log_capture::capture_blocking(
            tracing::Level::WARN,
            async {
                let api = eventsub_api().await;
                let mut base = FakeEventSub::bind().await;
                let bus = Arc::new(RecordingBus::default());
                let (session, state, shutdown) = session_over(
                    bus.clone(),
                    Arc::new(MockCreds::with_identity()),
                    None,
                    SubscriptionTracker::default(),
                    socket_and_api(&base.url, &api.uri()),
                );
                let handle = crate::chat::TwitchChatHandle::spawn(
                    session,
                    state,
                    shutdown,
                    crate::config::SHUTDOWN_GRACE,
                );
                let peer = base.accept().await;
                peer.send(welcome_frame("sess-1"));
                bus.wait_until("the Connected report", |bus| {
                    bus.connected_and_chat_timeline()
                        .iter()
                        .any(|entry| entry == "connected")
                })
                .await;

                handle.shutdown().await;

                assert_eq!(
                    bus.disconnect_flags().len(),
                    1,
                    "a session that stops on request must report Disconnected once, not once per path"
                );
            },
        );

        assert!(
            !lines
                .iter()
                .any(|line| line.mentions(ABORTED_AFTER_THE_GRACE)),
            "a healthy session must end on the shutdown request, not by abort"
        );
    }
}

mod leave_connected {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::shutdown_requested(
        LeaveConnected::ShutdownRequested,
        ConnectionState::Disconnected,
        true
    )]
    #[case::twitch_closes_socket(
        LeaveConnected::TwitchClosesTheSocket,
        ConnectionState::Reconnecting,
        false
    )]
    #[tokio::test]
    async fn flags_expected_only_on_requested_shutdown(
        #[case] cause: LeaveConnected,
        #[case] want_state: ConnectionState,
        #[case] want_expected: bool,
    ) {
        let api = eventsub_api().await;
        let mut base = FakeEventSub::bind().await;
        let (handle, peer, mut events) = live_handle(&mut base, &api).await;

        let still_running = match cause {
            LeaveConnected::ShutdownRequested => {
                handle.shutdown().await;
                None
            }
            LeaveConnected::TwitchClosesTheSocket => {
                peer.close();
                Some(handle)
            }
        };

        assert_eq!(
            next_link_announcement(&mut events).await,
            (want_state, Some(want_expected))
        );
        if let Some(handle) = still_running {
            handle.shutdown().await;
        }
    }
}

mod token_refresh {
    use super::*;

    #[tokio::test]
    async fn aborted_caller_still_stores_rotated_token() {
        let mut token_endpoint = held_rotating_token_endpoint().await;
        let (manager, repo) = near_expiry_manager(&token_endpoint.url);
        let caller = tokio::spawn({
            let manager = Arc::clone(&manager);
            async move { manager.get_valid_access_token().await.is_ok() }
        });
        token_endpoint.wait_for_a_request().await;

        caller.abort();
        assert!(caller.await.is_err_and(|e| e.is_cancelled()));
        token_endpoint.release();
        let stored = within_hang_guard(FAKE_WAIT, repo.stored.notified()).await;

        assert!(stored.is_ok(), "the rotated pair must survive its caller");
        let saved = manager.load().await.unwrap().unwrap();
        assert_eq!(saved.access_token.expose(), ROTATED_ACCESS_TOKEN);
    }
}

async fn bundle_over(
    socket_url: &str,
    api_url: &str,
) -> Arc<crate::builtin::TwitchIntegrationBundle> {
    use forge_platform_core::ChatPlatform;
    let creds: Arc<dyn forge_storage::CredentialsRepo> = Arc::new(MockCreds::with_identity());
    let manager = Arc::new(TwitchCredentialsManager::new(
        crate::test_support::unreachable_oauth_client("client"),
        Arc::clone(&creds),
    ));
    let endpoints = socket_and_api(socket_url, api_url);
    let session = session_config(endpoints.clone());
    let platform = Arc::new(crate::chat_platform::TwitchPlatform::new(
        crate::config::ClientSettings {
            client_id: session.client_id.clone(),
            endpoints: session.endpoints.clone(),
        },
        crate::test_support::identity_holding(Some(session.broadcaster.clone())).1,
        creds,
        manager,
        SubscriptionTracker::default(),
        helix_over(
            &endpoints,
            Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY)),
        ),
        TwitchLifecycle::new(),
    ));
    let bundle = crate::builtin::TwitchIntegrationBundle::new(
        Some("streamer".to_owned()),
        Arc::clone(&platform),
    )
    .unwrap();
    platform.connect().await.unwrap();
    bundle
}

async fn bundle_reaches(
    bundle: &crate::builtin::TwitchIntegrationBundle,
    expected: ConnectionState,
) -> bool {
    use forge_platform_core::{BuiltinHealth, BuiltinStatus};
    let mut deltas = bundle.stream();
    within_hang_guard(FAKE_WAIT, async {
        while bundle.connection() != expected {
            if deltas.next().await.is_none() {
                return false;
            }
        }
        true
    })
    .await
    .unwrap_or(false)
}

async fn first_retry(state: &mut watch::Receiver<ChatSessionState>) {
    while !matches!(
        *state.borrow_and_update(),
        ChatSessionState::Reconnecting { .. }
    ) {
        state
            .changed()
            .await
            .expect("the session task must outlive the state it reports");
    }
}

const SHORT_KEEPALIVE: Duration = Duration::from_millis(200);
const HELD_DURING_PASS: usize = 8;

fn held_text(n: usize) -> String {
    format!("held {n}")
}

fn revocation_frame(subscription_id: &str, kind: &str, status: &str) -> String {
    serde_json::json!({
        "metadata": {
            "message_id": format!("revocation-{subscription_id}"),
            "message_type": "revocation",
            "message_timestamp": "2026-09-24T12:00:00.000Z",
            "subscription_type": kind,
            "subscription_version": "1",
        },
        "payload": { "subscription": {
            "id": subscription_id,
            "status": status,
            "type": kind,
            "version": "1",
            "cost": 0,
            "condition": { "broadcaster_user_id": "bcast" },
            "transport": { "method": "websocket", "session_id": "sess-1" },
            "created_at": "2026-09-24T11:00:00.000Z",
        }},
    })
    .to_string()
}

fn active(kind: &str, subscription_id: Option<&str>) -> crate::subscriptions::SubscriptionRecord {
    crate::subscriptions::SubscriptionRecord {
        kind: kind.to_owned(),
        direction: None,
        version: "1".to_owned(),
        status: crate::subscriptions::SubStatus::Active,
        subscription_id: subscription_id.map(str::to_owned),
    }
}

fn session_tracking(
    bus: Arc<RecordingBus>,
    records: Vec<crate::subscriptions::SubscriptionRecord>,
) -> (ChatSession, SubscriptionTracker) {
    let tracker = SubscriptionTracker::default();
    tracker.reset(records);
    let (session, _state, _shutdown) = session_over(
        bus,
        Arc::new(MockCreds::with_identity()),
        None,
        tracker.clone(),
        crate::test_support::unreachable_twitch_endpoints(),
    );
    (session, tracker)
}

const STALE_ACCESS: &str = "stale_access";
const RENEWED_ACCESS: &str = "renewed_access";
const FORBIDDEN_TOPIC: &str = "channel.follow";

#[derive(Clone, Copy, Debug)]
enum TopicReply {
    RejectsTheStaleTokenOnly,
    RejectsEveryToken,
    ForbidsOneTopicAndRejectsTheRest,
}

#[derive(Clone, Copy, Debug)]
enum TokenEndpoint {
    Rotates,
    RejectsTheRefresh,
    Unreachable,
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Live,
    NothingLive,
    TokenUnavailable,
    ReauthRequired,
}

impl From<PassVerdict> for Verdict {
    fn from(verdict: PassVerdict) -> Self {
        match verdict {
            PassVerdict::Live => Self::Live,
            PassVerdict::NothingLive => Self::NothingLive,
            PassVerdict::TokenUnavailable => Self::TokenUnavailable,
            PassVerdict::ReauthRequired => Self::ReauthRequired,
        }
    }
}

fn bearer(token: &str) -> wiremock::matchers::HeaderExactMatcher {
    wiremock::matchers::header("authorization", format!("Bearer {token}").as_str())
}

async fn mount_topic_replies(server: &wiremock::MockServer, reply: TopicReply) {
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, ResponseTemplate};
    let unauthorized = || ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED.as_u16());
    match reply {
        TopicReply::RejectsTheStaleTokenOnly => {
            Mock::given(method("POST"))
                .and(path(EVENTSUB_SUBSCRIPTIONS_PATH))
                .and(bearer(RENEWED_ACCESS))
                .respond_with(subscription_accepted())
                .mount(server)
                .await;
        }
        TopicReply::RejectsEveryToken => {}
        TopicReply::ForbidsOneTopicAndRejectsTheRest => {
            Mock::given(method("POST"))
                .and(path(EVENTSUB_SUBSCRIPTIONS_PATH))
                .and(body_string_contains(format!(
                    r#""type":"{FORBIDDEN_TOPIC}""#
                )))
                .respond_with(ResponseTemplate::new(
                    reqwest::StatusCode::FORBIDDEN.as_u16(),
                ))
                .with_priority(1)
                .mount(server)
                .await;
        }
    }
    Mock::given(method("POST"))
        .and(path(EVENTSUB_SUBSCRIPTIONS_PATH))
        .respond_with(unauthorized())
        .mount(server)
        .await;
}

async fn pass_after_topic_replies(reply: TopicReply, endpoint: TokenEndpoint) -> (Verdict, usize) {
    let (verdict, requests) = requests_of_a_pass(reply, endpoint).await;
    let refreshes = requests
        .iter()
        .filter(|request| request.url.path() == "/token")
        .count();
    (verdict, refreshes)
}

async fn requests_of_a_pass(
    reply: TopicReply,
    endpoint: TokenEndpoint,
) -> (Verdict, Vec<wiremock::Request>) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};
    let server = wiremock::MockServer::start().await;
    mount_topic_replies(&server, reply).await;
    let token_url = match endpoint {
        TokenEndpoint::Rotates => {
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(
                        serde_json::json!({
                            "access_token": RENEWED_ACCESS,
                            "refresh_token": "rotated_refresh",
                            "expires_in": 14400,
                        }),
                    ),
                )
                .mount(&server)
                .await;
            server.uri()
        }
        TokenEndpoint::RejectsTheRefresh => {
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST.as_u16())
                        .set_body_json(serde_json::json!({ "error": "invalid_grant" })),
                )
                .mount(&server)
                .await;
            server.uri()
        }
        TokenEndpoint::Unreachable => unreachable_ws_url().replacen("ws://", "http://", 1),
    };
    let mut stored = crate::credentials_manager::tests::stub_cred(
        std::time::SystemTime::now() + Duration::from_secs(3600),
    );
    stored.access_token = forge_types::OAuthToken::new(STALE_ACCESS);
    let (mut session, _state, _shutdown) = session_over(
        Arc::new(RecordingBus::default()),
        crate::credentials_manager::tests::seeded_repo(&stored),
        Some(token_url),
        SubscriptionTracker::default(),
        socket_and_api("ws://127.0.0.1:1", &server.uri()),
    );

    let pass = match session
        .handle_frame(&welcome_frame("sess-1"), &mut None)
        .await
    {
        FrameAction::Subscribe(pass) => Some(pass),
        _ => None,
    };
    let pass = pass.expect("a welcome with a usable token must start a subscription pass");
    let verdict = Verdict::from(pass.await);
    (verdict, server.received_requests().await.unwrap())
}

fn topic_posts_by_token(requests: &[wiremock::Request], token: &str) -> Vec<String> {
    let authorization = format!("Bearer {token}");
    requests
        .iter()
        .filter(|request| request.url.path() == EVENTSUB_SUBSCRIPTIONS_PATH)
        .filter(|request| {
            request
                .headers
                .get("authorization")
                .is_some_and(|value| value.as_bytes() == authorization.as_bytes())
        })
        .map(|request| {
            let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
            format!("{}|{}", body["type"], body["condition"])
        })
        .collect()
}

const RETRIED_TOPIC: &str = "stream.online";

fn topic_post(kind: &str) -> wiremock::MockBuilder {
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path(EVENTSUB_SUBSCRIPTIONS_PATH))
        .and(wiremock::matchers::body_string_contains(format!(
            r#""type":"{kind}""#
        )))
}

fn topic_post_on_session(kind: &str, session_id: &str) -> wiremock::MockBuilder {
    topic_post(kind).and(wiremock::matchers::body_string_contains(format!(
        r#""session_id":"{session_id}""#
    )))
}

fn status_reply(status: reqwest::StatusCode) -> wiremock::ResponseTemplate {
    wiremock::ResponseTemplate::new(status.as_u16())
}

async fn mount_accept_every_other_topic(server: &wiremock::MockServer) {
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path(EVENTSUB_SUBSCRIPTIONS_PATH))
        .respond_with(subscription_accepted())
        .mount(server)
        .await;
}

fn spawn_tracked_session(socket_url: &str, api_url: &str) -> (RunningSession, SubscriptionTracker) {
    let bus = Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY));
    let tracker = SubscriptionTracker::default();
    let publisher: Arc<dyn EventPublisher> = bus.clone();
    let (session, state, shutdown) = session_over(
        publisher,
        Arc::new(MockCreds::with_identity()),
        None,
        tracker.clone(),
        socket_and_api(socket_url, api_url),
    );
    let running = RunningSession {
        bus,
        state,
        task: tokio::spawn(session.run()),
        _shutdown: shutdown,
    };
    (running, tracker)
}

fn tracked_status(tracker: &SubscriptionTracker, kind: &str) -> crate::subscriptions::SubStatus {
    tracker
        .snapshot()
        .iter()
        .find(|record| record.kind == kind)
        .map(|record| record.status.clone())
        .expect("the pass must have recorded every topic")
}

async fn next_created(events: &mut EventSubscription, kind: &str) -> Event {
    let found = within_hang_guard(FAKE_WAIT, async {
        loop {
            let event = events.recv().await.expect("the bus must stay open");
            if event.kind == crate::vocabulary::event_kinds::EVENTSUB_SUBSCRIPTION_CREATED
                && event.payload["type"] == kind
            {
                return event;
            }
        }
    })
    .await;
    found.expect("the retried topic must be announced once it subscribes")
}

async fn welcome_pass(session: &mut ChatSession) -> Verdict {
    let pass = match session
        .handle_frame(&welcome_frame("sess-1"), &mut None)
        .await
    {
        FrameAction::Subscribe(pass) => Some(pass),
        _ => None,
    }
    .expect("a welcome with a usable token must start a subscription pass");
    Verdict::from(pass.await)
}

async fn session_accepting_every_topic() -> (ChatSession, Arc<RecordingBus>, wiremock::MockServer) {
    let api = wiremock::MockServer::start().await;
    mount_accept_every_other_topic(&api).await;
    let bus = Arc::new(RecordingBus::default());
    let (session, _state, _shutdown) = session_over(
        bus.clone(),
        Arc::new(MockCreds::with_identity()),
        None,
        SubscriptionTracker::default(),
        socket_and_api("ws://127.0.0.1:1", &api.uri()),
    );
    (session, bus, api)
}

const FOLLOW: &str = "channel.follow";

fn revoked_by_user_removal() -> crate::subscriptions::SubStatus {
    crate::subscriptions::SubStatus::Failed(crate::subscriptions::SubscriptionFailure::Revoked(
        "user_removed".to_owned(),
    ))
}

fn statuses(tracker: &SubscriptionTracker) -> Vec<crate::subscriptions::SubStatus> {
    tracker
        .snapshot()
        .iter()
        .map(|record| record.status.clone())
        .collect()
}

mod bundle_reconnect {
    use super::*;

    #[tokio::test]
    async fn closes_running_session_before_replacing_it() {
        use forge_platform_core::BuiltinControl;
        let api = eventsub_api().await;
        let mut base = FakeEventSub::bind().await;
        let bundle = bundle_over(&base.url, &api.uri()).await;
        let mut first = base.accept().await;
        first.send(welcome_frame("sess-1"));
        assert!(bundle_reaches(&bundle, ConnectionState::Connected).await);

        assert_eq!(bundle.reconnect().await, Ok(()));

        assert!(
            first.wait_closed_by_forge().await,
            "Reconnect must retire the running session; left open, both deliver every event"
        );
        base.accept().await;
    }

    #[tokio::test]
    async fn state_follows_replacement_session() {
        use forge_platform_core::BuiltinControl;
        let api = eventsub_api().await;
        let mut base = FakeEventSub::bind().await;
        let bundle = bundle_over(&base.url, &api.uri()).await;
        let first = base.accept().await;
        first.send(welcome_frame("sess-1"));
        assert!(bundle_reaches(&bundle, ConnectionState::Connected).await);
        assert_eq!(bundle.reconnect().await, Ok(()));
        let second = base.accept().await;
        second.send(welcome_frame("sess-2"));
        assert!(
            bundle_reaches(&bundle, ConnectionState::Connected).await,
            "the replacement session's Connected must reach the bundle"
        );

        second.close();

        assert!(
            bundle_reaches(&bundle, ConnectionState::Reconnecting).await,
            "a drop of the replacement session must show on the bundle, not the state of the \
                 session Reconnect retired"
        );
    }
}

mod subscription_pass {
    use rstest::rstest;

    use super::*;

    #[tokio::test]
    async fn keepalive_deadline_ends_session_while_pass_hangs() {
        let mut helix = HeldHttpEndpoint::bind().await;
        let mut base = FakeEventSub::bind().await;
        let mut session = spawn_session_timed(
            &base.url,
            &helix.url,
            ChatTiming {
                keepalive_timeout: SHORT_KEEPALIVE,
                ..ChatTiming::default()
            },
        );
        let welcomed = base.accept().await;
        welcomed.send(welcome_frame("sess-1"));
        helix.wait_for_a_request().await;

        let retried = tokio::time::timeout(FAKE_WAIT, first_retry(&mut session.state)).await;

        assert!(
            retried.is_ok(),
            "a silent socket must end the session at its keepalive deadline even while the \
                 subscription requests are still outstanding"
        );
    }

    #[tokio::test]
    async fn holds_frames_until_connected_in_arrival_order() {
        let bus = Arc::new(RecordingBus::default());
        let mut helix = HeldHttpEndpoint::bind().await;
        let mut base = FakeEventSub::bind().await;
        let (session, _state, _shutdown) = session_over(
            bus.clone(),
            Arc::new(MockCreds::with_identity()),
            None,
            SubscriptionTracker::default(),
            socket_and_api(&base.url, &helix.url),
        );
        let task = tokio::spawn(session.run());
        let mut welcomed = base.accept().await;
        welcomed.send(welcome_frame("sess-1"));
        helix.wait_for_a_request().await;
        for n in 0..HELD_DURING_PASS {
            welcomed.send(chat_frame(&format!("held-{n}"), &held_text(n)));
        }
        welcomed.wait_until_forge_read_everything().await;
        assert!(
            bus.chat_texts().is_empty(),
            "a frame read while the pass runs must wait for the pass"
        );

        helix.release();
        bus.chat_texts_until(&held_text(HELD_DURING_PASS - 1)).await;

        let expected: Vec<String> = std::iter::once("connected".to_owned())
            .chain((0..HELD_DURING_PASS).map(held_text))
            .collect();
        assert_eq!(
            bus.connected_and_chat_timeline(),
            expected,
            "frames held during the pass must publish after Connected and in arrival order, so \
                 consumers still see subscribed-then-events"
        );
        task.abort();
    }

    #[tokio::test]
    async fn drops_frames_past_hold_limit() {
        let bus = Arc::new(RecordingBus::default());
        let mut helix = HeldHttpEndpoint::bind().await;
        let mut base = FakeEventSub::bind().await;
        let (session, _state, _shutdown) = session_over(
            bus.clone(),
            Arc::new(MockCreds::with_identity()),
            None,
            SubscriptionTracker::default(),
            socket_and_api(&base.url, &helix.url),
        );
        let task = tokio::spawn(session.run());
        let mut welcomed = base.accept().await;
        welcomed.send(welcome_frame("sess-1"));
        helix.wait_for_a_request().await;
        for n in 0..=HELD_FRAME_LIMIT {
            welcomed.send(chat_frame(&format!("held-{n}"), &held_text(n)));
        }
        welcomed.wait_until_forge_read_everything().await;
        helix.release();
        bus.wait_until("Connected", |bus| {
            bus.connected_and_chat_timeline()
                .iter()
                .any(|entry| entry == "connected")
        })
        .await;
        welcomed.send(chat_frame("after", "after connected"));

        let expected: Vec<String> = (0..HELD_FRAME_LIMIT)
            .map(held_text)
            .chain(std::iter::once("after connected".to_owned()))
            .collect();
        assert_eq!(
            bus.chat_texts_until("after connected").await,
            expected,
            "the hold keeps exactly its limit of frames and drops the overflow, so a flood \
                 during a stuck pass cannot grow memory without bound"
        );
        task.abort();
    }

    #[tokio::test]
    async fn posts_every_topic_once_per_token() {
        let (_, requests) =
            requests_of_a_pass(TopicReply::RejectsEveryToken, TokenEndpoint::Rotates).await;

        let stale = topic_posts_by_token(&requests, STALE_ACCESS);
        let renewed = topic_posts_by_token(&requests, RENEWED_ACCESS);
        let distinct = |posts: &[String]| {
            posts
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        };
        assert!(!stale.is_empty());
        assert_eq!(
            (distinct(&stale), renewed.len(), distinct(&renewed)),
            (stale.len(), stale.len(), stale.len()),
            "the pass must restart once on the renewed token, each topic posted once per token"
        );
    }

    #[tokio::test]
    async fn reports_scope_gap_beside_live_topics() {
        let api = wiremock::MockServer::start().await;
        topic_post("channel.follow")
            .respond_with(status_reply(reqwest::StatusCode::FORBIDDEN))
            .with_priority(1)
            .mount(&api)
            .await;
        mount_accept_every_other_topic(&api).await;
        let tracker = SubscriptionTracker::default();
        let (mut session, _state, _shutdown) = session_over(
            Arc::new(RecordingBus::default()),
            Arc::new(MockCreds::with_identity()),
            None,
            tracker.clone(),
            socket_and_api("ws://127.0.0.1:1", &api.uri()),
        );
        let mut revisions = session.config.manager.credential_state().revisions();
        let pass = match session
            .handle_frame(&welcome_frame("sess-1"), &mut None)
            .await
        {
            FrameAction::Subscribe(pass) => Some(pass),
            _ => None,
        }
        .expect("a welcome with a usable token must start a subscription pass");

        let verdict = Verdict::from(pass.await);

        let moved = within_hang_guard(FAKE_WAIT, revisions.changed())
            .await
            .is_ok();
        assert_eq!(
            (verdict, tracker.lacks_a_scope(), moved),
            (Verdict::Live, true, true)
        );
    }

    #[tokio::test]
    async fn stops_session_when_token_rejected_after_refresh() {
        let api = wiremock::MockServer::start().await;
        mount_topic_replies(&api, TopicReply::RejectsEveryToken).await;
        let mut base = FakeEventSub::bind().await;
        let mut session = spawn_session(&base.url, &api.uri());
        let mut events = session.bus.subscribe();
        let welcomed = base.accept().await;

        welcomed.send(welcome_frame("sess-1"));

        next_event(&mut events, "platform.reauth_required").await;
        let ended = within_hang_guard(FAKE_WAIT, &mut session.task).await;
        assert!(
            ended.is_ok(),
            "a session that needs sign-in must stop instead of retrying a token Twitch refuses"
        );
        assert!(base.no_dial_pending());
    }

    #[rstest]
    #[case::stale_token_only(
        TopicReply::RejectsTheStaleTokenOnly,
        TokenEndpoint::Rotates,
        Verdict::Live,
        1
    )]
    #[case::every_token(
        TopicReply::RejectsEveryToken,
        TokenEndpoint::Rotates,
        Verdict::ReauthRequired,
        1
    )]
    #[case::refresh_rejected(
        TopicReply::RejectsTheStaleTokenOnly,
        TokenEndpoint::RejectsTheRefresh,
        Verdict::ReauthRequired,
        1
    )]
    #[case::token_endpoint_unreachable(
        TopicReply::RejectsTheStaleTokenOnly,
        TokenEndpoint::Unreachable,
        Verdict::TokenUnavailable,
        0
    )]
    #[case::forbidden_beside_unauthorized(
        TopicReply::ForbidsOneTopicAndRejectsTheRest,
        TokenEndpoint::Rotates,
        Verdict::ReauthRequired,
        1
    )]
    #[tokio::test]
    async fn refreshes_once_on_rejected_token(
        #[case] reply: TopicReply,
        #[case] endpoint: TokenEndpoint,
        #[case] expected: Verdict,
        #[case] expected_refreshes: usize,
    ) {
        assert_eq!(
            pass_after_topic_replies(reply, endpoint).await,
            (expected, expected_refreshes)
        );
    }

    #[rstest]
    #[case::nothing_live(reqwest::StatusCode::SERVICE_UNAVAILABLE, Verdict::NothingLive)]
    #[case::reauth_required(reqwest::StatusCode::FORBIDDEN, Verdict::ReauthRequired)]
    #[tokio::test]
    async fn fails_retrying_topic_when_not_live(
        #[case] rest_of_topics: reqwest::StatusCode,
        #[case] expected: Verdict,
    ) {
        let api = wiremock::MockServer::start().await;
        topic_post(RETRIED_TOPIC)
            .respond_with(status_reply(reqwest::StatusCode::INTERNAL_SERVER_ERROR))
            .with_priority(1)
            .mount(&api)
            .await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .respond_with(status_reply(rest_of_topics))
            .mount(&api)
            .await;
        let tracker = SubscriptionTracker::default();
        let (mut session, _state, _shutdown) = session_over(
            Arc::new(RecordingBus::default()),
            Arc::new(MockCreds::with_identity()),
            None,
            tracker.clone(),
            socket_and_api("ws://127.0.0.1:1", &api.uri()),
        );

        let verdict = welcome_pass(&mut session).await;

        assert_eq!(
            (verdict, tracked_status(&tracker, RETRIED_TOPIC)),
            (
                expected,
                crate::subscriptions::SubStatus::Failed(
                    crate::subscriptions::SubscriptionFailure::Refused(500)
                )
            )
        );
    }

    #[rstest]
    #[case::beside_live_topics(true, Verdict::Live, vec!["platform.reauth_required".to_owned()])]
    #[case::every_topic_forbidden(false, Verdict::ReauthRequired, Vec::new())]
    #[tokio::test]
    async fn prompts_sign_in_for_scope_rejection_only_beside_live_topics(
        #[case] others_accepted: bool,
        #[case] expected: Verdict,
        #[case] published: Vec<String>,
    ) {
        let api = wiremock::MockServer::start().await;
        if others_accepted {
            topic_post("channel.follow")
                .respond_with(status_reply(reqwest::StatusCode::FORBIDDEN))
                .with_priority(1)
                .mount(&api)
                .await;
            mount_accept_every_other_topic(&api).await;
        } else {
            wiremock::Mock::given(wiremock::matchers::method("POST"))
                .respond_with(status_reply(reqwest::StatusCode::FORBIDDEN))
                .mount(&api)
                .await;
        }
        let bus = Arc::new(RecordingBus::default());
        let (mut session, _state, _shutdown) = session_over(
            bus.clone(),
            Arc::new(MockCreds::with_identity()),
            None,
            SubscriptionTracker::default(),
            socket_and_api("ws://127.0.0.1:1", &api.uri()),
        );

        let verdict = welcome_pass(&mut session).await;

        let reauth_prompts: Vec<String> = bus
            .kinds_published()
            .into_iter()
            .filter(|kind| kind == "platform.reauth_required")
            .collect();
        assert_eq!((verdict, reauth_prompts), (expected, published));
    }
}

mod credential_state {
    use super::*;

    #[tokio::test]
    async fn reauth_prompt_marks_reauth_required() {
        let (session, bus, _api) = session_accepting_every_topic().await;
        let manager = Arc::clone(&session.config.manager);

        session.publish_reauth_required();

        assert_eq!(
            (
                manager.credential_state().current(),
                bus.kinds_published()
                    .contains(&"platform.reauth_required".to_owned())
            ),
            (CredentialState::ReauthRequired, true)
        );
    }

    #[tokio::test]
    async fn live_pass_clears_reauth_required() {
        let (mut session, _bus, _api) = session_accepting_every_topic().await;
        let manager = Arc::clone(&session.config.manager);
        session.publish_reauth_required();

        assert_eq!(welcome_pass(&mut session).await, Verdict::Live);
        session.apply_pass_live();

        assert_eq!(manager.credential_state().current(), CredentialState::Valid);
    }
}

mod topic_retry {
    use super::*;

    #[tokio::test]
    async fn pending_retry_subscribes_on_successor_session() {
        let api = wiremock::MockServer::start().await;
        topic_post_on_session(RETRIED_TOPIC, "sess-1")
            .respond_with(status_reply(reqwest::StatusCode::INTERNAL_SERVER_ERROR))
            .with_priority(1)
            .mount(&api)
            .await;
        topic_post_on_session(RETRIED_TOPIC, "sess-2")
            .respond_with(status_reply(reqwest::StatusCode::ACCEPTED).set_body_json(
                serde_json::json!({
                    "data": [{ "id": "sub-on-successor", "type": RETRIED_TOPIC, "condition": {} }]
                }),
            ))
            .with_priority(1)
            .mount(&api)
            .await;
        mount_accept_every_other_topic(&api).await;
        let mut base = FakeEventSub::bind().await;
        let (session, _tracker) = spawn_tracked_session(&base.url, &api.uri());
        let mut events = session.bus.subscribe();
        let predecessor = base.accept().await;
        predecessor.send(welcome_frame("sess-1"));
        predecessor.send(chat_frame("first", "before the swap"));
        assert_eq!(next_chat_text(&mut events).await, "before the swap");
        let mut successor_socket = FakeEventSub::bind().await;
        predecessor.send(reconnect_frame(&successor_socket.url));
        let successor = successor_socket.accept().await;

        successor.send(welcome_frame("sess-2"));

        assert_eq!(
            next_created(&mut events, RETRIED_TOPIC).await.payload["subscription_id"],
            "sub-on-successor",
            "Twitch carries only the live subscriptions to the successor, so a topic still \
                 retrying must be created against the successor's session id"
        );
    }

    #[tokio::test]
    async fn session_end_fails_retrying_topic() {
        let api = wiremock::MockServer::start().await;
        topic_post(RETRIED_TOPIC)
            .respond_with(status_reply(reqwest::StatusCode::INTERNAL_SERVER_ERROR))
            .with_priority(1)
            .mount(&api)
            .await;
        mount_accept_every_other_topic(&api).await;
        let mut base = FakeEventSub::bind().await;
        let (mut session, tracker) = spawn_tracked_session(&base.url, &api.uri());
        let mut events = session.bus.subscribe();
        let peer = base.accept().await;
        peer.send(welcome_frame("sess-1"));
        peer.send(chat_frame("first", "while the topic retries"));
        assert_eq!(next_chat_text(&mut events).await, "while the topic retries");
        assert_eq!(
            tracked_status(&tracker, RETRIED_TOPIC),
            crate::subscriptions::SubStatus::Retrying(
                crate::subscriptions::SubscriptionFailure::Refused(500)
            )
        );

        peer.close();
        next_retry_attempt(&mut session.state).await;

        assert_eq!(
            tracked_status(&tracker, RETRIED_TOPIC),
            crate::subscriptions::SubStatus::Failed(
                crate::subscriptions::SubscriptionFailure::Refused(500)
            ),
            "the retry ends with the socket session that owns it, so its row must not keep \
                 promising a retry"
        );
    }

    #[tokio::test]
    async fn unauthorized_retry_fails_topic_without_refresh() {
        let server = wiremock::MockServer::start().await;
        topic_post(RETRIED_TOPIC)
            .respond_with(status_reply(reqwest::StatusCode::INTERNAL_SERVER_ERROR))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        topic_post(RETRIED_TOPIC)
            .respond_with(status_reply(reqwest::StatusCode::UNAUTHORIZED))
            .with_priority(2)
            .mount(&server)
            .await;
        mount_accept_every_other_topic(&server).await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/token"))
            .respond_with(
                status_reply(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                    "access_token": RENEWED_ACCESS,
                    "refresh_token": "rotated_refresh",
                    "expires_in": 14400,
                })),
            )
            .mount(&server)
            .await;
        let mut stored = crate::credentials_manager::tests::stub_cred(
            std::time::SystemTime::now() + Duration::from_secs(3600),
        );
        stored.access_token = forge_types::OAuthToken::new(STALE_ACCESS);
        let tracker = SubscriptionTracker::default();
        let (mut session, _state, _shutdown) = session_over(
            Arc::new(RecordingBus::default()),
            crate::credentials_manager::tests::seeded_repo(&stored),
            Some(server.uri()),
            tracker.clone(),
            socket_and_api("ws://127.0.0.1:1", &server.uri()),
        );
        let pass = match session
            .handle_frame(&welcome_frame("sess-1"), &mut None)
            .await
        {
            FrameAction::Subscribe(pass) => Some(pass),
            _ => None,
        }
        .expect("a welcome with a usable token must start a subscription pass");
        assert_eq!(Verdict::from(pass.await), Verdict::Live);
        let mut retries = session
            .retries_rx
            .take()
            .and_then(|mut handoff| handoff.try_recv().ok())
            .and_then(TopicRetries::into_run)
            .expect("a live pass with a failed topic must hand its retries to the session");

        let finished = within_hang_guard(FAKE_WAIT, retries.finished()).await;

        let refreshes = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path() == "/token")
            .count();
        assert_eq!(
            (
                finished.is_ok(),
                refreshes,
                tracked_status(&tracker, RETRIED_TOPIC)
            ),
            (
                true,
                0,
                crate::subscriptions::SubStatus::Failed(
                    crate::subscriptions::SubscriptionFailure::Unauthorized
                )
            ),
            "a retry keeps the pass's token: a 401 closes the topic and never spends a refresh"
        );
    }
}

mod revocation {
    use rstest::rstest;

    use crate::subscriptions::SubStatus;

    use super::*;

    #[tokio::test]
    async fn authorization_revoked_ends_session_for_reauth() {
        let bus = Arc::new(RecordingBus::default());
        let (mut session, _tracker) = session_tracking(
            Arc::clone(&bus),
            vec![active("channel.chat.message", Some("sub-chat"))],
        );

        let action = session
            .handle_frame(
                &revocation_frame("sub-chat", "channel.chat.message", "authorization_revoked"),
                &mut Some("sess-1".to_owned()),
            )
            .await;

        assert!(
            matches!(action, FrameAction::ReauthRequired),
            "a revoked authorization kills every topic, so the session must stop for sign-in"
        );
        assert_eq!(bus.kinds_published(), vec!["platform.reauth_required"]);
    }

    #[rstest]
    #[case::named_by_id(
        vec![active(FOLLOW, Some("sub-a")), active(FOLLOW, Some("sub-b"))],
        "sub-b"
    )]
    #[case::unknown_id_falls_back_to_first_of_type(
        vec![active("channel.chat.message", Some("sub-chat")), active(FOLLOW, None)],
        "sub-unknown"
    )]
    #[tokio::test]
    async fn fails_only_revoked_tracker_row(
        #[case] records: Vec<crate::subscriptions::SubscriptionRecord>,
        #[case] subscription_id: &str,
    ) {
        let (mut session, tracker) = session_tracking(Arc::default(), records);

        session
            .handle_frame(
                &revocation_frame(subscription_id, FOLLOW, "user_removed"),
                &mut Some("sess-1".to_owned()),
            )
            .await;

        assert_eq!(
            statuses(&tracker),
            vec![SubStatus::Active, revoked_by_user_removal()]
        );
    }

    #[rstest]
    #[case::user_removed("user_removed")]
    #[case::version_removed("version_removed")]
    #[tokio::test]
    async fn keeps_session_running_when_authorization_intact(#[case] status: &str) {
        let bus = Arc::new(RecordingBus::default());
        let (mut session, _tracker) = session_tracking(
            Arc::clone(&bus),
            vec![active("channel.chat.message", Some("sub-chat"))],
        );

        let action = session
            .handle_frame(
                &revocation_frame("sub-chat", "channel.chat.message", status),
                &mut Some("sess-1".to_owned()),
            )
            .await;

        assert!(matches!(action, FrameAction::Continue));
        assert!(bus.kinds_published().is_empty());
    }

    #[rstest]
    #[case::received(
        "to_broadcaster_user_id",
        vec![revoked_by_user_removal(), SubStatus::Active]
    )]
    #[case::sent(
        "from_broadcaster_user_id",
        vec![SubStatus::Active, revoked_by_user_removal()]
    )]
    #[tokio::test]
    async fn fails_raid_row_of_revoked_direction(
        #[case] condition_field: &str,
        #[case] expected: Vec<SubStatus>,
    ) {
        let raid_row = |direction| crate::subscriptions::SubscriptionRecord {
            direction: Some(direction),
            ..active("channel.raid", None)
        };
        let (mut session, tracker) = session_tracking(
            Arc::default(),
            vec![
                raid_row(RaidDirection::Received),
                raid_row(RaidDirection::Sent),
            ],
        );
        let mut frame: serde_json::Value = serde_json::from_str(&revocation_frame(
            "sub-unlisted",
            "channel.raid",
            "user_removed",
        ))
        .unwrap();
        frame["payload"]["subscription"]["condition"] =
            serde_json::json!({ condition_field: "bcast" });

        session
            .handle_frame(&frame.to_string(), &mut Some("sess-1".to_owned()))
            .await;

        assert_eq!(statuses(&tracker), expected);
    }
}
