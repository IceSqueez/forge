use forge_platform_core::{RestrictionChange, RestrictionTerm};
use forge_types::{
    AuthorAccount, ChatModerationAction, ChatPayload, ChatSegment, ChatViewer, ModerationMarks,
    UserBadge, UserRemoval,
};
use serde_json::Value;
use tracing::debug;

use crate::vocabulary::fields::{chat, entity, host, moderation, subscription, subscription_gift};

fn u64_field(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.is_empty())
}

fn entity_json(id: Option<u64>, username: Option<String>) -> Value {
    serde_json::json!({
        (entity::ID): id,
        (entity::USERNAME): username,
    })
}

fn identity_badges(identity: Option<&Value>) -> Vec<UserBadge> {
    let badges = match identity
        .and_then(|i| i.get("badges"))
        .and_then(Value::as_array)
    {
        Some(b) => b,
        None => return Vec::new(),
    };
    badges
        .iter()
        .filter_map(|badge| match str_field(badge, "type").as_deref() {
            Some("broadcaster") => Some(UserBadge::Broadcaster),
            Some("moderator") => Some(UserBadge::Moderator),
            Some("vip") => Some(UserBadge::Vip),
            Some("subscriber") => Some(UserBadge::Subscriber {
                months: u32::try_from(u64_field(badge, "count").unwrap_or(0)).unwrap_or(u32::MAX),
            }),
            Some("founder") => Some(UserBadge::Founder),
            Some("bot") => Some(UserBadge::Bot),
            Some("verified") => Some(UserBadge::Partner),
            Some("sub_gifter" | "og" | "staff" | "sidekick" | "trainwreckstv") => None,
            Some(other) => {
                debug!(badge_type = %other, "unrecognized kick identity badge type; dropping");
                None
            }
            None => None,
        })
        .collect()
}

