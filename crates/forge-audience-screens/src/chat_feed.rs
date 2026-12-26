use forge_integration_presence::BadgeKind;
use std::collections::{BTreeMap, HashMap, VecDeque};

use forge_components::tr;
use forge_events::{ActionStarted, CommandMatched, Event, PlatformDataErased, TypedEvent};
use forge_types::{
    ChatEventDetail, ChatModerationAction, ChatModerationPayload, ChatPayload, ChatReply,
    ChatViewer, EventId, PlatformId, UnifiedChatRow, UserBadge,
};
use gpui::{EventEmitter, Rgba, SharedString};
use time::OffsetDateTime;

use crate::chat_author::AuthorKey;
use crate::chat_row::ChatBody;
use crate::platform_erasure::erased_platform;

pub(crate) use forge_storage::DEFAULT_CHAT_HISTORY_DISPLAY_LIMIT as DEFAULT_DISPLAY_LIMIT;

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub(crate) id: SharedString,
    pub(crate) event_id: EventId,
    pub(crate) received_at: OffsetDateTime,
    pub(crate) platform: PlatformId,
    pub(crate) badges: Vec<BadgeKind>,
    pub(crate) username: SharedString,
    pub(crate) author_id: Option<SharedString>,
    pub(crate) author_color: Option<Rgba>,
    pub(crate) body: ChatBody,
    pub(crate) is_event: bool,
    pub(crate) is_bot: bool,
    pub(crate) moderated: bool,
    pub(crate) reply: Option<(SharedString, SharedString)>,
}

impl ChatMessage {
    pub(crate) fn author_key(&self) -> Option<AuthorKey> {
        AuthorKey::resolve(self.platform, self.author_id.as_ref(), &self.username)
    }

    pub(crate) fn matches_query(&self, query: &str) -> bool {
        let body_text = match &self.body {
            ChatBody::Message(text) => text.as_ref(),
            ChatBody::Command { command, .. } => command.as_ref(),
            ChatBody::Cheer { text, .. } => text.as_ref(),
            ChatBody::Subscription {
                descriptor,
                message,
                ..
            } => message.as_ref().map_or(descriptor.as_ref(), AsRef::as_ref),
            ChatBody::Raid { descriptor, .. } => descriptor.as_ref(),
        };
        forge_components::contains_folded(&self.username, query)
            || forge_components::contains_folded(body_text, query)
    }

