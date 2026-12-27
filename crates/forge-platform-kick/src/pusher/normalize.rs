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
    use serde_json::json;

    use super::*;

    const STREAMER_USER_ID: u64 = 7;

    #[test]
    fn chat_message_sent_flattens_sender_identity_into_canonical_shape() {
        let out = chat_message_sent(&json!({
            "id": "msg-uuid",
            "content": "hello",
            "sender": {
                "id": 42,
                "username": "viewer",
                "slug": "Viewer Display",
                "identity": { "color": "#00FF00" }
            }
        }));
        assert_eq!(out["message_id"], json!("msg-uuid"));
        assert_eq!(out["content"], json!("hello"));
        assert_eq!(out["sender"]["id"], json!(42));
        assert_eq!(out["sender"]["username"], json!("viewer"));
        assert_eq!(out["sender"]["display_name"], json!("Viewer Display"));
        assert_eq!(out["sender"]["color"], json!("#00FF00"));
    }

    #[test]
    fn chat_message_viewer_needs_a_numeric_id_and_a_non_empty_username() {
        let sender = |username: Value| json!({ "sender": { "id": 42, "username": username } });
        for raw in [
            sender(json!("")),
            sender(json!(null)),
            json!({ "sender": { "id": 42 } }),
        ] {
            assert_eq!(chat_message_viewer(&raw), None, "accepted {raw}");
        }
        assert_eq!(
            chat_message_viewer(&sender(json!("viewer"))),
            Some(ChatViewer::new("42", "viewer"))
        );
    }

    fn fixture_message_with_badges(badges: Value) -> Value {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/published_chat_message.json"
        ))
        .unwrap();
        let mut raw = fixture["raw"].clone();
        raw["sender"]["identity"]["badges"] = badges;
        raw
    }

    #[test]
    fn chat_payload_maps_pusher_identity_badges_onto_the_shared_vocabulary() {
        for (raw_badges, expected) in [
            (json!([]), vec![]),
            (
                json!([{ "type": "broadcaster", "text": "Broadcaster" }]),
                vec![UserBadge::Broadcaster],
            ),
            (
                json!([{ "type": "moderator", "text": "Moderator" }]),
                vec![UserBadge::Moderator],
            ),
            (
                json!([{ "type": "vip", "text": "VIP" }]),
                vec![UserBadge::Vip],
            ),
            (
                json!([{ "type": "founder", "text": "Founder" }]),
                vec![UserBadge::Founder],
            ),
            (
                json!([{ "type": "bot", "text": "Bot" }]),
                vec![UserBadge::Bot],
            ),
            (
                json!([{ "type": "verified", "text": "Verified channel" }]),
                vec![UserBadge::Partner],
            ),
            (
                json!([{ "type": "subscriber", "text": "Subscriber", "count": 7 }]),
                vec![UserBadge::Subscriber { months: 7 }],
            ),
            (
                json!([{ "type": "subscriber", "text": "Subscriber" }]),
                vec![UserBadge::Subscriber { months: 0 }],
            ),
            (
                json!([
                    { "type": "sub_gifter", "text": "Sub Gifter", "count": 20 },
                    { "type": "og", "text": "OG" },
                    { "type": "staff", "text": "Staff" },
                    { "type": "sidekick", "text": "Sidekick" },
                    { "type": "trainwreckstv", "text": "Trainwreckstv" },
                    { "type": "a_future_badge", "text": "Future" },
                    { "text": "Moderator" }
                ]),
                vec![],
            ),
            (
                json!([
                    { "type": "broadcaster", "text": "Broadcaster" },
                    { "type": "sub_gifter", "text": "Sub Gifter", "count": 5 },
                    { "type": "subscriber", "text": "Subscriber", "count": 3 }
                ]),
                vec![UserBadge::Broadcaster, UserBadge::Subscriber { months: 3 }],
            ),
        ] {
            let payload = chat_message_chat_payload(
                &fixture_message_with_badges(raw_badges.clone()),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert_eq!(payload.badges, expected, "badges: {raw_badges}");
        }
    }

    #[test]
    fn chat_payload_carries_no_badges_when_the_sender_identity_is_absent() {
        let payload = chat_message_chat_payload(
            &json!({ "id": "m", "content": "hi" }),
            ChatAuthors::of_streamer(STREAMER_USER_ID),
        );
        assert!(
            payload.badges.is_empty(),
            "a sender with no identity resolves to the floor rung, never above it"
        );
    }

    fn message_from(sender_id: Value, badges: Value) -> Value {
        let mut raw = fixture_message_with_badges(badges);
        raw["sender"]["id"] = sender_id;
        raw
    }

    #[test]
    fn chat_author_class_follows_the_streamer_account_id_before_any_badge_and_never_mirrors() {
        let bot = json!([{ "type": "bot", "text": "Bot" }]);
        let moderator = json!([{ "type": "moderator", "text": "Moderator" }]);
        let broadcaster = json!([{ "type": "broadcaster", "text": "Broadcaster" }]);
        for (sender_id, badges, expected) in [
            (json!(STREAMER_USER_ID), json!([]), AuthorAccount::Streamer),
            (
                json!(STREAMER_USER_ID),
                bot.clone(),
                AuthorAccount::Streamer,
            ),
            (json!(99), bot.clone(), AuthorAccount::PossiblyBot),
            (json!(99), moderator, AuthorAccount::Other),
            (json!(99), broadcaster, AuthorAccount::Other),
            (json!(99), json!([]), AuthorAccount::Other),
        ] {
            let payload = chat_message_chat_payload(
                &message_from(sender_id.clone(), badges.clone()),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert_eq!(
                (payload.author_account, payload.mirrored),
                (expected, false),
                "sender {sender_id} badges {badges}"
            );
        }
    }

    #[test]
    fn a_sender_without_a_numeric_id_falls_back_to_the_widest_author_class() {
        let bot = json!([{ "type": "bot", "text": "Bot" }]);
        for sender_id in [Value::Null, json!("99"), json!(-1), json!(1.5)] {
            let payload = chat_message_chat_payload(
                &message_from(sender_id.clone(), bot.clone()),
                ChatAuthors::of_streamer(STREAMER_USER_ID),
            );
            assert_eq!(
                payload.author_account,
                AuthorAccount::default(),
                "sender {sender_id}"
            );
        }
    }

    #[test]
    fn chat_message_sent_reply_id_reads_metadata_original_message() {
        let out = chat_message_sent(&json!({
            "id": "m",
            "metadata": { "original_message": { "id": "parent-1" } }
        }));
        assert_eq!(out["reply_to_message_id"], json!("parent-1"));
    }

    #[test]
    fn chat_message_sent_reply_id_is_null_when_not_a_reply() {
        let out = chat_message_sent(&json!({ "id": "m", "metadata": null }));
        assert!(out["reply_to_message_id"].is_null());
    }

    #[test]
    fn chat_message_deleted_maps_message_id_and_deleter_entity() {
        let out = chat_message_deleted(&json!({
            "message": { "id": "msg-999" },
            "deleted_by": { "id": 5, "username": "mod_person" }
        }));
        assert_eq!(out["message_id"], json!("msg-999"));
        assert_eq!(out["deleted_by"]["id"], json!(5));
        assert_eq!(out["deleted_by"]["username"], json!("mod_person"));
    }

    #[test]
    fn moderation_banned_timeout_carries_duration_and_is_not_permanent() {
        let out = moderation_banned(&json!({
            "user": { "id": 77, "username": "bad" },
            "banned_by": { "id": 2, "username": "mod" },
            "duration": 300,
            "permanent_ban_reason": ""
        }));
        assert_eq!(out["banned_user"]["id"], json!(77));
        assert_eq!(out["moderator"]["username"], json!("mod"));
        assert_eq!(out["is_permanent"], json!(false));
        assert_eq!(out["duration_seconds"], json!(300));
        assert!(out["reason"].is_null());
    }

    #[test]
    fn moderation_banned_permanent_has_null_duration_and_maps_reason() {
        let out = moderation_banned(&json!({
            "user": { "id": 77, "username": "bad" },
            "banned_by": { "id": 2, "username": "mod" },
            "permanent_ban_reason": "spam"
        }));
        assert_eq!(out["is_permanent"], json!(true));
        assert!(out["duration_seconds"].is_null());
        assert_eq!(out["reason"], json!("spam"));
    }

    #[test]
    fn channel_subscribed_takes_first_user_id_and_tier_slug() {
        let out = channel_subscribed(&json!({
            "user_ids": [123, 456],
            "username": "sub",
            "months": 3,
            "subscription": { "slug": "tier1" }
        }));
        assert_eq!(out["subscriber"]["id"], json!(123));
        assert_eq!(out["subscriber"]["username"], json!("sub"));
        assert_eq!(out["months"], json!(3));
        assert_eq!(out["tier"], json!("tier1"));
    }

    #[test]
    fn channel_subscription_gifted_expands_giftees_and_counts_them() {
        let out = channel_subscription_gifted(&json!({
            "gifter_user_id": 200,
            "gifter_username": "gen",
            "gifted_usernames": ["a", "b", "c"],
            "subscription": { "slug": "tier1" }
        }));
        assert_eq!(out["gifter"]["id"], json!(200));
        assert_eq!(out["count"], json!(3));
        assert_eq!(out["giftees"][0]["username"], json!("a"));
        assert!(out["giftees"][0]["id"].is_null());
        assert_eq!(out["tier"], json!("tier1"));
    }

    #[test]
    fn channel_hosted_maps_host_username_and_viewer_count() {
        let out = channel_hosted(&json!({
            "host_username": "hoster",
            "number_viewers": 250
        }));
        assert_eq!(out["host"]["username"], json!("hoster"));
        assert!(out["host"]["id"].is_null());
        assert_eq!(out["viewer_count"], json!(250));
    }

    #[test]
    fn malformed_payloads_yield_null_scalars_without_panic() {
        let empty = json!({});
        assert!(chat_message_sent(&empty)["message_id"].is_null());
        assert!(chat_message_sent(&empty)["sender"]["id"].is_null());
        assert!(chat_message_deleted(&empty)["message_id"].is_null());
        assert!(moderation_banned(&empty)["banned_user"]["id"].is_null());
        assert!(channel_subscribed(&empty)["subscriber"]["id"].is_null());
        assert!(channel_subscription_gifted(&empty)["gifter"]["id"].is_null());
        assert_eq!(channel_subscription_gifted(&empty)["count"], json!(0));
        assert!(channel_hosted(&empty)["host"]["username"].is_null());
    }
}
