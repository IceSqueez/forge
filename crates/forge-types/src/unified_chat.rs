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
    use rstest::rstest;
    use serde_json::{from_str, to_string};
    use time::OffsetDateTime;

    use super::*;
    use crate::{CurrencyCode, EventId};

    const AUTHOR: &str = "SENTINEL_AUTHOR";
    const BODY: &str = "SENTINEL_BODY";
    const AUTHOR_ID: &str = "SENTINEL_AUTHOR_ID";

    fn dollars(whole: u64) -> MoneyAmount {
        MoneyAmount::from_micros(
            whole * crate::MICROS_PER_MAJOR_UNIT,
            CurrencyCode::parse("USD").unwrap(),
        )
    }

    fn text_segment(text: &str) -> ChatSegment {
        ChatSegment::Text {
            text: text.to_string(),
        }
    }

    fn mention(username: &str) -> ChatSegment {
        ChatSegment::Mention {
            username: username.to_string(),
        }
    }

    fn emote(id: &str, name: &str) -> ChatSegment {
        ChatSegment::Emote {
            id: id.to_string(),
            name: name.to_string(),
        }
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
            segments: vec![text_segment("wow "), emote("123", "KEKW")],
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

    fn payload_with_planted_content() -> ChatPayload {
        ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: "msg-42".to_string(),
            author: AUTHOR.to_string(),
            author_color: None,
            segments: vec![text_segment(BODY), emote("emote-7", "KEKW")],
            badges: vec![UserBadge::Moderator],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::default(),
            mirrored: false,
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

    fn row_with_planted_content() -> UnifiedChatRow {
        let mut row = make_row(vec![text_segment(BODY), emote("emote-7", "KEKW")]);
        row.author = AUTHOR.to_string();
        row.author_id = Some(AUTHOR_ID.to_string());
        row
    }

    mod chat_payload {
        use super::*;

        #[rstest]
        #[case::empty(minimal_payload("abc123"))]
        #[case::fully_populated(full_payload())]
        fn survives_serde_round_trip(#[case] payload: ChatPayload) {
            let back: ChatPayload = from_str(&to_string(&payload).unwrap()).unwrap();
            assert_eq!(back, payload);
        }

        #[test]
        fn unmirrored_streamer_line_puts_neither_author_fact_on_wire() {
            let wire = serde_json::to_value(minimal_payload("own")).unwrap();

            assert_eq!(
                (wire.get("author_account"), wire.get("mirrored")),
                (None, None)
            );
        }

        #[test]
        fn payload_without_author_facts_reads_as_unmirrored_streamer_line() {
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

        #[rstest]
        #[case::connected_bot(AuthorAccount::ConnectedBot, false, "connected_bot")]
        #[case::possibly_bot(AuthorAccount::PossiblyBot, false, "possibly_bot")]
        #[case::other(AuthorAccount::Other, false, "other")]
        #[case::mirrored_other(AuthorAccount::Other, true, "other")]
        fn non_default_author_fact_survives_wire(
            #[case] author_account: AuthorAccount,
            #[case] mirrored: bool,
            #[case] wire_name: &str,
        ) {
            let payload = ChatPayload {
                author_account,
                mirrored,
                ..minimal_payload("fact")
            };

            let wire = serde_json::to_value(&payload).unwrap();
            let back: ChatPayload = serde_json::from_value(wire.clone()).unwrap();

            assert_eq!(
                (wire["author_account"].as_str(), back),
                (Some(wire_name), payload)
            );
        }

        #[test]
        fn mirrored_streamer_line_carries_only_mirrored_fact() {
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

        #[rstest]
        #[case::hash_prefixed("#FF00AA")]
        #[case::bare("FF00AA")]
        #[case::lowercase("#ff00aa")]
        fn parse_color_accepts_hex_color(#[case] valid: &str) {
            assert_eq!(ChatPayload::parse_color(valid), Some([0xFF, 0x00, 0xAA]));
        }

        #[rstest]
        #[case::short_form("FFF")]
        #[case::non_hex_digits("#XXYYZZ")]
        #[case::empty("")]
        #[case::five_digits("#FF00A")]
        #[case::seven_digits("#FF00AA0")]
        #[case::leading_multibyte("é00AA")]
        #[case::inner_multibyte("#ab€d")]
        #[case::emoji("😀ab")]
        fn parse_color_rejects_invalid_input(#[case] invalid: &str) {
            assert_eq!(ChatPayload::parse_color(invalid), None);
        }

        #[test]
        fn debug_hides_author() {
            assert!(!format!("{:?}", payload_with_planted_content()).contains(AUTHOR));
        }

        #[rstest]
        #[case::message_id("msg-42")]
        #[case::emote_id("emote-7")]
        #[case::emote_name("KEKW")]
        #[case::badge("Moderator")]
        fn debug_keeps_id_or_catalog_value(#[case] fragment: &str) {
            assert!(format!("{:?}", payload_with_planted_content()).contains(fragment));
        }
    }

    mod unified_chat_row {
        use super::*;

        #[rstest]
        #[case::mentions_between_text(
            vec![text_segment("hey "), mention("foo"), text_segment(" gg"), emote("1", "KEKW")],
            "hey @foo gg"
        )]
        #[case::lone_mention(vec![mention("solo")], "@solo")]
        #[case::emote_dropped(vec![emote("1", "KEKW")], "")]
        #[case::empty(vec![], "")]
        fn display_text_renders_text_with_mentions(
            #[case] segments: Vec<ChatSegment>,
            #[case] expected: &str,
        ) {
            assert_eq!(make_row(segments).display_text(), expected);
        }

        #[rstest]
        #[case::author(AUTHOR)]
        #[case::author_id(AUTHOR_ID)]
        fn debug_hides_author_identity(#[case] planted: &str) {
            assert!(!format!("{:?}", row_with_planted_content()).contains(planted));
        }

        #[rstest]
        #[case::row_id("test-id")]
        #[case::platform("Twitch")]
        #[case::emote_id("emote-7")]
        #[case::emote_name("KEKW")]
        fn debug_keeps_id_or_catalog_value(#[case] fragment: &str) {
            assert!(format!("{:?}", row_with_planted_content()).contains(fragment));
        }

        #[rstest]
        #[case::bot_badge("viewer", vec![UserBadge::Bot], true)]
        #[case::bot_badge_among_roles("viewer", vec![UserBadge::Moderator, UserBadge::Bot], true)]
        #[case::known_bot_name("Nightbot", vec![], true)]
        #[case::broadcaster("streamer", vec![UserBadge::Broadcaster], false)]
        #[case::viewer_with_roles(
            "viewer",
            vec![UserBadge::Moderator, UserBadge::Subscriber { months: 2 }],
            false
        )]
        #[case::bot_like_name("coolbot", vec![], false)]
        fn is_from_bot_means_bot_badge_or_known_bot_name(
            #[case] author: &str,
            #[case] badges: Vec<UserBadge>,
            #[case] expected: bool,
        ) {
            let row = UnifiedChatRow {
                author: author.to_string(),
                badges,
                ..make_row(vec![])
            };
            assert_eq!(row.is_from_bot(&[]), expected);
        }
    }

    #[rstest]
    #[case::known_name("Nightbot", true)]
    #[case::known_name_uppercase("STREAMELEMENTS", true)]
    #[case::configured_name_lowercase("myhelper", true)]
    #[case::configured_name_uppercase("MYHELPER", true)]
    #[case::known_name_prefix("nightbot_fan", false)]
    #[case::partial_known_name("night", false)]
    #[case::viewer("viewer", false)]
    #[case::empty("", false)]
    fn is_bot_account_matches_known_or_configured_name_ignoring_case(
        #[case] name: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(is_bot_account(name, &["MyHelper".to_string()]), expected);
    }

    mod chat_segment {
        use super::*;

        #[rstest]
        #[case::text(text_segment("hi"), r#"{"type":"text","text":"hi"}"#)]
        #[case::emote(emote("123", "KEKW"), r#"{"type":"emote","id":"123","name":"KEKW"}"#)]
        #[case::mention(mention("foo"), r#"{"type":"mention","username":"foo"}"#)]
        fn serializes_to_wire_shape(#[case] segment: ChatSegment, #[case] json: &str) {
            assert_eq!(
                (
                    to_string(&segment).unwrap(),
                    from_str::<ChatSegment>(json).unwrap()
                ),
                (json.to_owned(), segment)
            );
        }

        #[rstest]
        #[case::text(text_segment(BODY), "Text { text: <redacted len=13> }")]
        #[case::mention(mention(AUTHOR), "Mention { username: <redacted> }")]
        fn debug_hides_authored_content(#[case] segment: ChatSegment, #[case] expected: &str) {
            assert_eq!(format!("{segment:?}"), expected);
        }
    }

    #[test]
    fn subscriber_badge_serializes_to_wire_shape() {
        let json = r#"{"kind":"subscriber","months":12}"#;
        let badge = UserBadge::Subscriber { months: 12 };
        assert_eq!(
            (
                to_string(&badge).unwrap(),
                from_str::<UserBadge>(json).unwrap()
            ),
            (json.to_owned(), badge)
        );
    }

    mod chat_event_detail {
        use super::*;

        #[test]
        fn super_chat_serializes_to_wire_shape() {
            let json = r#"{"kind":"super_chat","micros":5000000,"currency":"USD","message":"thx"}"#;
            let detail = ChatEventDetail::SuperChat {
                amount: dollars(5),
                message: Some("thx".to_string()),
            };
            assert_eq!(
                (
                    to_string(&detail).unwrap(),
                    from_str::<ChatEventDetail>(json).unwrap()
                ),
                (json.to_owned(), detail)
            );
        }

        #[rstest]
        #[case::subscription(
            ChatEventDetail::Subscription { tier: 2, months: Some(7), message: Some(BODY.to_string()) },
            "Subscription { tier: 2, months: Some(7), message: Some(<redacted len=13>) }"
        )]
        #[case::cheer(
            ChatEventDetail::Cheer { bits: 500, message: Some(BODY.to_string()) },
            "Cheer { bits: 500, message: Some(<redacted len=13>) }"
        )]
        #[case::super_chat(
            ChatEventDetail::SuperChat { amount: dollars(5), message: Some(BODY.to_string()) },
            "SuperChat { amount_micros: 5000000, currency: \"USD\", message: Some(<redacted len=13>) }"
        )]
        #[case::member_milestone(
            ChatEventDetail::MemberMilestone { months: 12, message: Some(BODY.to_string()) },
            "MemberMilestone { months: 12, message: Some(<redacted len=13>) }"
        )]
        fn debug_hides_message_of_carrying_variant(
            #[case] detail: ChatEventDetail,
            #[case] expected: &str,
        ) {
            assert_eq!(format!("{detail:?}"), expected);
        }

        #[rstest]
        #[case::absent(None, "message: None")]
        #[case::empty(Some(String::new()), "message: Some(<redacted len=0>)")]
        fn debug_distinguishes_absent_message_from_empty(
            #[case] message: Option<String>,
            #[case] expected: &str,
        ) {
            let detail = ChatEventDetail::Cheer { bits: 1, message };
            assert!(format!("{detail:?}").contains(expected));
        }

        #[test]
        fn debug_keeps_raid_viewer_count() {
            assert!(format!("{:?}", ChatEventDetail::Raid { viewer_count: 128 }).contains("128"));
        }
    }

    #[test]
    fn chat_reply_debug_hides_parent_content() {
        let reply = ChatReply {
            parent_author: AUTHOR.to_string(),
            parent_text: BODY.to_string(),
        };
        assert_eq!(
            format!("{reply:?}"),
            "ChatReply { parent_author: <redacted>, parent_text: <redacted len=13> }"
        );
    }

    mod chat_moderation_action {
        use super::*;

        fn remove(user_id: Option<&str>, user_name: &str) -> ChatModerationAction {
            ChatModerationAction::RemoveUser {
                user_id: user_id.map(str::to_string),
                user_name: user_name.to_string(),
                removal: UserRemoval::Timeout,
            }
        }

        #[rstest]
        #[case::delete_message(
            ChatModerationAction::DeleteMessage { message_id: "m1".to_string() },
            "delete_message"
        )]
        #[case::timeout_with_id(remove(Some("u-1"), "bob"), "remove_user")]
        #[case::ban_without_id(
            ChatModerationAction::RemoveUser {
                user_id: None,
                user_name: "eve".to_string(),
                removal: UserRemoval::Ban,
            },
            "remove_user"
        )]
        #[case::clear_chat(ChatModerationAction::ClearChat, "clear_chat")]
        fn payload_envelope_round_trips_with_type_tag(
            #[case] action: ChatModerationAction,
            #[case] tag: &str,
        ) {
            let payload = ChatModerationPayload {
                action: action.clone(),
            };
            let envelope = serde_json::json!({ ChatModerationPayload::KEY: payload });
            let stored = &envelope[ChatModerationPayload::KEY];

            let back: ChatModerationPayload = serde_json::from_value(stored.clone()).unwrap();
            assert_eq!(
                (stored["action"]["type"].as_str(), back.action),
                (Some(tag), action)
            );
        }

        #[rstest]
        #[case::ban_with_id(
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
            })
        )]
        #[case::timeout_without_id(
            remove(None, "bob"),
            serde_json::json!({
                "type": "remove_user",
                "user_name": "bob",
                "removal": "timeout",
            })
        )]
        fn remove_user_wire_shape_names_removal_omitting_absent_user_id(
            #[case] action: ChatModerationAction,
            #[case] wire: serde_json::Value,
        ) {
            assert_eq!(serde_json::to_value(&action).unwrap(), wire);
        }

        #[test]
        fn debug_hides_removed_user_identity() {
            assert_eq!(
                format!("{:?}", remove(Some(AUTHOR_ID), AUTHOR)),
                "RemoveUser { user_id: Some(<redacted>), user_name: <redacted>, removal: Timeout }"
            );
        }

        #[test]
        fn debug_keeps_deleted_message_id() {
            let action = ChatModerationAction::DeleteMessage {
                message_id: "m1".to_string(),
            };
            assert!(format!("{action:?}").contains("m1"));
        }

        #[rstest]
        #[case::id_match_with_renamed_author(
            remove(Some("u1"), "OldName"),
            Some("u1"),
            "NewName",
            true
        )]
        #[case::id_mismatch_with_same_name(remove(Some("u1"), "bob"), Some("u2"), "bob", false)]
        #[case::author_without_id_falls_back_to_name(remove(Some("u1"), "bob"), None, "BOB", true)]
        #[case::removal_without_id_falls_back_to_name(remove(None, "Bob"), Some("u1"), "bob", true)]
        #[case::no_ids_and_different_names(remove(None, "bob"), None, "alice", false)]
        #[case::name_fallback_folds_ascii_case_only(
            remove(None, "стрімер"),
            None,
            "Стрімер",
            false
        )]
        #[case::message_delete(
            ChatModerationAction::DeleteMessage { message_id: "u1".to_string() },
            Some("u1"),
            "bob",
            false
        )]
        #[case::chat_clear(ChatModerationAction::ClearChat, Some("u1"), "bob", false)]
        fn removes_author_matches_by_id_then_by_name_for_user_removals_only(
            #[case] action: ChatModerationAction,
            #[case] author_id: Option<&str>,
            #[case] author_name: &str,
            #[case] expected: bool,
        ) {
            assert_eq!(action.removes_author(author_id, author_name), expected);
        }
    }

    mod chat_viewer {
        use super::*;

        #[test]
        fn attached_viewer_reads_back_unchanged() {
            let mut payload = serde_json::json!({ "message": "hi" });
            let viewer = ChatViewer {
                first_message: true,
                ..ChatViewer::new("4145994", "viewer32")
            };
            viewer.attach(&mut payload);
            assert_eq!(ChatViewer::read(&payload), Some(viewer));
        }

        #[test]
        fn attach_keeps_other_payload_fields() {
            let mut payload = serde_json::json!({ "message": "hi" });
            ChatViewer::new("4145994", "viewer32").attach(&mut payload);
            assert_eq!(payload["message"], "hi");
        }

        #[test]
        fn attach_replaces_envelope_already_on_payload() {
            let mut payload = serde_json::json!({});
            ChatViewer::new("1", "old").attach(&mut payload);
            let restamped = ChatViewer {
                first_message: true,
                ..ChatViewer::new("1", "old")
            };
            restamped.attach(&mut payload);
            assert_eq!(ChatViewer::read(&payload), Some(restamped));
        }

        #[rstest]
        #[case::null(serde_json::Value::Null)]
        #[case::string(serde_json::json!("text"))]
        #[case::array(serde_json::json!([1, 2]))]
        fn attach_to_non_object_payload_leaves_it_untouched(#[case] original: serde_json::Value) {
            let mut payload = original.clone();
            ChatViewer::new("1", "viewer").attach(&mut payload);
            assert_eq!(payload, original);
        }

        #[rstest]
        #[case::missing(serde_json::json!({}))]
        #[case::profile_without_envelope(serde_json::json!({ "user": { "id": "1", "login": "viewer" } }))]
        #[case::envelope_not_object(serde_json::json!({ ChatViewer::KEY: "1" }))]
        #[case::missing_id(serde_json::json!({ ChatViewer::KEY: { "name": "viewer" } }))]
        #[case::numeric_id(serde_json::json!({ ChatViewer::KEY: { "id": 7, "name": "viewer" } }))]
        #[case::anonymous(serde_json::json!({ ChatViewer::KEY: { "id": "", "name": "viewer" } }))]
        fn read_returns_none_for_unusable_envelope(#[case] payload: serde_json::Value) {
            assert_eq!(ChatViewer::read(&payload), None);
        }

        #[test]
        fn envelope_without_first_message_flag_reads_as_not_first() {
            let payload = serde_json::json!({ ChatViewer::KEY: { "id": "1", "name": "viewer" } });
            assert_eq!(
                ChatViewer::read(&payload).map(|v| v.first_message),
                Some(false)
            );
        }

        #[test]
        fn debug_never_carries_viewer_name() {
            let rendered = format!("{:?}", ChatViewer::new("4145994", "SecretName"));
            assert!(!rendered.contains("SecretName"), "{rendered}");
        }
    }

    mod chat_viewer_profile {
        use super::*;

        fn profile(login: &str, roles: &[&str]) -> ChatViewerProfile {
            ChatViewerProfile {
                login: login.to_owned(),
                roles: roles.iter().map(|role| (*role).to_owned()).collect(),
            }
        }

        #[test]
        fn read_returns_profile_beside_other_user_fields() {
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

        #[rstest]
        #[case::no_login(serde_json::json!({ "roles": ["vip"] }), profile("", &["vip"]))]
        #[case::no_roles(serde_json::json!({ "login": "alice" }), profile("alice", &[]))]
        #[case::empty_values(serde_json::json!({ "login": "", "roles": [] }), profile("", &[]))]
        fn read_fills_absent_login_or_roles_as_empty(
            #[case] user: serde_json::Value,
            #[case] expected: ChatViewerProfile,
        ) {
            let payload = serde_json::json!({ ChatViewerProfile::KEY: user });
            assert_eq!(ChatViewerProfile::read(&payload), expected);
        }

        #[rstest]
        #[case::missing(serde_json::json!({}))]
        #[case::null_payload(serde_json::Value::Null)]
        #[case::string_profile(serde_json::json!({ ChatViewerProfile::KEY: "alice" }))]
        #[case::null_profile(serde_json::json!({ ChatViewerProfile::KEY: null }))]
        #[case::numeric_login(serde_json::json!({ ChatViewerProfile::KEY: { "login": 7, "roles": ["vip"] } }))]
        #[case::null_login(serde_json::json!({ ChatViewerProfile::KEY: { "login": null, "roles": ["vip"] } }))]
        #[case::string_roles(serde_json::json!({ ChatViewerProfile::KEY: { "login": "alice", "roles": "vip" } }))]
        #[case::mixed_roles(serde_json::json!({ ChatViewerProfile::KEY: { "login": "alice", "roles": ["vip", 3] } }))]
        fn read_returns_empty_profile_for_missing_or_mistyped_profile(
            #[case] payload: serde_json::Value,
        ) {
            assert_eq!(
                ChatViewerProfile::read(&payload),
                ChatViewerProfile::default()
            );
        }

        #[test]
        fn debug_hides_login() {
            assert!(
                !format!("{:?}", profile("SecretLogin", &["moderator"])).contains("SecretLogin")
            );
        }

        #[test]
        fn debug_keeps_roles() {
            assert!(format!("{:?}", profile("SecretLogin", &["moderator"])).contains("moderator"));
        }
    }
}