    pub fn from_row(row: &UnifiedChatRow) -> ChatMessage {
        let moderation = &row.moderation;
        ChatMessage {
            id: row.id.clone().into(),
            event_id: row.event_id,
            received_at: row.received_at,
            platform: row.source,
            badges: row.badges.iter().filter_map(badge_kind).collect(),
            username: row.author.clone().into(),
            author_id: row.author_id.clone().map(SharedString::from),
            author_color: row.author_color.map(rgb_channels),
            body: event_body(row),
            is_event: row.is_event,
            is_bot: row.is_from_bot(&[]),
            moderated: moderation.deleted || moderation.timed_out || moderation.banned,
            reply: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AuthorActivity {
    pub(crate) name: SharedString,
    pub(crate) message_count: usize,
    pub(crate) last_seq: u64,
    pub(crate) role: Option<BadgeKind>,
    pub(crate) last_received_at: OffsetDateTime,
}

#[derive(Default)]
pub(crate) struct AuthorIndex {
    by_key: HashMap<AuthorKey, AuthorActivity>,
    by_recency: BTreeMap<u64, AuthorKey>,
}

impl AuthorIndex {
    pub(crate) fn get(&self, key: &AuthorKey) -> Option<&AuthorActivity> {
        self.by_key.get(key)
    }

    pub(crate) fn len(&self) -> usize {
        self.by_key.len()
    }

    pub(crate) fn newest_first(&self) -> impl Iterator<Item = (&AuthorKey, &AuthorActivity)> {
        self.by_recency
            .values()
            .rev()
            .filter_map(|key| self.by_key.get(key).map(|activity| (key, activity)))
    }

    pub(crate) fn newest(&self) -> Option<(&AuthorKey, &AuthorActivity)> {
        self.newest_first().next()
    }

    fn record(&mut self, seq: u64, message: &ChatMessage) {
        let Some(key) = message.author_key() else {
            return;
        };
        let role = message.badges.first().copied();
        match self.by_key.get_mut(&key) {
            Some(activity) => {
                self.by_recency.remove(&activity.last_seq);
                activity.name = message.username.clone();
                activity.message_count += 1;
                activity.last_seq = seq;
                activity.role = role;
                activity.last_received_at = message.received_at;
            }
            None => {
                self.by_key.insert(
                    key.clone(),
                    AuthorActivity {
                        name: message.username.clone(),
                        message_count: 1,
                        last_seq: seq,
                        role,
                        last_received_at: message.received_at,
                    },
                );
            }
        }
        self.by_recency.insert(seq, key);
    }

    fn forget_oldest(&mut self, message: &ChatMessage) {
        let Some(key) = message.author_key() else {
            return;
        };
        let Some(activity) = self.by_key.get_mut(&key) else {
            return;
        };
        activity.message_count = activity.message_count.saturating_sub(1);
        if activity.message_count == 0 {
            self.by_recency.remove(&activity.last_seq);
            self.by_key.remove(&key);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FeedGap {
    pub(crate) messages: u64,
    pub(crate) events: u64,
}

impl FeedGap {
    pub(crate) fn is_empty(&self) -> bool {
        self.messages == 0 && self.events == 0
    }

    pub(crate) fn absorb(&mut self, other: FeedGap) {
        self.messages = self.messages.saturating_add(other.messages);
        self.events = self.events.saturating_add(other.events);
    }

    pub(crate) fn label(&self) -> String {
        let messages = i64::try_from(self.messages).unwrap_or(i64::MAX);
        let events = i64::try_from(self.events).unwrap_or(i64::MAX);
        match (self.messages, self.events) {
            (_, 0) => tr!("chat_gap_messages", count = messages),
            (0, _) => tr!("chat_gap_events", count = events),
            _ => tr!("chat_gap_both", messages = messages, events = events),
        }
    }
}

pub struct ChatFeed {
    messages: VecDeque<ChatMessage>,
    capacity: usize,
    start_seq: u64,
    authors: AuthorIndex,
    gaps: BTreeMap<u64, FeedGap>,
}

impl EventEmitter<PlatformDataErased> for ChatFeed {}

impl Default for ChatFeed {
    fn default() -> Self {
        Self {
            messages: VecDeque::new(),
            capacity: DEFAULT_DISPLAY_LIMIT as usize,
            start_seq: 0,
            authors: AuthorIndex::default(),
            gaps: BTreeMap::new(),
        }
    }
}

impl ChatFeed {
    pub(crate) fn messages(&self) -> &VecDeque<ChatMessage> {
        &self.messages
    }

    pub(crate) fn latest_message_id_of(&self, key: &AuthorKey) -> Option<String> {
        self.messages
            .iter()
            .rev()
            .find(|message| message.author_key().as_ref() == Some(key))
            .map(|message| message.id.to_string())
    }

    pub(crate) fn authors(&self) -> &AuthorIndex {
        &self.authors
    }

    pub(crate) fn start_seq(&self) -> u64 {
        self.start_seq
    }

    pub(crate) fn end_seq(&self) -> u64 {
        self.start_seq + self.messages.len() as u64
    }

    pub(crate) fn get(&self, seq: u64) -> Option<&ChatMessage> {
        let offset = usize::try_from(seq.checked_sub(self.start_seq)?).ok()?;
        self.messages.get(offset)
    }

    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        self.evict_overflow();
    }

    pub(crate) fn push(&mut self, message: ChatMessage) {
        let seq = self.end_seq();
        self.authors.record(seq, &message);
        self.messages.push_back(message);
        self.evict_overflow();
    }

    pub fn seed(&mut self, history: Vec<ChatMessage>) {
        let live = std::mem::take(&mut self.messages);
        let shift = (live.len() + history.len()) as u64;
        let gaps = std::mem::take(&mut self.gaps);
        self.start_seq += live.len() as u64;
        self.authors = AuthorIndex::default();
        for message in history.into_iter().chain(live) {
            self.push(message);
        }
        self.gaps = gaps
            .into_iter()
            .map(|(seq, gap)| (seq + shift, gap))
            .filter(|(seq, _)| *seq >= self.start_seq)
            .collect();
    }

    fn evict_overflow(&mut self) {
        let mut evicted = false;
        while self.messages.len() > self.capacity {
            let Some(oldest) = self.messages.pop_front() else {
                break;
            };
            self.authors.forget_oldest(&oldest);
            self.start_seq += 1;
            evicted = true;
        }
        if evicted {
            self.gaps = self.gaps.split_off(&self.start_seq);
        }
    }

    pub(crate) fn record_gap(&mut self, gap: FeedGap) -> bool {
        if gap.is_empty() {
            return false;
        }
        let at = self.end_seq();
        self.gaps.entry(at).or_default().absorb(gap);
        true
    }

    pub(crate) fn gap_before(&self, after: Option<u64>, seq: u64) -> FeedGap {
        let from = after.map_or(self.start_seq, |after| after.saturating_add(1));
        let mut total = FeedGap::default();
        if from > seq {
            return total;
        }
        for gap in self.gaps.range(from..=seq).map(|(_, gap)| gap) {
            total.absorb(*gap);
        }
        total
    }

    pub(crate) fn apply_event(&mut self, event: &Event) -> bool {
        if let Some(message) = Self::message_from_event(event) {
            self.push(message);
            return true;
        }
        if let Some(value) = event.payload.get(ChatModerationPayload::KEY)
            && let Ok(payload) = serde_json::from_value::<ChatModerationPayload>(value.clone())
            && let Some(platform) = event.source.to_platform_id()
        {
            return match &payload.action {
                ChatModerationAction::DeleteMessage { message_id } => {
                    self.mark_deleted(platform, message_id)
                }
                ChatModerationAction::RemoveUser { .. } => {
                    self.mark_user(platform, &payload.action)
                }
                ChatModerationAction::ClearChat => self.clear_platform(platform),
            };
        }
        let Some(caused_by) = event.caused_by else {
            return false;
        };
        if let Some(matched) = CommandMatched::from_event(event) {
            return self.mark_command(caused_by, &matched.command);
        }
        if let Some(started) = ActionStarted::from_event(event) {
            return self.set_triggered(caused_by, &started.action_name);
        }
        false
    }

    pub(crate) fn annotates_rows(event: &Event) -> bool {
        let moderation = event.source.to_platform_id().is_some()
            && event.payload.get(ChatModerationPayload::KEY).is_some();
        let run_mark = event.caused_by.is_some() && marks_chat_run(event);
        moderation || run_mark || Self::is_erasure(event)
    }

    pub(crate) fn is_erasure(event: &Event) -> bool {
        erased_platform(event).is_some()
    }

    pub(crate) fn forget_platform(&mut self, platform: PlatformId) -> bool {
        if !self
            .messages
            .iter()
            .any(|message| message.platform == platform)
        {
            return false;
        }
        self.start_seq = self.end_seq();
        let kept: Vec<ChatMessage> = std::mem::take(&mut self.messages)
            .into_iter()
            .filter(|message| message.platform != platform)
            .collect();
        self.authors = AuthorIndex::default();
        self.gaps.clear();
        for message in kept {
            self.push(message);
        }
        true
    }

    pub(crate) fn is_message(event: &Event) -> bool {
        event.source.to_platform_id().is_some() && event.payload.get(ChatPayload::KEY).is_some()
    }

    fn set_triggered(&mut self, event_id: EventId, action_name: &str) -> bool {
        let Some(message) = self
            .messages
            .iter_mut()
            .rev()
            .find(|m| m.event_id == event_id)
        else {
            return false;
        };
        match &mut message.body {
            ChatBody::Subscription { triggered, .. }
            | ChatBody::Raid { triggered, .. }
            | ChatBody::Command { triggered, .. } => {
                *triggered = Some(action_name.into());
                true
            }
            ChatBody::Message(_) | ChatBody::Cheer { .. } => false,
        }
    }

    fn mark_command(&mut self, event_id: EventId, command: &str) -> bool {
        let Some(message) = self
            .messages
            .iter_mut()
            .rev()
            .find(|m| m.event_id == event_id)
        else {
            return false;
        };
        let triggered = match &message.body {
            ChatBody::Command { triggered, .. } => triggered.clone(),
            _ => None,
        };
        message.body = ChatBody::Command {
            command: command.into(),
            triggered,
        };
        true
    }

    pub(crate) fn mark_deleted(&mut self, platform: PlatformId, msg_id: &str) -> bool {
        if msg_id.is_empty() {
            return false;
        }
        self.moderate_where(|m| m.platform == platform && m.id == msg_id)
    }

    fn mark_user(&mut self, platform: PlatformId, removal: &ChatModerationAction) -> bool {
        self.moderate_where(|m| {
            m.platform == platform && removal.removes_author(m.author_id.as_deref(), &m.username)
        })
    }

    fn clear_platform(&mut self, platform: PlatformId) -> bool {
        self.moderate_where(|m| m.platform == platform)
    }

    fn moderate_where(&mut self, matches: impl Fn(&ChatMessage) -> bool) -> bool {
        let mut changed = false;
        for message in &mut self.messages {
            if !message.moderated && matches(message) {
                message.moderated = true;
                changed = true;
            }
        }
        changed
    }

    fn message_from_event(event: &Event) -> Option<ChatMessage> {
        let source = event.source.to_platform_id()?;
        let chat_value = event.payload.get(ChatPayload::KEY)?;
        let payload: ChatPayload = serde_json::from_value(chat_value.clone()).ok()?;
        let row = row_from_payload(source, event, payload);
        let mut message = ChatMessage::from_row(&row);
        if let Some(reply_value) = event.payload.get(ChatReply::KEY)
            && let Ok(reply) = serde_json::from_value::<ChatReply>(reply_value.clone())
        {
            message.reply = Some((reply.parent_author.into(), reply.parent_text.into()));
        }
        Some(message)
    }
}

fn row_from_payload(source: PlatformId, event: &Event, payload: ChatPayload) -> UnifiedChatRow {
    let author_color = payload
        .author_color
        .as_deref()
        .and_then(ChatPayload::parse_color);
    UnifiedChatRow {
        id: payload.platform_msg_id,
        event_id: event.id,
        source,
        received_at: event.timestamp,
        author: payload.author,
        author_id: ChatViewer::read(&event.payload).map(|viewer| viewer.id),
        author_color,
        body_segments: payload.segments,
        badges: payload.badges,
        is_event: payload.is_event,
        event_detail: payload.event_detail,
        moderation: payload.moderation,
    }
}

fn rgb_channels([r, g, b]: [u8; 3]) -> Rgba {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: 1.0,
    }
}

fn badge_kind(badge: &UserBadge) -> Option<BadgeKind> {
    match badge {
        UserBadge::Broadcaster => Some(BadgeKind::Broadcaster),
        UserBadge::Moderator => Some(BadgeKind::Moderator),
        UserBadge::Vip => Some(BadgeKind::Vip),
        UserBadge::Subscriber { .. } => Some(BadgeKind::Subscriber),
        UserBadge::Bot => Some(BadgeKind::Bot),
        UserBadge::Partner => Some(BadgeKind::Partner),
        UserBadge::Premium => Some(BadgeKind::Premium),
        UserBadge::Founder => Some(BadgeKind::Founder),
        UserBadge::Turbo => Some(BadgeKind::Turbo),
        UserBadge::HypeTrain => Some(BadgeKind::HypeTrain),
        UserBadge::Bits { .. } => Some(BadgeKind::Bits),
        UserBadge::BitsLeader { .. } => Some(BadgeKind::BitsLeader),
        UserBadge::Member { .. } => None,
    }
}

fn event_body(row: &UnifiedChatRow) -> ChatBody {
    match &row.event_detail {
        None => ChatBody::Message(row.display_text().into()),
        Some(ChatEventDetail::Subscription {
            tier,
            months,
            message,
        }) => ChatBody::Subscription {
            descriptor: descriptor(tr!("chat_event_subscribed", tier = i64::from(*tier))),
            months: *months,
            message: message.clone().map(SharedString::from),
            triggered: None,
        },
        Some(ChatEventDetail::Raid { viewer_count }) => ChatBody::Raid {
            descriptor: descriptor(tr!("chat_event_raided")),
            viewers: tr!(
                "chat_event_viewers",
                viewers = i64::try_from(*viewer_count).unwrap_or(i64::MAX)
            )
            .into(),
            triggered: None,
        },
        Some(ChatEventDetail::Cheer { bits, message }) => ChatBody::Cheer {
            descriptor: descriptor(tr!("chat_event_cheered")),
            bits: *bits,
            text: message.clone().map(SharedString::from).unwrap_or_default(),
        },
        Some(ChatEventDetail::SuperChat { amount, message }) => ChatBody::Subscription {
            descriptor: descriptor(tr!("chat_event_super_chat", amount = amount.formatted())),
            months: None,
            message: message.clone().map(SharedString::from),
            triggered: None,
        },
        Some(ChatEventDetail::NewMember { .. }) => ChatBody::Subscription {
            descriptor: descriptor(tr!("chat_event_new_member")),
            months: None,
            message: None,
            triggered: None,
        },
        Some(ChatEventDetail::MemberMilestone { months, message }) => ChatBody::Subscription {
            descriptor: descriptor(tr!("chat_event_member_milestone")),
            months: Some(*months),
            message: message.clone().map(SharedString::from),
            triggered: None,
        },
    }
}

fn marks_chat_run(event: &Event) -> bool {
    matches!(
        event.kind.as_str(),
        CommandMatched::KIND | ActionStarted::KIND
    )
}

fn descriptor(text: String) -> SharedString {
    format!(" {text}").into()
}

#[cfg(test)]
mod tests {
    use crate::chat_row::ChatBody;
    use forge_events::{ActionStarted, CommandMatched, Event, EventSource, TypedEvent};
    use forge_integration_presence::BadgeKind;
    use forge_types::{
        AuthorAccount, ChatEventDetail, ChatModerationAction, ChatModerationPayload, ChatPayload,
        ChatReply, ChatSegment, ChatViewer, CurrencyCode, EventId, ModerationMarks, MoneyAmount,
        PlatformId, UnifiedChatRow, UserBadge, UserRemoval,
    };
    use time::OffsetDateTime;

    use gpui::SharedString;

    use super::{ChatFeed, ChatMessage, FeedGap, badge_kind, event_body};
    use crate::chat_author::AuthorKey;

    fn message_with(event_id: EventId, body: ChatBody) -> ChatMessage {
        ChatMessage {
            id: "id".into(),
            event_id,
            received_at: OffsetDateTime::from_unix_timestamp(0).unwrap(),
            platform: PlatformId::Twitch,
            badges: vec![],
            username: "user".into(),
            author_id: None,
            author_color: None,
            body,
            is_event: false,
            is_bot: false,
            moderated: false,
            reply: None,
        }
    }

    fn chat_event(reply: Option<serde_json::Value>) -> Event {
        let payload = ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: "m1".to_string(),
            author: "bob".to_string(),
            author_color: None,
            segments: vec![ChatSegment::Text {
                text: "hi".to_string(),
            }],
            badges: vec![],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::default(),
            mirrored: false,
        };
        let mut envelope = serde_json::json!({ ChatPayload::KEY: payload });
        if let Some(value) = reply {
            envelope[ChatReply::KEY] = value;
        }
        Event::new(EventSource::Twitch, "chat.message", envelope)
    }

    fn feed_row(id: &str, source: PlatformId, author: &str) -> UnifiedChatRow {
        UnifiedChatRow {
            id: id.to_string(),
            source,
            author: author.to_string(),
            ..row(None, vec![], vec![])
        }
    }

    fn moderated_by_id(feed: &ChatFeed, id: &str) -> bool {
        feed.messages()
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .moderated
    }

    fn row(
        event_detail: Option<ChatEventDetail>,
        segments: Vec<ChatSegment>,
        badges: Vec<UserBadge>,
    ) -> UnifiedChatRow {
        UnifiedChatRow {
            id: "id".to_string(),
            event_id: EventId::new(),
            source: PlatformId::Twitch,
            received_at: OffsetDateTime::from_unix_timestamp(0).unwrap(),
            author: "user".to_string(),
            author_id: None,
            author_color: None,
            body_segments: segments,
            badges,
            is_event: event_detail.is_some(),
            event_detail,
            moderation: ModerationMarks::default(),
        }
    }

    #[test]
    fn event_body_maps_each_event_detail_variant() {
        let plain = row(
            None,
            vec![
                ChatSegment::Text {
                    text: "hello ".to_string(),
                },
                ChatSegment::Mention {
                    username: "bob".to_string(),
                },
            ],
            vec![],
        );
        match event_body(&plain) {
            ChatBody::Message(text) => assert_eq!(text, "hello @bob"),
            _ => panic!("None event_detail must map to ChatBody::Message"),
        }

        let subscription = row(
            Some(ChatEventDetail::Subscription {
                tier: 1,
                months: Some(6),
                message: Some("hi".to_string()),
            }),
            vec![],
            vec![],
        );
        match event_body(&subscription) {
            ChatBody::Subscription {
                months, message, ..
            } => {
                assert_eq!(months, Some(6));
                assert_eq!(message, Some("hi".into()));
            }
            _ => panic!("Subscription must map to ChatBody::Subscription"),
        }

        let raid = row(
            Some(ChatEventDetail::Raid { viewer_count: 50 }),
            vec![],
            vec![],
        );
        assert!(
            matches!(event_body(&raid), ChatBody::Raid { .. }),
            "Raid must map to ChatBody::Raid"
        );

        let cheer = row(
            Some(ChatEventDetail::Cheer {
                bits: 250,
                message: Some("pog".to_string()),
            }),
            vec![],
            vec![],
        );
        match event_body(&cheer) {
            ChatBody::Cheer { bits, text, .. } => {
                assert_eq!(bits, 250);
                assert_eq!(text, "pog");
            }
            _ => panic!("Cheer must map to ChatBody::Cheer"),
        }

        let cheer_no_message = row(
            Some(ChatEventDetail::Cheer {
                bits: 1,
                message: None,
            }),
            vec![],
            vec![],
        );
        match event_body(&cheer_no_message) {
            ChatBody::Cheer { bits, text, .. } => {
                assert_eq!(bits, 1);
                assert_eq!(text, "", "absent cheer message maps to empty text");
            }
            _ => panic!("Cheer without a message must still map to ChatBody::Cheer"),
        }

        crate::test_support::install_language(forge_storage::Language::En);
        let super_chat = row(
            Some(ChatEventDetail::SuperChat {
                amount: MoneyAmount::from_micros(5_000_000, CurrencyCode::parse("USD").unwrap()),
                message: Some("thx".to_string()),
            }),
            vec![],
            vec![],
        );
        match event_body(&super_chat) {
            ChatBody::Subscription {
                months,
                message,
                descriptor,
                ..
            } => {
                assert_eq!(months, None);
                assert_eq!(message, Some("thx".into()));
                assert!(descriptor.contains("$5"), "{descriptor}");
                assert!(!descriptor.contains("USD"), "{descriptor}");
            }
            _ => panic!("SuperChat must map to ChatBody::Subscription"),
        }

        let new_member = row(
            Some(ChatEventDetail::NewMember {
                level: "gold".to_string(),
            }),
            vec![],
            vec![],
        );
        match event_body(&new_member) {
            ChatBody::Subscription {
                months, message, ..
            } => {
                assert_eq!(months, None);
                assert_eq!(message, None);
            }
            _ => panic!("NewMember must map to ChatBody::Subscription"),
        }

        let milestone = row(
            Some(ChatEventDetail::MemberMilestone {
                months: 9,
                message: None,
            }),
            vec![],
            vec![],
        );
        match event_body(&milestone) {
            ChatBody::Subscription { months, .. } => assert_eq!(months, Some(9)),
            _ => panic!("MemberMilestone must map to ChatBody::Subscription"),
        }
    }

    #[test]
    fn badge_kind_maps_every_user_badge_with_member_hidden() {
        let cases = [
            (UserBadge::Broadcaster, Some(BadgeKind::Broadcaster)),
            (UserBadge::Moderator, Some(BadgeKind::Moderator)),
            (UserBadge::Vip, Some(BadgeKind::Vip)),
            (
                UserBadge::Subscriber { months: 3 },
                Some(BadgeKind::Subscriber),
            ),
            (UserBadge::Bot, Some(BadgeKind::Bot)),
            (UserBadge::Partner, Some(BadgeKind::Partner)),
            (UserBadge::Premium, Some(BadgeKind::Premium)),
            (UserBadge::Founder, Some(BadgeKind::Founder)),
            (UserBadge::Turbo, Some(BadgeKind::Turbo)),
            (UserBadge::HypeTrain, Some(BadgeKind::HypeTrain)),
            (UserBadge::Bits { amount: 100 }, Some(BadgeKind::Bits)),
            (
                UserBadge::BitsLeader { rank: 1 },
                Some(BadgeKind::BitsLeader),
            ),
            (
                UserBadge::Member {
                    level: "gold".to_string(),
                },
                None,
            ),
        ];
        for (badge, expected) in cases {
            assert_eq!(
                badge_kind(&badge),
                expected,
                "mapping mismatch for {badge:?}"
            );
        }
    }

    #[test]
    fn is_bot_flags_a_bot_badge_or_a_known_bot_account() {
        let cases = [
            ("user", vec![UserBadge::Bot], true),
            ("Nightbot", vec![], true),
            ("user", vec![UserBadge::Moderator], false),
        ];
        for (author, badges, expected) in cases {
            let message = ChatMessage::from_row(&UnifiedChatRow {
                author: author.to_string(),
                ..row(None, vec![], badges.clone())
            });
            assert_eq!(
                message.is_bot, expected,
                "is_bot mismatch for {author:?} {badges:?}"
            );
        }
    }

    #[test]
    fn from_row_moderated_is_true_when_any_moderation_flag_is_set() {
        let cases = [
            (ModerationMarks::default(), false),
            (
                ModerationMarks {
                    deleted: true,
                    ..Default::default()
                },
                true,
            ),
            (
                ModerationMarks {
                    timed_out: true,
                    ..Default::default()
                },
                true,
            ),
            (
                ModerationMarks {
                    banned: true,
                    ..Default::default()
                },
                true,
            ),
        ];
        for (marks, expected) in cases {
            let mut r = row(None, vec![], vec![]);
            r.moderation = marks.clone();
            assert_eq!(
                ChatMessage::from_row(&r).moderated,
                expected,
                "marks={marks:?}"
            );
        }
    }

    fn moderated_on(feed: &ChatFeed, platform: PlatformId, id: &str) -> bool {
        feed.messages()
            .iter()
            .find(|m| m.platform == platform && m.id == id)
            .unwrap()
            .moderated
    }

    fn remove_user(user_id: Option<&str>, user_name: &str) -> ChatModerationAction {
        ChatModerationAction::RemoveUser {
            user_id: user_id.map(str::to_string),
            user_name: user_name.to_string(),
            removal: UserRemoval::Ban,
        }
    }

    #[test]
    fn mark_deleted_flips_only_the_message_with_matching_id_on_its_platform() {
        let mut feed = ChatFeed::default();
        feed.push(ChatMessage::from_row(&feed_row(
            "m1",
            PlatformId::Twitch,
            "alice",
        )));
        feed.push(ChatMessage::from_row(&feed_row(
            "m2",
            PlatformId::Twitch,
            "bob",
        )));
        feed.push(ChatMessage::from_row(&feed_row(
            "m1",
            PlatformId::YouTube,
            "carol",
        )));

        feed.mark_deleted(PlatformId::Twitch, "m1");

        assert_eq!(
            [
                moderated_on(&feed, PlatformId::Twitch, "m1"),
                moderated_on(&feed, PlatformId::Twitch, "m2"),
                moderated_on(&feed, PlatformId::YouTube, "m1"),
            ],
            [true, false, false]
        );
    }

    #[test]
    fn a_delete_event_from_another_platform_leaves_a_row_with_the_same_id() {
        let mut feed = ChatFeed::default();
        feed.push(ChatMessage::from_row(&feed_row(
            "m1",
            PlatformId::Twitch,
            "alice",
        )));
        let youtube_delete = Event::new(
            EventSource::YouTube,
            "chat.moderation",
            serde_json::json!({ ChatModerationPayload::KEY: ChatModerationPayload {
                action: ChatModerationAction::DeleteMessage {
                    message_id: "m1".to_owned(),
                },
            } }),
        );

        let changed = feed.apply_event(&youtube_delete);

        assert!(!changed);
        assert!(!moderated_on(&feed, PlatformId::Twitch, "m1"));
    }

    #[test]
    fn mark_user_matches_the_author_by_id_then_by_ascii_nocase_name_on_its_platform_only() {
        let cases = [
            (
                "id match with a renamed author",
                PlatformId::Twitch,
                "NewName",
                Some("u1"),
                remove_user(Some("u1"), "OldName"),
                true,
            ),
            (
                "id mismatch with the same name",
                PlatformId::Twitch,
                "bob",
                Some("u2"),
                remove_user(Some("u1"), "bob"),
                false,
            ),
            (
                "row without an id falls back to a case-insensitive name",
                PlatformId::Twitch,
                "Bob",
                None,
                remove_user(Some("u1"), "bob"),
                true,
            ),
            (
                "event without an id falls back to a case-insensitive name",
                PlatformId::Twitch,
                "BOB",
                Some("u1"),
                remove_user(None, "bob"),
                true,
            ),
            (
                "name fallback with a different name",
                PlatformId::Twitch,
                "alice",
                None,
                remove_user(None, "bob"),
                false,
            ),
            (
                "name fallback folds ASCII case only",
                PlatformId::Twitch,
                "Стрімер",
                None,
                remove_user(None, "стрімер"),
                false,
            ),
            (
                "id match on another platform",
                PlatformId::Kick,
                "bob",
                Some("u1"),
                remove_user(Some("u1"), "bob"),
                false,
            ),
        ];
        for (name, row_platform, author, author_id, action, expected) in cases {
            let mut feed = ChatFeed::default();
            feed.push(ChatMessage::from_row(&UnifiedChatRow {
                author_id: author_id.map(str::to_string),
                ..feed_row("m1", row_platform, author)
            }));

            feed.mark_user(PlatformId::Twitch, &action);

            assert_eq!(moderated_by_id(&feed, "m1"), expected, "{name}");
        }
    }

    #[test]
    fn clear_platform_flips_only_messages_on_that_platform() {
        let mut feed = ChatFeed::default();
        feed.push(ChatMessage::from_row(&feed_row(
            "tw",
            PlatformId::Twitch,
            "a",
        )));
        feed.push(ChatMessage::from_row(&feed_row(
            "yt",
            PlatformId::YouTube,
            "b",
        )));

        feed.clear_platform(PlatformId::Twitch);

        assert!(moderated_by_id(&feed, "tw"));
        assert!(!moderated_by_id(&feed, "yt"));
    }

    #[test]
    fn mark_command_rewrites_only_the_matching_event_id_to_a_fresh_command() {
        let target = EventId::new();
        let other = EventId::new();
        let mut feed = ChatFeed::default();
        feed.push(message_with(target, ChatBody::Message("hi".into())));
        feed.push(message_with(other, ChatBody::Message("hi".into())));

        feed.mark_command(target, "!lurk");

        match &feed.messages()[0].body {
            ChatBody::Command { command, triggered } => {
                assert_eq!(command, "!lurk");
                assert_eq!(*triggered, None);
            }
            other => panic!("target must become a Command row, got {other:?}"),
        }
        assert!(
            matches!(feed.messages()[1].body, ChatBody::Message(_)),
            "non-matching event_id must be untouched"
        );
    }

    #[test]
    fn mark_command_keeps_existing_trigger_when_body_is_already_a_command() {
        let event_id = EventId::new();
        let mut feed = ChatFeed::default();
        feed.push(message_with(
            event_id,
            ChatBody::Command {
                command: "!old".into(),
                triggered: Some("Greet".into()),
            },
        ));

        feed.mark_command(event_id, "!new");

        match &feed.messages()[0].body {
            ChatBody::Command { command, triggered } => {
                assert_eq!(command, "!new");
                assert_eq!(triggered.as_deref(), Some("Greet"));
            }
            other => panic!("expected Command, got {other:?}"),
        }
    }

    #[test]
    fn set_triggered_fills_command_subscription_and_raid_bodies() {
        let event_id = EventId::new();
        let bodies = [
            ChatBody::Command {
                command: "!x".into(),
                triggered: None,
            },
            ChatBody::Subscription {
                descriptor: "sub".into(),
                months: None,
                message: None,
                triggered: None,
            },
            ChatBody::Raid {
                descriptor: "raid".into(),
                viewers: "5".into(),
                triggered: None,
            },
        ];
        for body in bodies {
            let mut feed = ChatFeed::default();
            feed.push(message_with(event_id, body));
            feed.set_triggered(event_id, "Act");
            let triggered = match &feed.messages()[0].body {
                ChatBody::Command { triggered, .. }
                | ChatBody::Subscription { triggered, .. }
                | ChatBody::Raid { triggered, .. } => triggered.clone(),
                other => panic!("unexpected body {other:?}"),
            };
            assert_eq!(triggered.as_deref(), Some("Act"));
        }
    }

    #[test]
    fn set_triggered_marks_only_the_matching_event_id() {
        let target = EventId::new();
        let other = EventId::new();
        let mut feed = ChatFeed::default();
        feed.push(message_with(
            target,
            ChatBody::Command {
                command: "!x".into(),
                triggered: None,
            },
        ));
        feed.push(message_with(
            other,
            ChatBody::Command {
                command: "!y".into(),
                triggered: None,
            },
        ));

        feed.set_triggered(target, "Act");

        let marked = match &feed.messages()[0].body {
            ChatBody::Command { triggered, .. } => triggered.clone(),
            other => panic!("{other:?}"),
        };
        let untouched = match &feed.messages()[1].body {
            ChatBody::Command { triggered, .. } => triggered.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(marked.as_deref(), Some("Act"));
        assert_eq!(untouched, None);
    }

    #[test]
    fn message_from_event_populates_reply_only_from_a_valid_chat_reply() {
        let with_reply = chat_event(Some(serde_json::json!({
            "parent_author": "alice",
            "parent_text": "hello there",
        })));
        let message = ChatFeed::message_from_event(&with_reply).unwrap();
        assert_eq!(message.reply, Some(("alice".into(), "hello there".into())));

        let absent_or_malformed = [
            None,
            Some(serde_json::json!("not-an-object")),
            Some(serde_json::json!({ "parent_author": "alice" })),
        ];
        for reply in absent_or_malformed {
            let event = chat_event(reply);
            let message = ChatFeed::message_from_event(&event).unwrap();
            assert_eq!(message.reply, None);
        }
    }

    #[test]
    fn message_from_event_takes_the_author_id_from_the_attached_viewer_only() {
        let mut with_viewer = chat_event(None);
        ChatViewer::new("u42", "bob").attach(&mut with_viewer.payload);
        for (event, expected) in [
            (with_viewer, Some(SharedString::from("u42"))),
            (chat_event(None), None),
        ] {
            let message = ChatFeed::message_from_event(&event).unwrap();
            assert_eq!(message.author_id, expected);
        }
    }

    fn authored(id: &str, username: &str, badges: Vec<BadgeKind>, at: i64) -> ChatMessage {
        ChatMessage {
            id: id.to_owned().into(),
            username: username.to_owned().into(),
            badges,
            received_at: OffsetDateTime::from_unix_timestamp(at).unwrap(),
            ..message_with(EventId::new(), ChatBody::Message("hi".into()))
        }
    }

    fn feed_with_capacity(capacity: usize) -> ChatFeed {
        let mut feed = ChatFeed::default();
        feed.set_capacity(capacity);
        feed
    }

    fn retained_ids(feed: &ChatFeed) -> Vec<String> {
        (feed.start_seq()..feed.end_seq())
            .map(|seq| feed.get(seq).unwrap().id.to_string())
            .collect()
    }

    fn ids(range: std::ops::Range<usize>) -> Vec<String> {
        range.map(|i| format!("m{i}")).collect()
    }

    #[test]
    fn pushes_around_the_cap_keep_exactly_the_newest_rows_under_contiguous_seqs() {
        const CAP: usize = 4;
        for pushes in [CAP - 1, CAP, CAP + 1, CAP + 7] {
            let mut feed = feed_with_capacity(CAP);
            for i in 0..pushes {
                feed.push(authored(&format!("m{i}"), "a", vec![], 0));
            }

            let kept = pushes.min(CAP);
            let first = pushes - kept;
            assert_eq!(feed.messages().len(), kept, "pushes={pushes}");
            assert_eq!(feed.start_seq(), first as u64, "pushes={pushes}");
            assert_eq!(feed.end_seq(), pushes as u64, "pushes={pushes}");
            assert_eq!(retained_ids(&feed), ids(first..pushes), "pushes={pushes}");
            assert!(
                first == 0 || feed.get(first as u64 - 1).is_none(),
                "an evicted seq must no longer resolve (pushes={pushes})"
            );
            assert!(feed.get(pushes as u64).is_none(), "pushes={pushes}");
        }
    }

    #[test]
    fn shrinking_the_capacity_evicts_the_oldest_rows_and_zero_still_keeps_one() {
        let mut feed = feed_with_capacity(10);
        for i in 0..6 {
            feed.push(authored(&format!("m{i}"), "a", vec![], 0));
        }

        feed.set_capacity(2);
        assert_eq!(retained_ids(&feed), ids(4..6));

        feed.set_capacity(0);
        assert_eq!(retained_ids(&feed), ids(5..6));
        assert_eq!(feed.end_seq(), 6);
    }

    #[test]
    fn seed_puts_history_ahead_of_live_rows_under_fresh_seqs() {
        let mut feed = feed_with_capacity(10);
        feed.push(authored("live0", "a", vec![], 0));
        feed.push(authored("live1", "b", vec![], 0));
        let end_before = feed.end_seq();

        feed.seed(vec![
            authored("hist0", "c", vec![], 0),
            authored("hist1", "a", vec![], 0),
        ]);

        assert_eq!(retained_ids(&feed), ["hist0", "hist1", "live0", "live1"]);
        assert!(
            feed.start_seq() >= end_before,
            "live rows must be re-sequenced, not keep their old seqs (start {} < {end_before})",
            feed.start_seq()
        );
    }

    #[test]
    fn seed_beyond_the_cap_keeps_the_live_rows_over_the_oldest_history() {
        let mut feed = feed_with_capacity(3);
        feed.push(authored("live0", "a", vec![], 0));

        feed.seed(vec![
            authored("hist0", "a", vec![], 0),
            authored("hist1", "a", vec![], 0),
            authored("hist2", "a", vec![], 0),
        ]);

        assert_eq!(retained_ids(&feed), ["hist1", "hist2", "live0"]);
    }

    #[test]
    fn event_id_mutators_report_a_change_only_when_a_retained_row_changed() {
        let command = EventId::new();
        let plain = EventId::new();
        let evicted = EventId::new();
        let unknown = EventId::new();
        let command_body = || ChatBody::Command {
            command: "!x".into(),
            triggered: None,
        };

        let mut feed = feed_with_capacity(2);
        feed.push(message_with(evicted, command_body()));
        feed.push(message_with(command, command_body()));
        feed.push(message_with(plain, ChatBody::Message("hi".into())));

        assert!(!feed.set_triggered(unknown, "Act"), "no row has this id");
        assert!(!feed.set_triggered(evicted, "Act"), "row was evicted");
        assert!(
            !feed.set_triggered(plain, "Act"),
            "a plain message has no trigger slot"
        );
        assert!(feed.set_triggered(command, "Act"));

        assert!(!feed.mark_command(unknown, "!y"), "no row has this id");
        assert!(!feed.mark_command(evicted, "!y"), "row was evicted");
        assert!(feed.mark_command(plain, "!y"));
    }

    #[test]
    fn moderation_mutators_report_a_change_only_when_a_row_is_newly_moderated() {
        let mut feed = feed_with_capacity(10);
        feed.push(ChatMessage::from_row(&feed_row(
            "tw1",
            PlatformId::Twitch,
            "alice",
        )));
        feed.push(ChatMessage::from_row(&feed_row(
            "tw2",
            PlatformId::Twitch,
            "bob",
        )));
        feed.push(ChatMessage::from_row(&feed_row(
            "yt1",
            PlatformId::YouTube,
            "carol",
        )));

        assert!(
            !feed.mark_deleted(PlatformId::Twitch, "ghost"),
            "no row has this id"
        );
        assert!(feed.mark_deleted(PlatformId::Twitch, "tw1"));
        assert!(
            !feed.mark_deleted(PlatformId::Twitch, "tw1"),
            "already moderated"
        );

        assert!(
            !feed.mark_user(PlatformId::YouTube, &remove_user(None, "bob")),
            "bob is on Twitch"
        );
        assert!(feed.mark_user(PlatformId::Twitch, &remove_user(None, "BOB")));
        assert!(
            !feed.mark_user(PlatformId::Twitch, &remove_user(None, "bob")),
            "already moderated"
        );

        assert!(!feed.clear_platform(PlatformId::Kick), "no Kick rows");
        assert!(
            !feed.clear_platform(PlatformId::Twitch),
            "every Twitch row is already moderated"
        );
        assert!(feed.clear_platform(PlatformId::YouTube));
    }

    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    type Recomputed = (String, usize, u64, Option<BadgeKind>, OffsetDateTime);

    fn recomputed_authors(feed: &ChatFeed) -> Vec<Recomputed> {
        let mut by_key: std::collections::HashMap<AuthorKey, Recomputed> =
            std::collections::HashMap::new();
        for (offset, message) in feed.messages().iter().enumerate() {
            let Some(key) = message.author_key() else {
                continue;
            };
            let seq = feed.start_seq() + offset as u64;
            let entry = by_key.entry(key).or_insert_with(|| {
                (
                    message.username.to_string(),
                    0,
                    0,
                    None,
                    message.received_at,
                )
            });
            entry.0 = message.username.to_string();
            entry.1 += 1;
            entry.2 = seq;
            entry.3 = message.badges.first().copied();
            entry.4 = message.received_at;
        }
        let mut authors: Vec<Recomputed> = by_key.into_values().collect();
        authors.sort_by_key(|a| std::cmp::Reverse(a.2));
        authors
    }

    fn indexed_authors(feed: &ChatFeed) -> Vec<Recomputed> {
        feed.authors()
            .newest_first()
            .map(|(_, activity)| {
                (
                    activity.name.to_string(),
                    activity.message_count,
                    activity.last_seq,
                    activity.role,
                    activity.last_received_at,
                )
            })
            .collect()
    }

    #[test]
    fn author_index_matches_a_from_scratch_scan_after_any_push_evict_seed_forget_sequence() {
        const NAMES: [&str; 6] = ["alice", "bob", "carol", "dave", "Alice", ""];
        const VIEWER_IDS: [Option<&str>; 4] = [None, Some("u1"), Some("u2"), Some("")];
        const PLATFORMS: [PlatformId; 2] = [PlatformId::Twitch, PlatformId::Kick];
        const BADGES: [BadgeKind; 3] =
            [BadgeKind::Moderator, BadgeKind::Vip, BadgeKind::Subscriber];
        for seed in 1..=24_u64 {
            let mut rng = XorShift(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut feed = feed_with_capacity(1 + rng.below(6) as usize);
            let mut at = 0_i64;
            let mut next_message = |rng: &mut XorShift| {
                at += 1;
                let name = NAMES[rng.below(NAMES.len() as u64) as usize];
                let badges = match rng.below(4) {
                    0 => vec![],
                    n => vec![BADGES[n as usize - 1]],
                };
                ChatMessage {
                    platform: PLATFORMS[rng.below(PLATFORMS.len() as u64) as usize],
                    author_id: VIEWER_IDS[rng.below(VIEWER_IDS.len() as u64) as usize]
                        .map(SharedString::from),
                    ..authored(&format!("m{at}"), name, badges, at)
                }
            };
            for step in 0..300 {
                match rng.below(20) {
                    0 => feed.set_capacity(1 + rng.below(6) as usize),
                    1 => {
                        let history = (0..rng.below(5)).map(|_| next_message(&mut rng)).collect();
                        feed.seed(history);
                    }
                    2 => {
                        feed.forget_platform(PLATFORMS[rng.below(PLATFORMS.len() as u64) as usize]);
                    }
                    _ => feed.push(next_message(&mut rng)),
                }
                assert_eq!(
                    indexed_authors(&feed),
                    recomputed_authors(&feed),
                    "seed={seed} step={step}"
                );
                assert_eq!(
                    feed.authors().len(),
                    recomputed_authors(&feed).len(),
                    "seed={seed} step={step}"
                );
                assert_eq!(
                    feed.authors()
                        .newest()
                        .map(|(_, activity)| activity.name.to_string()),
                    recomputed_authors(&feed).first().map(|a| a.0.clone()),
                    "seed={seed} step={step}"
                );
            }
        }
    }

    fn skipped(messages: u64, events: u64) -> FeedGap {
        FeedGap { messages, events }
    }

    fn pushed(feed: &mut ChatFeed, id: &str) -> u64 {
        let seq = feed.end_seq();
        feed.push(authored(id, "a", vec![], 0));
        seq
    }

    #[test]
    fn a_feed_with_no_recorded_gap_shows_no_gap_before_any_row() {
        let mut feed = feed_with_capacity(10);
        let first = pushed(&mut feed, "m0");
        let second = pushed(&mut feed, "m1");

        assert!(feed.gap_before(None, first).is_empty());
        assert!(feed.gap_before(Some(first), second).is_empty());
    }

    #[test]
    fn recording_an_empty_gap_reports_no_change() {
        let mut feed = feed_with_capacity(10);
        pushed(&mut feed, "m0");

        assert!(!feed.record_gap(FeedGap::default()));
    }

    #[test]
    fn a_gap_is_shown_before_the_first_row_that_arrived_after_it_and_nowhere_else() {
        let mut feed = feed_with_capacity(10);
        let before = pushed(&mut feed, "m0");
        feed.record_gap(skipped(3, 0));
        let after = pushed(&mut feed, "m1");
        let later = pushed(&mut feed, "m2");

        assert_eq!(
            (
                feed.gap_before(None, before),
                feed.gap_before(Some(before), after),
                feed.gap_before(Some(after), later),
            ),
            (FeedGap::default(), skipped(3, 0), FeedGap::default())
        );
    }

    #[test]
    fn a_gap_recorded_before_the_next_row_arrives_is_not_shown_yet() {
        let mut feed = feed_with_capacity(10);
        let last = pushed(&mut feed, "m0");
        feed.record_gap(skipped(2, 0));

        assert!(feed.gap_before(None, last).is_empty());
    }

    #[test]
    fn gaps_with_no_row_between_them_show_as_one_combined_gap() {
        let mut feed = feed_with_capacity(10);
        let before = pushed(&mut feed, "m0");
        feed.record_gap(skipped(2, 0));
        feed.record_gap(skipped(1, 4));
        let after = pushed(&mut feed, "m1");

        assert_eq!(feed.gap_before(Some(before), after), skipped(3, 4));
    }

    #[test]
    fn gaps_separated_by_a_row_stay_separate() {
        let mut feed = feed_with_capacity(10);
        let first = pushed(&mut feed, "m0");
        feed.record_gap(skipped(2, 0));
        let second = pushed(&mut feed, "m1");
        feed.record_gap(skipped(5, 0));
        let third = pushed(&mut feed, "m2");

        assert_eq!(
            (
                feed.gap_before(Some(first), second),
                feed.gap_before(Some(second), third)
            ),
            (skipped(2, 0), skipped(5, 0))
        );
    }

    #[test]
    fn a_filtered_view_sums_every_gap_hidden_between_two_shown_rows() {
        let mut feed = feed_with_capacity(10);
        let shown = pushed(&mut feed, "m0");
        feed.record_gap(skipped(1, 0));
        pushed(&mut feed, "hidden");
        feed.record_gap(skipped(2, 0));
        let next_shown = pushed(&mut feed, "m2");

        assert_eq!(feed.gap_before(Some(shown), next_shown), skipped(3, 0));
    }

    #[test]
    fn eviction_keeps_the_gap_in_front_of_the_oldest_retained_row() {
        let mut feed = feed_with_capacity(2);
        pushed(&mut feed, "m0");
        feed.record_gap(skipped(4, 0));
        pushed(&mut feed, "m1");
        pushed(&mut feed, "m2");

        assert_eq!(feed.gap_before(None, feed.start_seq()), skipped(4, 0));
    }

    #[test]
    fn seeding_history_keeps_each_live_gap_in_front_of_the_same_live_row() {
        let mut feed = feed_with_capacity(10);
        pushed(&mut feed, "live0");
        feed.record_gap(skipped(4, 0));
        pushed(&mut feed, "live1");
        feed.record_gap(skipped(0, 6));

        feed.seed(vec![
            authored("hist0", "c", vec![], 0),
            authored("hist1", "c", vec![], 0),
        ]);
        let live2 = pushed(&mut feed, "live2");

        let seq_of = |id: &str| {
            (feed.start_seq()..feed.end_seq())
                .find(|seq| feed.get(*seq).unwrap().id == id)
                .unwrap()
        };
        let (live0, live1) = (seq_of("live0"), seq_of("live1"));
        assert_eq!(
            (
                feed.gap_before(None, live0),
                feed.gap_before(Some(live0), live1),
                feed.gap_before(Some(live1), live2),
            ),
            (FeedGap::default(), skipped(4, 0), skipped(0, 6))
        );
    }

    #[test]
    fn a_gap_label_names_exact_counts_and_says_when_skipped_events_were_of_unknown_kind() {
        crate::test_support::install_language(forge_storage::Language::En);
        let plain = |gap: FeedGap| {
            gap.label()
                .replace(crate::test_support::FORMAT_ISOLATES, "")
        };

        assert_eq!(
            [
                plain(skipped(1, 0)),
                plain(skipped(12, 0)),
                plain(skipped(0, 7)),
                plain(skipped(3, 9)),
            ],
            [
                "1 message skipped here",
                "12 messages skipped here",
                "7 events skipped here - some may have been messages",
                "3 messages and 9 other events skipped here",
            ]
        );
    }

    fn spoken_on(platform: PlatformId, id: &str) -> ChatMessage {
        ChatMessage {
            platform,
            ..authored(id, id, vec![], 0)
        }
    }

    #[test]
    fn forgetting_a_platform_renumbers_the_survivors_after_the_old_end() {
        let mut feed = feed_with_capacity(10);
        for (platform, id) in [
            (PlatformId::Twitch, "t0"),
            (PlatformId::Kick, "k0"),
            (PlatformId::Twitch, "t1"),
            (PlatformId::Kick, "k1"),
        ] {
            feed.push(spoken_on(platform, id));
        }
        let end_before = feed.end_seq();

        let changed = feed.forget_platform(PlatformId::Twitch);

        assert_eq!(
            (changed, feed.start_seq(), retained_ids(&feed)),
            (true, end_before, vec!["k0".to_owned(), "k1".to_owned()])
        );
    }

    #[test]
    fn forgetting_a_platform_clears_every_recorded_gap() {
        let mut feed = feed_with_capacity(10);
        feed.record_gap(skipped(2, 0));
        feed.push(spoken_on(PlatformId::Kick, "k0"));
        feed.record_gap(skipped(1, 1));
        feed.push(spoken_on(PlatformId::Twitch, "t0"));
        feed.push(spoken_on(PlatformId::Kick, "k1"));

        feed.forget_platform(PlatformId::Twitch);

        let first = feed.start_seq();
        assert_eq!(
            (
                feed.gap_before(None, first),
                feed.gap_before(Some(first), first + 1)
            ),
            (FeedGap::default(), FeedGap::default())
        );
    }

    #[test]
    fn forgetting_a_platform_with_no_rows_keeps_the_rows_their_seqs_and_gaps() {
        let mut feed = feed_with_capacity(10);
        feed.record_gap(skipped(2, 0));
        feed.push(spoken_on(PlatformId::Kick, "k0"));

        let changed = feed.forget_platform(PlatformId::Twitch);

        assert_eq!(
            (
                changed,
                feed.start_seq(),
                retained_ids(&feed),
                feed.gap_before(None, 0)
            ),
            (false, 0, vec!["k0".to_owned()], skipped(2, 0))
        );
    }

    fn delete(message_id: &str) -> Event {
        let payload = ChatModerationPayload {
            action: ChatModerationAction::DeleteMessage {
                message_id: message_id.to_owned(),
            },
        };
        Event::new(
            EventSource::Twitch,
            "chat.moderation",
            serde_json::json!({ ChatModerationPayload::KEY: payload }),
        )
    }

    fn caused(kind: &str, payload: serde_json::Value, parent: EventId) -> Event {
        Event::child_of(EventSource::Core, kind, payload, parent)
    }

    #[test]
    fn apply_event_reports_a_change_only_for_events_that_change_a_row() {
        let mut feed = ChatFeed::default();
        let message = chat_event(None);
        let message_id = message.id;
        let stranger = EventId::new();
        let action = serde_json::to_value(forge_events::ActionStarted {
            action_id: forge_types::ActionId::new(),
            action_name: "Greet".to_owned(),
            sub_action_count: 1,
        })
        .unwrap();
        let command = serde_json::json!({ "command": "!lurk", "kind_id": "twitch.chat.command" });
        let steps = [
            ("chat message", message, true),
            (
                "action.start for an unknown event",
                caused("action.start", action.clone(), stranger),
                false,
            ),
            (
                "command.matched for an unknown event",
                caused("command.matched", command.clone(), stranger),
                false,
            ),
            (
                "command.matched with no cause",
                Event::new(EventSource::Core, "command.matched", command.clone()),
                false,
            ),
            (
                "action.start on a plain message row",
                caused("action.start", action.clone(), message_id),
                false,
            ),
            ("delete of an unknown message", delete("ghost"), false),
            (
                "command.matched on the row",
                caused("command.matched", command, message_id),
                true,
            ),
            (
                "action.start on the command row",
                caused("action.start", action, message_id),
                true,
            ),
            ("delete of the row", delete("m1"), true),
            ("repeated delete of the row", delete("m1"), false),
        ];
        for (label, event, expect_change) in steps {
            assert_eq!(feed.apply_event(&event), expect_change, "{label}");
        }
    }

    #[test]
    fn only_a_caused_command_match_or_action_start_counts_as_a_run_annotation() {
        let parent = EventId::new();
        for (label, event, expected) in [
            (
                "caused command match",
                caused(CommandMatched::KIND, serde_json::json!({}), parent),
                true,
            ),
            (
                "caused action start",
                caused(ActionStarted::KIND, serde_json::json!({}), parent),
                true,
            ),
            (
                "uncaused command match",
                Event::new(
                    EventSource::Core,
                    CommandMatched::KIND,
                    serde_json::json!({}),
                ),
                false,
            ),
            (
                "caused action done",
                caused("action.done", serde_json::json!({}), parent),
                false,
            ),
        ] {
            assert_eq!(ChatFeed::annotates_rows(&event), expected, "{label}");
        }
    }
}
