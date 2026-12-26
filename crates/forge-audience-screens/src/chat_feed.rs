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
