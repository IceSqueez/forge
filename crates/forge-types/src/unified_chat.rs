use serde::{Deserialize, Serialize};
use std::fmt;
use time::OffsetDateTime;

use crate::EventId;
use crate::MoneyAmount;
use crate::PlatformId;
use crate::redaction::{Redacted, RedactedText};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatPayload {
    pub platform_msg_id: String,
    pub author: String,
    pub author_color: Option<String>,
    pub segments: Vec<ChatSegment>,
    pub badges: Vec<UserBadge>,
    #[serde(default)]
    pub badge_images: Vec<BadgeImage>,
    pub is_event: bool,
    pub event_detail: Option<ChatEventDetail>,
    #[serde(default)]
    pub moderation: ModerationMarks,
    #[serde(default, skip_serializing_if = "AuthorAccount::is_widest")]
    pub author_account: AuthorAccount,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorAccount {
    #[default]
    Streamer,
    ConnectedBot,
    PossiblyBot,
    Other,
}

impl AuthorAccount {
    fn is_widest(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BadgeImage {
    pub title: String,
    pub url: String,
}

impl fmt::Debug for ChatPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatPayload")
            .field("platform_msg_id", &self.platform_msg_id)
            .field("author", &Redacted)
            .field("author_color", &self.author_color)
            .field("segments", &self.segments)
            .field("badges", &self.badges)
            .field("badge_images", &self.badge_images)
            .field("is_event", &self.is_event)
            .field("event_detail", &self.event_detail)
            .field("moderation", &self.moderation)
            .field("author_account", &self.author_account)
            .field("mirrored", &self.mirrored)
            .finish()
    }
}

impl ChatPayload {
    pub const KEY: &'static str = "_chat";

    pub fn parse_color(s: &str) -> Option<[u8; 3]> {
        let hex = s.strip_prefix('#').unwrap_or(s);
        if !hex.is_ascii() || hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some([r, g, b])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatModerationPayload {
    pub action: ChatModerationAction,
}

impl ChatModerationPayload {
    pub const KEY: &'static str = "_chat_mod";

    pub fn attach(self, payload: &mut serde_json::Value) {
        if let (Some(fields), Ok(envelope)) = (payload.as_object_mut(), serde_json::to_value(self))
        {
            fields.insert(Self::KEY.to_owned(), envelope);
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatModerationAction {
    DeleteMessage {
        message_id: String,
    },
    RemoveUser {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_id: Option<String>,
        user_name: String,
        removal: UserRemoval,
    },
    ClearChat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRemoval {
    Ban,
    Timeout,
}

impl fmt::Debug for ChatModerationAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeleteMessage { message_id } => f
                .debug_struct("DeleteMessage")
                .field("message_id", message_id)
                .finish(),
            Self::RemoveUser {
                user_id, removal, ..
            } => f
                .debug_struct("RemoveUser")
                .field("user_id", &user_id.as_ref().map(|_| Redacted))
                .field("user_name", &Redacted)
                .field("removal", removal)
                .finish(),
            Self::ClearChat => f.write_str("ClearChat"),
        }
    }
}

impl ChatModerationAction {
    pub fn removes_author(&self, author_id: Option<&str>, author_name: &str) -> bool {
        match self {
            Self::RemoveUser {
                user_id, user_name, ..
            } => match (user_id.as_deref(), author_id) {
                (Some(user_id), Some(author_id)) => user_id == author_id,
                _ => user_name.eq_ignore_ascii_case(author_name),
            },
            Self::DeleteMessage { .. } | Self::ClearChat => false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReply {
    pub parent_author: String,
    pub parent_text: String,
}

impl fmt::Debug for ChatReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatReply")
            .field("parent_author", &Redacted)
            .field("parent_text", &RedactedText::new(&self.parent_text))
            .finish()
    }
}

impl ChatReply {
    pub const KEY: &'static str = "_chat_reply";
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatViewer {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub first_message: bool,
}

impl fmt::Debug for ChatViewer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatViewer")
            .field("id", &self.id)
            .field("name", &Redacted)
            .field("first_message", &self.first_message)
            .finish()
    }
}

impl ChatViewer {
    pub const KEY: &'static str = "_chat_viewer";

    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            first_message: false,
        }
    }

    pub fn read(payload: &serde_json::Value) -> Option<Self> {
        let viewer: Self = serde_json::from_value(payload.get(Self::KEY)?.clone()).ok()?;
        (!viewer.id.is_empty()).then_some(viewer)
    }

    pub fn attach(&self, payload: &mut serde_json::Value) {
        if let (Some(fields), Ok(envelope)) = (payload.as_object_mut(), serde_json::to_value(self))
        {
            fields.insert(Self::KEY.to_owned(), envelope);
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatViewerProfile {
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub roles: Vec<String>,
}

impl fmt::Debug for ChatViewerProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatViewerProfile")
            .field("login", &Redacted)
            .field("roles", &self.roles)
            .finish()
    }
}

impl ChatViewerProfile {
    pub const KEY: &'static str = "user";

    pub fn read(payload: &serde_json::Value) -> Self {
        payload
            .get(Self::KEY)
            .and_then(|profile| serde_json::from_value(profile.clone()).ok())
            .unwrap_or_default()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct UnifiedChatRow {
    pub id: String,
    pub event_id: EventId,
    pub source: PlatformId,
    #[serde(with = "time::serde::rfc3339")]
    pub received_at: OffsetDateTime,
    pub author: String,
    #[serde(default)]
    pub author_id: Option<String>,
    pub author_color: Option<[u8; 3]>,
    pub body_segments: Vec<ChatSegment>,
    pub badges: Vec<UserBadge>,
    pub is_event: bool,
    pub event_detail: Option<ChatEventDetail>,
    pub moderation: ModerationMarks,
}

impl fmt::Debug for UnifiedChatRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnifiedChatRow")
            .field("id", &self.id)
            .field("event_id", &self.event_id)
            .field("source", &self.source)
            .field("received_at", &self.received_at)
            .field("author", &Redacted)
            .field("author_id", &self.author_id.as_ref().map(|_| Redacted))
            .field("author_color", &self.author_color)
            .field("body_segments", &self.body_segments)
            .field("badges", &self.badges)
            .field("is_event", &self.is_event)
            .field("event_detail", &self.event_detail)
            .field("moderation", &self.moderation)
            .finish()
    }
}

pub(crate) const KNOWN_BOT_ACCOUNTS: &[&str] = &[
    "nightbot",
    "streamelements",
    "moobot",
    "fossabot",
    "streamlabs",
    "wizebot",
    "botisimo",
];

pub fn is_bot_account(name: &str, extra_bot_accounts: &[String]) -> bool {
    let name = name.to_lowercase();
    KNOWN_BOT_ACCOUNTS.contains(&name.as_str())
        || extra_bot_accounts
            .iter()
            .any(|extra| extra.to_lowercase() == name)
}

pub const AUTHOR_IS_CONNECTED_BOT_FIELD: &str = "author_is_connected_bot";

pub fn authored_by_connected_bot(event_payload: &serde_json::Value) -> bool {
    event_payload
        .get(AUTHOR_IS_CONNECTED_BOT_FIELD)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

impl UnifiedChatRow {
    pub fn is_from_bot(&self, configured_bot_accounts: &[String]) -> bool {
        self.badges.contains(&UserBadge::Bot)
            || is_bot_account(&self.author, configured_bot_accounts)
    }

    pub fn display_text(&self) -> String {
        let mut out = String::new();
        for segment in &self.body_segments {
            match segment {
                ChatSegment::Text { text } => out.push_str(text),
                ChatSegment::Mention { username } => {
                    out.push('@');
                    out.push_str(username);
                }
                _ => {}
            }
        }
        out
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatSegment {
    Text { text: String },
    Emote { id: String, name: String },
    Mention { username: String },
}

impl fmt::Debug for ChatSegment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text { text } => f
                .debug_struct("Text")
                .field("text", &RedactedText::new(text))
                .finish(),
            Self::Emote { id, name } => f
                .debug_struct("Emote")
                .field("id", id)
                .field("name", name)
                .finish(),
            Self::Mention { .. } => f
                .debug_struct("Mention")
                .field("username", &Redacted)
                .finish(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UserBadge {
    Broadcaster,
    Moderator,
    Vip,
    Subscriber { months: u32 },
    Member { level: String },
    Bot,
    Partner,
    Premium,
    Founder,
    Turbo,
    HypeTrain,
    Bits { amount: u32 },
    BitsLeader { rank: u32 },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModerationMarks {
    pub deleted: bool,
    pub timed_out: bool,
    pub banned: bool,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatEventDetail {
    Subscription {
        tier: u8,
        months: Option<u32>,
        message: Option<String>,
    },
    Raid {
        viewer_count: u64,
    },
    Cheer {
        bits: u64,
        message: Option<String>,
    },
    SuperChat {
        #[serde(flatten)]
        amount: MoneyAmount,
        message: Option<String>,
    },
    NewMember {
        level: String,
    },
    MemberMilestone {
        months: u32,
        message: Option<String>,
    },
}

impl fmt::Debug for ChatEventDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted = |message: &Option<String>| message.as_deref().map(RedactedText::new);
        match self {
            Self::Subscription {
                tier,
                months,
                message,
            } => f
                .debug_struct("Subscription")
                .field("tier", tier)
                .field("months", months)
                .field("message", &redacted(message))
                .finish(),
            Self::Raid { viewer_count } => f
                .debug_struct("Raid")
                .field("viewer_count", viewer_count)
                .finish(),
            Self::Cheer { bits, message } => f
                .debug_struct("Cheer")
                .field("bits", bits)
                .field("message", &redacted(message))
                .finish(),
            Self::SuperChat { amount, message } => f
                .debug_struct("SuperChat")
                .field("amount_micros", &amount.micros())
                .field("currency", &amount.currency().as_str())
                .field("message", &redacted(message))
                .finish(),
            Self::NewMember { level } => f.debug_struct("NewMember").field("level", level).finish(),
            Self::MemberMilestone { months, message } => f
                .debug_struct("MemberMilestone")
                .field("months", months)
                .field("message", &redacted(message))
                .finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::CurrencyCode;
    use serde_json::{from_str, to_string};
    use time::OffsetDateTime;

    use super::*;
    use crate::EventId;

    fn dollars(whole: u64) -> MoneyAmount {
        MoneyAmount::from_micros(
            whole * crate::MICROS_PER_MAJOR_UNIT,
            CurrencyCode::parse("USD").unwrap(),
        )
    }

    fn minimal_payload(msg_id: &str) -> ChatPayload {
        ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: msg_id.to_string(),
            author: "user".to_string(),
            author_color: None,
            segments: vec![],
            badges: vec![],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::default(),
            mirrored: false,
        }
    }

    fn full_payload() -> ChatPayload {
        ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: "full-msg".to_string(),
            author: "streamer".to_string(),
            author_color: Some("#FF0000".to_string()),
            segments: vec![
                ChatSegment::Text {
                    text: "wow ".to_string(),
                },
                ChatSegment::Emote {
                    id: "123".to_string(),
                    name: "KEKW".to_string(),
                },
            ],
            badges: vec![UserBadge::Moderator, UserBadge::Subscriber { months: 12 }],
            is_event: true,
            event_detail: Some(ChatEventDetail::SuperChat {
                amount: dollars(5),
                message: Some("amazing!".to_string()),
            }),
            moderation: ModerationMarks {
                deleted: false,
                timed_out: false,
                banned: false,
            },
            author_account: AuthorAccount::default(),
            mirrored: false,
        }
    }

    #[test]
    fn chat_payload_roundtrips_from_empty_to_fully_populated() {
        for payload in [minimal_payload("abc123"), full_payload()] {
            let json = to_string(&payload).unwrap();
            let back: ChatPayload = from_str(&json).unwrap();
            assert_eq!(back, payload);
        }
    }

    #[test]
    fn a_streamer_line_that_is_not_mirrored_puts_neither_fact_on_the_wire() {
        let wire = serde_json::to_value(minimal_payload("own")).unwrap();

        assert_eq!(
            (wire.get("author_account"), wire.get("mirrored")),
            (None, None)
        );
    }

    #[test]
    fn a_payload_without_the_author_facts_reads_as_an_unmirrored_streamer_line() {
        let mut wire = serde_json::to_value(minimal_payload("older")).unwrap();
        let fields = wire.as_object_mut().unwrap();
        fields.remove("author_account");
        fields.remove("mirrored");

        let back: ChatPayload = serde_json::from_value(wire).unwrap();

        assert_eq!(
            (back.author_account, back.mirrored),
            (AuthorAccount::Streamer, false)
        );
    }

    #[test]
    fn every_non_default_author_fact_survives_the_wire() {
        for (author_account, mirrored, wire_name) in [
            (AuthorAccount::ConnectedBot, false, "connected_bot"),
            (AuthorAccount::PossiblyBot, false, "possibly_bot"),
            (AuthorAccount::Other, false, "other"),
            (AuthorAccount::Other, true, "other"),
        ] {
            let payload = ChatPayload {
                author_account,
                mirrored,
                ..minimal_payload("fact")
            };

            let wire = serde_json::to_value(&payload).unwrap();
            let back: ChatPayload = serde_json::from_value(wire.clone()).unwrap();

            assert_eq!(
                (wire["author_account"].as_str(), back),
                (Some(wire_name), payload),
                "{author_account:?} mirrored={mirrored}"
            );
        }
    }

    #[test]
    fn a_mirrored_streamer_line_carries_only_the_mirrored_fact() {
        let payload = ChatPayload {
            mirrored: true,
            ..minimal_payload("shared")
        };

        let wire = serde_json::to_value(&payload).unwrap();

        assert_eq!(
            (wire.get("author_account"), wire.get("mirrored")),
            (None, Some(&serde_json::Value::Bool(true)))
        );
    }

    #[test]
    fn parse_color_accepts_valid_and_rejects_invalid_inputs() {
        for valid in ["#FF00AA", "FF00AA", "#ff00aa"] {
            assert_eq!(
                ChatPayload::parse_color(valid),
                Some([0xFF, 0x00, 0xAA]),
                "should accept {valid}"
            );
        }
        for invalid in [
            "FFF", "#XXYYZZ", "", "#FF00A", "#FF00AA0", "é00AA", "#ab€d", "😀ab",
        ] {
            assert_eq!(
                ChatPayload::parse_color(invalid),
                None,
                "should reject {invalid:?}"
            );
        }
    }

    fn make_row(segments: Vec<ChatSegment>) -> UnifiedChatRow {
        UnifiedChatRow {
            id: "test-id".to_string(),
            event_id: EventId::new(),
            source: PlatformId::Twitch,
            received_at: OffsetDateTime::UNIX_EPOCH,
            author: "testuser".to_string(),
            author_id: None,
            author_color: None,
            body_segments: segments,
            badges: vec![],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
        }
    }

    #[test]
    fn display_text_renders_mentions() {
        let cases = [
            (
                vec![
                    ChatSegment::Text {
                        text: "hey ".to_string(),
                    },
                    ChatSegment::Mention {
                        username: "foo".to_string(),
                    },
                    ChatSegment::Text {
                        text: " gg".to_string(),
                    },
                    ChatSegment::Emote {
                        id: "1".to_string(),
                        name: "KEKW".to_string(),
                    },
                ],
                "hey @foo gg",
            ),
            (
                vec![ChatSegment::Mention {
                    username: "solo".to_string(),
                }],
                "@solo",
            ),
            (vec![], ""),
        ];
        for (segments, expected) in cases {
            let row = make_row(segments);
            assert_eq!(row.display_text(), expected);
        }
    }

    #[test]
    fn segment_wire_format_roundtrips_for_every_arm() {
        let cases = [
            (
                ChatSegment::Text {
                    text: "hi".to_string(),
                },
                r#"{"type":"text","text":"hi"}"#,
            ),
            (
                ChatSegment::Emote {
                    id: "123".to_string(),
                    name: "KEKW".to_string(),
                },
                r#"{"type":"emote","id":"123","name":"KEKW"}"#,
            ),
            (
                ChatSegment::Mention {
                    username: "foo".to_string(),
                },
                r#"{"type":"mention","username":"foo"}"#,
            ),
        ];
        for (segment, json) in cases {
            assert_eq!(to_string(&segment).unwrap(), json);
            assert_eq!(from_str::<ChatSegment>(json).unwrap(), segment);
        }
    }

    #[test]
    fn badge_subscriber_roundtrips() {
        let json = r#"{"kind":"subscriber","months":12}"#;
        let badge: UserBadge = from_str(json).unwrap();
        assert_eq!(badge, UserBadge::Subscriber { months: 12 });
        assert_eq!(to_string(&badge).unwrap(), json);
    }

    #[test]
    fn event_detail_super_chat_roundtrips() {
        let json = r#"{"kind":"super_chat","micros":5000000,"currency":"USD","message":"thx"}"#;
        let detail: ChatEventDetail = from_str(json).unwrap();
        assert_eq!(
            detail,
            ChatEventDetail::SuperChat {
                amount: dollars(5),
                message: Some("thx".to_string()),
            }
        );
        assert_eq!(to_string(&detail).unwrap(), json);
    }

    #[test]
    fn moderation_action_serde_tag_and_envelope_roundtrip() {
        let cases = [
            (
                ChatModerationAction::DeleteMessage {
                    message_id: "m1".to_string(),
                },
                "delete_message",
            ),
            (
                ChatModerationAction::RemoveUser {
                    user_id: Some("u-1".to_string()),
                    user_name: "bob".to_string(),
                    removal: UserRemoval::Timeout,
                },
                "remove_user",
            ),
            (
                ChatModerationAction::RemoveUser {
                    user_id: None,
                    user_name: "eve".to_string(),
                    removal: UserRemoval::Ban,
                },
                "remove_user",
            ),
            (ChatModerationAction::ClearChat, "clear_chat"),
        ];

        for (action, tag) in cases {
            let payload = ChatModerationPayload {
                action: action.clone(),
            };
            let envelope = serde_json::json!({ ChatModerationPayload::KEY: payload });
            let stored = &envelope[ChatModerationPayload::KEY];

            assert_eq!(stored["action"]["type"], tag, "wire tag for {action:?}");

            let back: ChatModerationPayload = serde_json::from_value(stored.clone()).unwrap();
            assert_eq!(back.action, action, "round-trip for {action:?}");
        }
    }

    const AUTHOR: &str = "SENTINEL_AUTHOR";
    const BODY: &str = "SENTINEL_BODY";
    const AUTHOR_ID: &str = "SENTINEL_AUTHOR_ID";

    fn payload_with_planted_content() -> ChatPayload {
        ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: "msg-42".to_string(),
            author: AUTHOR.to_string(),
            author_color: None,
            segments: vec![
                ChatSegment::Text {
                    text: BODY.to_string(),
                },
                ChatSegment::Emote {
                    id: "emote-7".to_string(),
                    name: "KEKW".to_string(),
                },
            ],
            badges: vec![UserBadge::Moderator],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::default(),
            mirrored: false,
        }
    }

    fn row_with_planted_content() -> UnifiedChatRow {
        let mut row = make_row(vec![
            ChatSegment::Text {
                text: BODY.to_string(),
            },
            ChatSegment::Emote {
                id: "emote-7".to_string(),
                name: "KEKW".to_string(),
            },
        ]);
        row.author = AUTHOR.to_string();
        row.author_id = Some(AUTHOR_ID.to_string());
        row
    }

    #[test]
    fn chat_payload_debug_hides_the_author_and_its_nested_segment_text() {
        let rendered = format!("{:?}", payload_with_planted_content());
        assert!(!rendered.contains("SENTINEL"), "{rendered}");
        assert!(rendered.contains("author: <redacted>"), "{rendered}");
        assert!(rendered.contains("text: <redacted len=13>"), "{rendered}");
    }

    #[test]
    fn chat_segment_debug_hides_authored_text_and_mentioned_identity() {
        let cases = [
            (
                ChatSegment::Text {
                    text: BODY.to_string(),
                },
                "Text { text: <redacted len=13> }",
            ),
            (
                ChatSegment::Mention {
                    username: AUTHOR.to_string(),
                },
                "Mention { username: <redacted> }",
            ),
        ];
        for (segment, expected) in cases {
            assert_eq!(format!("{segment:?}"), expected);
        }
    }

    #[test]
    fn chat_event_detail_debug_hides_the_message_of_every_carrying_variant() {
        let cases = [
            (
                ChatEventDetail::Subscription {
                    tier: 2,
                    months: Some(7),
                    message: Some(BODY.to_string()),
                },
                "Subscription { tier: 2, months: Some(7), message: Some(<redacted len=13>) }",
            ),
            (
                ChatEventDetail::Cheer {
                    bits: 500,
                    message: Some(BODY.to_string()),
                },
                "Cheer { bits: 500, message: Some(<redacted len=13>) }",
            ),
            (
                ChatEventDetail::SuperChat {
                    amount: dollars(5),
                    message: Some(BODY.to_string()),
                },
                "SuperChat { amount_micros: 5000000, currency: \"USD\", message: Some(<redacted len=13>) }",
            ),
            (
                ChatEventDetail::MemberMilestone {
                    months: 12,
                    message: Some(BODY.to_string()),
                },
                "MemberMilestone { months: 12, message: Some(<redacted len=13>) }",
            ),
        ];
        for (detail, expected) in cases {
            assert_eq!(format!("{detail:?}"), expected);
        }
    }

    #[test]
    fn chat_event_detail_debug_distinguishes_an_absent_message_from_an_empty_one() {
        assert!(
            format!(
                "{:?}",
                ChatEventDetail::Cheer {
                    bits: 1,
                    message: None
                }
            )
            .contains("message: None")
        );
        assert!(
            format!(
                "{:?}",
                ChatEventDetail::Cheer {
                    bits: 1,
                    message: Some(String::new())
                }
            )
            .contains("message: Some(<redacted len=0>)")
        );
    }

    #[test]
    fn chat_reply_debug_hides_the_parent_author_and_parent_text() {
        let reply = ChatReply {
            parent_author: AUTHOR.to_string(),
            parent_text: BODY.to_string(),
        };
        assert_eq!(
            format!("{reply:?}"),
            "ChatReply { parent_author: <redacted>, parent_text: <redacted len=13> }"
        );
    }

    #[test]
    fn unified_chat_row_debug_hides_the_author_and_its_body_text() {
        let rendered = format!("{:?}", row_with_planted_content());
        assert!(!rendered.contains("SENTINEL"), "{rendered}");
        assert!(rendered.contains("author: <redacted>"), "{rendered}");
        assert!(rendered.contains("text: <redacted len=13>"), "{rendered}");
    }

    #[test]
    fn remove_user_wire_shape_names_the_removal_and_omits_an_absent_user_id() {
        let cases = [
            (
                ChatModerationAction::RemoveUser {
                    user_id: Some("u-1".to_string()),
                    user_name: "bob".to_string(),
                    removal: UserRemoval::Ban,
                },
                serde_json::json!({
                    "type": "remove_user",
                    "user_id": "u-1",
                    "user_name": "bob",
                    "removal": "ban",
                }),
            ),
            (
                ChatModerationAction::RemoveUser {
                    user_id: None,
                    user_name: "bob".to_string(),
                    removal: UserRemoval::Timeout,
                },
                serde_json::json!({
                    "type": "remove_user",
                    "user_name": "bob",
                    "removal": "timeout",
                }),
            ),
        ];

        for (action, wire) in cases {
            assert_eq!(serde_json::to_value(&action).unwrap(), wire);
        }
    }

    #[test]
    fn chat_moderation_action_debug_hides_the_removed_user_name_and_id() {
        let rendered = format!(
            "{:?}",
            ChatModerationAction::RemoveUser {
                user_id: Some(AUTHOR_ID.to_string()),
                user_name: AUTHOR.to_string(),
                removal: UserRemoval::Timeout,
            }
        );
        assert_eq!(
            rendered,
            "RemoveUser { user_id: Some(<redacted>), user_name: <redacted>, removal: Timeout }"
        );
    }

    #[test]
    fn chat_debug_keeps_ids_and_platform_catalog_values_verbatim() {
        let cases: Vec<(&str, String, Vec<&str>)> = vec![
            (
                "ChatPayload",
                format!("{:?}", payload_with_planted_content()),
                vec!["msg-42", "emote-7", "KEKW", "Moderator"],
            ),
            (
                "UnifiedChatRow",
                format!("{:?}", row_with_planted_content()),
                vec!["test-id", "Twitch", "emote-7", "KEKW"],
            ),
            (
                "ChatModerationAction::DeleteMessage",
                format!(
                    "{:?}",
                    ChatModerationAction::DeleteMessage {
                        message_id: "m1".to_string()
                    }
                ),
                vec!["m1"],
            ),
            (
                "ChatEventDetail::Raid",
                format!("{:?}", ChatEventDetail::Raid { viewer_count: 128 }),
                vec!["128"],
            ),
        ];
        for (label, rendered, expected) in cases {
            for fragment in expected {
                assert!(
                    rendered.contains(fragment),
                    "{label} dropped {fragment:?}: {rendered}"
                );
            }
        }
    }

    #[test]
    fn unified_chat_row_display_text_still_exposes_authored_text() {
        let row = row_with_planted_content();
        assert_eq!(row.display_text(), BODY);
        assert!(!format!("{row:?}").contains(BODY));
    }

    #[test]
    fn chat_reply_and_unified_chat_row_survive_a_serde_roundtrip() {
        let reply = ChatReply {
            parent_author: "streamer".to_string(),
            parent_text: "original message".to_string(),
        };
        let back: ChatReply = from_str(&to_string(&reply).unwrap()).unwrap();
        assert_eq!(back, reply);

        let row_json = to_string(&row_with_planted_content()).unwrap();
        let back: UnifiedChatRow = from_str(&row_json).unwrap();
        assert_eq!(to_string(&back).unwrap(), row_json);
    }

    #[test]
    fn bot_account_matches_known_and_configured_names_regardless_of_case() {
        let configured = vec!["MyHelper".to_string()];
        for (name, expected) in [
            ("Nightbot", true),
            ("STREAMELEMENTS", true),
            ("myhelper", true),
            ("MYHELPER", true),
            ("nightbot_fan", false),
            ("night", false),
            ("viewer", false),
            ("", false),
        ] {
            assert_eq!(
                is_bot_account(name, &configured),
                expected,
                "name: {name:?}"
            );
        }
    }

    #[test]
    fn from_bot_means_a_bot_badge_or_a_known_bot_name_never_the_broadcaster_or_a_viewer() {
        for (author, badges, expected) in [
            ("viewer", vec![UserBadge::Bot], true),
            ("viewer", vec![UserBadge::Moderator, UserBadge::Bot], true),
            ("Nightbot", vec![], true),
            ("streamer", vec![UserBadge::Broadcaster], false),
            (
                "viewer",
                vec![UserBadge::Moderator, UserBadge::Subscriber { months: 2 }],
                false,
            ),
            ("coolbot", vec![], false),
        ] {
            let row = UnifiedChatRow {
                author: author.to_string(),
                badges: badges.clone(),
                ..make_row(vec![])
            };
            assert_eq!(
                row.is_from_bot(&[]),
                expected,
                "author {author:?} badges {badges:?}"
            );
        }
    }

    #[test]
    fn a_chat_viewer_attached_to_a_payload_reads_back_unchanged_beside_the_other_fields() {
        let mut payload = serde_json::json!({ "message": "hi" });
        let viewer = ChatViewer {
            first_message: true,
            ..ChatViewer::new("4145994", "viewer32")
        };
        viewer.attach(&mut payload);
        assert_eq!(ChatViewer::read(&payload), Some(viewer));
        assert_eq!(payload["message"], "hi");
    }

    #[test]
    fn attaching_a_chat_viewer_replaces_the_envelope_already_on_the_payload() {
        let mut payload = serde_json::json!({});
        ChatViewer::new("1", "old").attach(&mut payload);
        let restamped = ChatViewer {
            first_message: true,
            ..ChatViewer::new("1", "old")
        };
        restamped.attach(&mut payload);
        assert_eq!(ChatViewer::read(&payload), Some(restamped));
    }

    #[test]
    fn attaching_a_chat_viewer_to_a_payload_that_is_not_an_object_leaves_it_untouched() {
        for original in [
            serde_json::Value::Null,
            serde_json::json!("text"),
            serde_json::json!([1, 2]),
        ] {
            let mut payload = original.clone();
            ChatViewer::new("1", "viewer").attach(&mut payload);
            assert_eq!(payload, original);
        }
    }

    #[test]
    fn reading_a_chat_viewer_rejects_a_missing_malformed_or_anonymous_envelope() {
        for payload in [
            serde_json::json!({}),
            serde_json::json!({ "user": { "id": "1", "login": "viewer" } }),
            serde_json::json!({ ChatViewer::KEY: "1" }),
            serde_json::json!({ ChatViewer::KEY: { "name": "viewer" } }),
            serde_json::json!({ ChatViewer::KEY: { "id": 7, "name": "viewer" } }),
            serde_json::json!({ ChatViewer::KEY: { "id": "", "name": "viewer" } }),
        ] {
            assert_eq!(ChatViewer::read(&payload), None, "{payload}");
        }
    }

    #[test]
    fn an_envelope_without_the_first_message_flag_reads_as_not_first() {
        let payload = serde_json::json!({ ChatViewer::KEY: { "id": "1", "name": "viewer" } });
        assert_eq!(
            ChatViewer::read(&payload).map(|v| v.first_message),
            Some(false)
        );
    }

    #[test]
    fn a_chat_viewer_debug_line_never_carries_the_viewer_name() {
        let rendered = format!("{:?}", ChatViewer::new("4145994", "SecretName"));
        assert!(!rendered.contains("SecretName"), "{rendered}");
    }

    fn profile(login: &str, roles: &[&str]) -> ChatViewerProfile {
        ChatViewerProfile {
            login: login.to_owned(),
            roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        }
    }

    #[test]
    fn reading_a_viewer_profile_returns_its_login_and_roles_beside_the_other_user_fields() {
        let payload = serde_json::json!({
            "message": "hi",
            ChatViewerProfile::KEY: {
                "id": "1",
                "login": "alice",
                "display_name": "Alice",
                "roles": ["moderator", "vip"],
            },
        });

        assert_eq!(
            ChatViewerProfile::read(&payload),
            profile("alice", &["moderator", "vip"])
        );
    }

    #[test]
    fn a_viewer_profile_without_a_login_or_roles_reads_them_as_empty() {
        for (user, expected) in [
            (
                serde_json::json!({ "roles": ["vip"] }),
                profile("", &["vip"]),
            ),
            (
                serde_json::json!({ "login": "alice" }),
                profile("alice", &[]),
            ),
            (
                serde_json::json!({ "login": "", "roles": [] }),
                profile("", &[]),
            ),
        ] {
            let payload = serde_json::json!({ ChatViewerProfile::KEY: user.clone() });
            assert_eq!(ChatViewerProfile::read(&payload), expected, "{user}");
        }
    }

    #[test]
    fn a_missing_or_mistyped_viewer_profile_reads_as_the_empty_profile() {
        for payload in [
            serde_json::json!({}),
            serde_json::Value::Null,
            serde_json::json!({ ChatViewerProfile::KEY: "alice" }),
            serde_json::json!({ ChatViewerProfile::KEY: null }),
            serde_json::json!({ ChatViewerProfile::KEY: { "login": 7, "roles": ["vip"] } }),
            serde_json::json!({ ChatViewerProfile::KEY: { "login": null, "roles": ["vip"] } }),
            serde_json::json!({ ChatViewerProfile::KEY: { "login": "alice", "roles": "vip" } }),
            serde_json::json!({ ChatViewerProfile::KEY: { "login": "alice", "roles": ["vip", 3] } }),
        ] {
            assert_eq!(
                ChatViewerProfile::read(&payload),
                ChatViewerProfile::default(),
                "{payload}"
            );
        }
    }

    #[test]
    fn a_viewer_profile_debug_line_hides_the_login_but_keeps_the_roles() {
        let rendered = format!("{:?}", profile("SecretLogin", &["moderator"]));

        assert_eq!(
            (
                rendered.contains("SecretLogin"),
                rendered.contains("moderator")
            ),
            (false, true),
            "{rendered}"
        );
    }

    #[test]
    fn removes_author_matches_by_id_then_by_ascii_nocase_name_for_user_removals_only() {
        let remove = |user_id: Option<&str>, user_name: &str| ChatModerationAction::RemoveUser {
            user_id: user_id.map(str::to_string),
            user_name: user_name.to_string(),
            removal: UserRemoval::Timeout,
        };
        let cases = [
            (
                "id match with a renamed author",
                remove(Some("u1"), "OldName"),
                Some("u1"),
                "NewName",
                true,
            ),
            (
                "id mismatch with the same name",
                remove(Some("u1"), "bob"),
                Some("u2"),
                "bob",
                false,
            ),
            (
                "author without an id falls back to the name",
                remove(Some("u1"), "bob"),
                None,
                "BOB",
                true,
            ),
            (
                "removal without an id falls back to the name",
                remove(None, "Bob"),
                Some("u1"),
                "bob",
                true,
            ),
            (
                "neither side has an id and the names differ",
                remove(None, "bob"),
                None,
                "alice",
                false,
            ),
            (
                "name fallback folds ASCII case only",
                remove(None, "стрімер"),
                None,
                "Стрімер",
                false,
            ),
            (
                "message delete removes no author",
                ChatModerationAction::DeleteMessage {
                    message_id: "u1".to_string(),
                },
                Some("u1"),
                "bob",
                false,
            ),
            (
                "chat clear removes no author",
                ChatModerationAction::ClearChat,
                Some("u1"),
                "bob",
                false,
            ),
        ];
        for (name, action, author_id, author_name, expected) in cases {
            assert_eq!(
                action.removes_author(author_id, author_name),
                expected,
                "{name}"
            );
        }
    }
}