pub(crate) fn chat_message_sent(raw: &Value) -> Value {
    let sender = raw.get("sender");
    let sender_id = sender.and_then(|s| u64_field(s, "id"));
    let sender_username = sender.and_then(|s| str_field(s, "username"));
    let sender_display_name = sender.and_then(|s| str_field(s, "slug"));
    let color = sender
        .and_then(|s| s.get("identity"))
        .and_then(|i| str_field(i, "color"));

    let reply_to_message_id = raw
        .get("metadata")
        .and_then(|m| m.get("original_message"))
        .and_then(|o| str_field(o, "id"));

    serde_json::json!({
        (chat::MESSAGE_ID): str_field(raw, "id"),
        (chat::CONTENT): str_field(raw, "content"),
        (chat::REPLY_TO_MESSAGE_ID): reply_to_message_id,
        (chat::SENDER): {
            (entity::ID): sender_id,
            (entity::USERNAME): sender_username,
            (entity::DISPLAY_NAME): sender_display_name,
            (chat::COLOR): color,
        },
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChatAuthors {
    streamer_user_id: u64,
}

impl ChatAuthors {
    pub(crate) fn of_streamer(streamer_user_id: u64) -> Self {
        Self { streamer_user_id }
    }

    fn classify(self, sender_id: Option<u64>, badges: &[UserBadge]) -> AuthorAccount {
        match sender_id {
            None => AuthorAccount::default(),
            Some(id) if id == self.streamer_user_id => AuthorAccount::Streamer,
            Some(_) if badges.contains(&UserBadge::Bot) => AuthorAccount::PossiblyBot,
            Some(_) => AuthorAccount::Other,
        }
    }
}

pub(crate) fn chat_message_chat_payload(raw: &Value, authors: ChatAuthors) -> ChatPayload {
    let sender = raw.get("sender");
    let identity = sender.and_then(|s| s.get("identity"));
    let username = sender.and_then(|s| str_field(s, "username"));
    let display_name = sender.and_then(|s| str_field(s, "slug"));
    let author_color = non_empty(identity.and_then(|i| str_field(i, "color")));
    let badges = identity_badges(identity);
    let author_account = authors.classify(sender.and_then(|s| u64_field(s, "id")), &badges);

    ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: str_field(raw, "id").unwrap_or_default(),
        author: display_name.or(username).unwrap_or_default(),
        author_color,
        segments: vec![ChatSegment::Text {
            text: str_field(raw, "content").unwrap_or_default(),
        }],
        badges,
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
        author_account,
        mirrored: false,
    }
}

pub(crate) fn chat_message_viewer(raw: &Value) -> Option<ChatViewer> {
    let sender = raw.get("sender")?;
    let id = u64_field(sender, "id")?;
    let username = str_field(sender, "username").filter(|name| !name.is_empty())?;
    Some(ChatViewer::new(id.to_string(), username))
}

pub(crate) fn chat_message_deleted(raw: &Value) -> Value {
    let message_id = raw.get("message").and_then(|m| str_field(m, "id"));
    let deleted_by = raw.get("deleted_by");
    let deleted_by_id = deleted_by.and_then(|d| u64_field(d, "id"));
    let deleted_by_username = deleted_by.and_then(|d| str_field(d, "username"));

    serde_json::json!({
        (chat::MESSAGE_ID): message_id,
        (chat::DELETED_BY): entity_json(deleted_by_id, deleted_by_username),
    })
}

pub(crate) fn message_deletion(raw: &Value) -> Option<ChatModerationAction> {
    let message_id = raw
        .get("message")
        .and_then(|m| str_field(m, "id"))
        .filter(|id| !id.is_empty())?;
    Some(ChatModerationAction::DeleteMessage { message_id })
}

pub(crate) fn user_removal(raw: &Value) -> Option<ChatModerationAction> {
    let user = raw.get("user")?;
    let user_name = str_field(user, "username").unwrap_or_default();
    Some(ChatModerationAction::RemoveUser {
        user_id: u64_field(user, "id").map(|id| id.to_string()),
        user_name,
        removal: if u64_field(raw, "duration").is_some() {
            UserRemoval::Timeout
        } else {
            UserRemoval::Ban
        },
    })
}

pub(crate) fn restriction_change(raw: &Value) -> Option<RestrictionChange> {
    let viewer_id = raw.get("user").and_then(|user| u64_field(user, "id"))?;
    Some(RestrictionChange {
        viewer_id: viewer_id.to_string(),
        term: RestrictionTerm::Unknown,
    })
}

pub(crate) fn moderation_banned(raw: &Value) -> Value {
    let banned_user = raw.get("user");
    let banned_user_id = banned_user.and_then(|u| u64_field(u, "id"));
    let banned_user_username = banned_user.and_then(|u| str_field(u, "username"));

    let moderator = raw.get("banned_by");
    let moderator_id = moderator.and_then(|m| u64_field(m, "id"));
    let moderator_username = moderator.and_then(|m| str_field(m, "username"));

    let duration_secs = u64_field(raw, "duration");
    let reason = non_empty(str_field(raw, "permanent_ban_reason"));
    let is_permanent = duration_secs.is_none();

    serde_json::json!({
        (moderation::BANNED_USER): entity_json(banned_user_id, banned_user_username),
        (moderation::MODERATOR): entity_json(moderator_id, moderator_username),
        (moderation::IS_PERMANENT): is_permanent,
        (moderation::DURATION_SECONDS): duration_secs,
        (moderation::REASON): reason,
    })
}

pub(crate) fn channel_subscribed(raw: &Value) -> Value {
    let subscriber_id = raw
        .get("user_ids")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_u64);
    let subscriber_username = str_field(raw, "username");
    let months = u64_field(raw, "months");
    let tier = raw.get("subscription").and_then(|s| str_field(s, "slug"));

    serde_json::json!({
        (subscription::SUBSCRIBER): entity_json(subscriber_id, subscriber_username),
        (subscription::MONTHS): months,
        (subscription::TIER): tier,
    })
}

pub(crate) fn channel_subscription_gifted(raw: &Value) -> Value {
    let gifter_id = u64_field(raw, "gifter_user_id");
    let gifter_username = str_field(raw, "gifter_username");

    let giftees: Vec<Value> = raw
        .get("gifted_usernames")
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(Value::as_str)
                .map(|name| entity_json(None, Some(name.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let count = u64::try_from(giftees.len()).unwrap_or(u64::MAX);

    let tier = raw.get("subscription").and_then(|s| str_field(s, "slug"));

    serde_json::json!({
        (subscription_gift::GIFTER): entity_json(gifter_id, gifter_username),
        (subscription_gift::GIFTEES): giftees,
        (subscription_gift::COUNT): count,
        (subscription_gift::TIER): tier,
    })
}

pub(crate) fn channel_hosted(raw: &Value) -> Value {
    let host_username = str_field(raw, "host_username");
    let viewer_count = u64_field(raw, "number_viewers");

    serde_json::json!({
        (host::HOST): entity_json(None, host_username),
        (host::VIEWER_COUNT): viewer_count,
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    const STREAMER_USER_ID: u64 = 7;

    fn fixture_message_with_badges(badges: Value) -> Value {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/published_chat_message.json"
        ))
        .unwrap();
        let mut raw = fixture["raw"].clone();
        raw["sender"]["identity"]["badges"] = badges;
        raw
    }

    fn message_from(sender_id: Value, badges: Value) -> Value {
        let mut raw = fixture_message_with_badges(badges);
        raw["sender"]["id"] = sender_id;
        raw
    }

    mod chat_message_sent {
        use super::*;

        #[test]
        fn flattens_sender_identity() {
            let out = super::super::chat_message_sent(&json!({
                "id": "msg-uuid",
                "content": "hello",
                "sender": {
                    "id": 42,
                    "username": "viewer",
                    "slug": "Viewer Display",
                    "identity": { "color": "#00FF00" }
                }
            }));
            assert_eq!(
                (
                    out["message_id"].clone(),
                    out["content"].clone(),
                    out["sender"].clone()
                ),
                (
                    json!("msg-uuid"),
                    json!("hello"),
                    json!({
                        "id": 42,
                        "username": "viewer",
                        "display_name": "Viewer Display",
                        "color": "#00FF00"
                    })
                )
            );
        }

        #[rstest]
        #[case::reply(json!({ "original_message": { "id": "parent-1" } }), json!("parent-1"))]
        #[case::not_reply(json!(null), json!(null))]
        fn reply_id_reads_metadata_original_message(
            #[case] metadata: Value,
            #[case] expected: Value,
        ) {
            let out = super::super::chat_message_sent(&json!({ "id": "m", "metadata": metadata }));
            assert_eq!(out["reply_to_message_id"], expected);
        }
    }

    mod chat_message_viewer {
        use super::*;

        #[rstest]
        #[case::empty_name(json!({ "sender": { "id": 42, "username": "" } }))]
        #[case::null_name(json!({ "sender": { "id": 42, "username": null } }))]
        #[case::no_name(json!({ "sender": { "id": 42 } }))]
        #[case::null_id(json!({ "sender": { "id": null, "username": "viewer" } }))]
        #[case::string_id(json!({ "sender": { "id": "99", "username": "viewer" } }))]
        fn is_none_without_numeric_id_or_username(#[case] raw: Value) {
            assert_eq!(super::super::chat_message_viewer(&raw), None);
        }

        #[test]
        fn reads_id_with_username() {
            assert_eq!(
                super::super::chat_message_viewer(
                    &json!({ "sender": { "id": 42, "username": "viewer" } })
                ),
                Some(ChatViewer::new("42", "viewer"))
            );
        }
    }

    mod chat_payload {
        use super::*;

        #[rstest]
        #[case::none(json!([]), vec![])]
        #[case::broadcaster(
            json!([{ "type": "broadcaster", "text": "Broadcaster" }]),
            vec![UserBadge::Broadcaster]
        )]
        #[case::moderator(
            json!([{ "type": "moderator", "text": "Moderator" }]),
            vec![UserBadge::Moderator]
        )]
        #[case::vip(json!([{ "type": "vip", "text": "VIP" }]), vec![UserBadge::Vip])]
        #[case::founder(json!([{ "type": "founder", "text": "Founder" }]), vec![UserBadge::Founder])]
        #[case::bot(json!([{ "type": "bot", "text": "Bot" }]), vec![UserBadge::Bot])]
        #[case::verified_as_partner(
            json!([{ "type": "verified", "text": "Verified channel" }]),
            vec![UserBadge::Partner]
        )]
        #[case::subscriber_with_months(
            json!([{ "type": "subscriber", "text": "Subscriber", "count": 7 }]),
            vec![UserBadge::Subscriber { months: 7 }]
        )]
        #[case::subscriber_without_count(
            json!([{ "type": "subscriber", "text": "Subscriber" }]),
            vec![UserBadge::Subscriber { months: 0 }]
        )]
        #[case::unmapped(
            json!([
                { "type": "sub_gifter", "text": "Sub Gifter", "count": 20 },
                { "type": "og", "text": "OG" },
                { "type": "staff", "text": "Staff" },
                { "type": "sidekick", "text": "Sidekick" },
                { "type": "trainwreckstv", "text": "Trainwreckstv" },
                { "type": "a_future_badge", "text": "Future" },
                { "text": "Moderator" }
            ]),
            vec![]
        )]
        #[case::mixed_in_wire_order(
            json!([
                { "type": "broadcaster", "text": "Broadcaster" },
                { "type": "sub_gifter", "text": "Sub Gifter", "count": 5 },
                { "type": "subscriber", "text": "Subscriber", "count": 3 }
            ]),
            vec![UserBadge::Broadcaster, UserBadge::Subscriber { months: 3 }]
        )]
        fn maps_identity_badges_onto_shared_vocabulary(
            #[case] raw_badges: Value,
            #[case] expected: Vec<UserBadge>,
        ) {
            let payload = chat_message_chat_payload(
                &fixture_message_with_badges(raw_badges),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert_eq!(payload.badges, expected);
        }

        #[test]
        fn has_no_badges_without_identity() {
            let payload = chat_message_chat_payload(
                &json!({ "id": "m", "content": "hi" }),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert!(payload.badges.is_empty());
        }
    }

    mod author_account {
        use super::*;

        fn bot() -> Value {
            json!([{ "type": "bot", "text": "Bot" }])
        }

        #[rstest]
        #[case::streamer_without_badge(json!(STREAMER_USER_ID), json!([]), AuthorAccount::Streamer)]
        #[case::streamer_with_bot_badge(json!(STREAMER_USER_ID), bot(), AuthorAccount::Streamer)]
        #[case::other_with_bot_badge(json!(99), bot(), AuthorAccount::PossiblyBot)]
        #[case::other_moderator(
            json!(99),
            json!([{ "type": "moderator", "text": "Moderator" }]),
            AuthorAccount::Other
        )]
        #[case::other_broadcaster_badge(
            json!(99),
            json!([{ "type": "broadcaster", "text": "Broadcaster" }]),
            AuthorAccount::Other
        )]
        #[case::other_without_badge(json!(99), json!([]), AuthorAccount::Other)]
        fn follows_streamer_account_id_before_badges(
            #[case] sender_id: Value,
            #[case] badges: Value,
            #[case] expected: AuthorAccount,
        ) {
            let payload = chat_message_chat_payload(
                &message_from(sender_id, badges),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert_eq!(payload.author_account, expected);
        }

        #[rstest]
        #[case::streamer(json!(STREAMER_USER_ID))]
        #[case::other(json!(99))]
        fn is_never_mirrored(#[case] sender_id: Value) {
            let payload = chat_message_chat_payload(
                &message_from(sender_id, bot()),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert!(!payload.mirrored);
        }

        #[rstest]
        #[case::null(Value::Null)]
        #[case::string(json!("99"))]
        #[case::negative(json!(-1))]
        #[case::float(json!(1.5))]
        fn defaults_without_numeric_sender_id(#[case] sender_id: Value) {
            let payload = chat_message_chat_payload(
                &message_from(sender_id, bot()),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert_eq!(payload.author_account, AuthorAccount::default());
        }
    }

    mod chat_message_deleted {
        use super::*;

        #[test]
        fn maps_message_id_with_deleter_entity() {
            let out = super::super::chat_message_deleted(&json!({
                "message": { "id": "msg-999" },
                "deleted_by": { "id": 5, "username": "mod_person" }
            }));
            assert_eq!(
                (out["message_id"].clone(), out["deleted_by"].clone()),
                (
                    json!("msg-999"),
                    json!({ "id": 5, "username": "mod_person" })
                )
            );
        }
    }

    mod moderation_banned {
        use super::*;

        fn banned(extra: Value) -> Value {
            let mut raw = json!({
                "user": { "id": 77, "username": "bad" },
                "banned_by": { "id": 2, "username": "mod" },
            });
            raw.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            super::super::moderation_banned(&raw)
        }

        #[test]
        fn maps_banned_user_with_moderator() {
            let out = banned(json!({ "duration": 300 }));
            assert_eq!(
                (
                    out["banned_user"]["id"].clone(),
                    out["moderator"]["username"].clone()
                ),
                (json!(77), json!("mod"))
            );
        }

        #[rstest]
        #[case::timeout(
            json!({ "duration": 300, "permanent_ban_reason": "" }),
            [json!(false), json!(300), json!(null)]
        )]
        #[case::permanent(
            json!({ "permanent_ban_reason": "spam" }),
            [json!(true), json!(null), json!("spam")]
        )]
        fn maps_ban_term(#[case] extra: Value, #[case] expected: [Value; 3]) {
            let out = banned(extra);
            assert_eq!(
                [
                    out["is_permanent"].clone(),
                    out["duration_seconds"].clone(),
                    out["reason"].clone()
                ],
                expected
            );
        }
    }

    mod channel_subscribed {
        use super::*;

        #[test]
        fn maps_first_user_id_with_tier_slug() {
            let out = super::super::channel_subscribed(&json!({
                "user_ids": [123, 456],
                "username": "sub",
                "months": 3,
                "subscription": { "slug": "tier1" }
            }));
            assert_eq!(
                (
                    out["subscriber"].clone(),
                    out["months"].clone(),
                    out["tier"].clone()
                ),
                (
                    json!({ "id": 123, "username": "sub" }),
                    json!(3),
                    json!("tier1")
                )
            );
        }
    }

    mod channel_subscription_gifted {
        use super::*;

        #[test]
        fn expands_giftees_with_count() {
            let out = super::super::channel_subscription_gifted(&json!({
                "gifter_user_id": 200,
                "gifter_username": "gen",
                "gifted_usernames": ["a", "b", "c"],
                "subscription": { "slug": "tier1" }
            }));
            assert_eq!(
                (
                    out["gifter"]["id"].clone(),
                    out["count"].clone(),
                    out["giftees"][0].clone(),
                    out["tier"].clone()
                ),
                (
                    json!(200),
                    json!(3),
                    json!({ "id": null, "username": "a" }),
                    json!("tier1")
                )
            );
        }
    }

    mod channel_hosted {
        use super::*;

        #[test]
        fn maps_host_username_with_viewer_count() {
            let out = super::super::channel_hosted(&json!({
                "host_username": "hoster",
                "number_viewers": 250
            }));
            assert_eq!(
                (out["host"].clone(), out["viewer_count"].clone()),
                (json!({ "id": null, "username": "hoster" }), json!(250))
            );
        }
    }

    mod malformed_payload {
        use super::*;

        #[rstest]
        #[case::chat_message_sent(super::super::chat_message_sent, "/message_id")]
        #[case::chat_message_sent_sender(super::super::chat_message_sent, "/sender/id")]
        #[case::chat_message_deleted(super::super::chat_message_deleted, "/message_id")]
        #[case::moderation_banned(super::super::moderation_banned, "/banned_user/id")]
        #[case::channel_subscribed(super::super::channel_subscribed, "/subscriber/id")]
        #[case::channel_subscription_gifted(
            super::super::channel_subscription_gifted,
            "/gifter/id"
        )]
        #[case::channel_hosted(super::super::channel_hosted, "/host/username")]
        fn yields_null_scalar(#[case] normalize: fn(&Value) -> Value, #[case] pointer: &str) {
            assert!(
                normalize(&json!({}))
                    .pointer(pointer)
                    .is_none_or(Value::is_null)
            );
        }

        #[test]
        fn counts_zero_gifts() {
            assert_eq!(
                super::super::channel_subscription_gifted(&json!({}))["count"],
                json!(0)
            );
        }
    }
}
