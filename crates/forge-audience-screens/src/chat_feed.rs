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
    use gpui::SharedString;
    use rstest::rstest;
    use time::OffsetDateTime;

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

    fn subscription_parts(body: ChatBody) -> Option<(Option<u32>, Option<SharedString>)> {
        match body {
            ChatBody::Subscription {
                months, message, ..
            } => Some((months, message)),
            _ => None,
        }
    }

    fn cheer_parts(body: ChatBody) -> Option<(u64, SharedString)> {
        match body {
            ChatBody::Cheer { bits, text, .. } => Some((bits, text)),
            _ => None,
        }
    }

    fn detail_row(detail: ChatEventDetail) -> UnifiedChatRow {
        row(Some(detail), vec![], vec![])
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

    fn command_parts(body: &ChatBody) -> Option<(SharedString, Option<SharedString>)> {
        match body {
            ChatBody::Command { command, triggered } => Some((command.clone(), triggered.clone())),
            _ => None,
        }
    }

    fn triggered_of(body: &ChatBody) -> Option<SharedString> {
        match body {
            ChatBody::Command { triggered, .. }
            | ChatBody::Subscription { triggered, .. }
            | ChatBody::Raid { triggered, .. } => triggered.clone(),
            _ => None,
        }
    }

    fn two_plain_rows() -> (ChatFeed, EventId) {
        let target = EventId::new();
        let mut feed = ChatFeed::default();
        feed.push(message_with(target, ChatBody::Message("hi".into())));
        feed.push(message_with(EventId::new(), ChatBody::Message("hi".into())));
        (feed, target)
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

    const PUSH_CAP: usize = 4;

    fn pushed_rows(pushes: usize) -> ChatFeed {
        let mut feed = feed_with_capacity(PUSH_CAP);
        for i in 0..pushes {
            feed.push(authored(&format!("m{i}"), "a", vec![], 0));
        }
        feed
    }

    #[derive(Clone, Copy)]
    enum Target {
        Unknown,
        Evicted,
        Plain,
        Command,
    }

    fn mutable_feed() -> (ChatFeed, impl Fn(Target) -> EventId) {
        let command_body = || ChatBody::Command {
            command: "!x".into(),
            triggered: None,
        };
        let (unknown, evicted, command, plain) = (
            EventId::new(),
            EventId::new(),
            EventId::new(),
            EventId::new(),
        );
        let mut feed = feed_with_capacity(2);
        feed.push(message_with(evicted, command_body()));
        feed.push(message_with(command, command_body()));
        feed.push(message_with(plain, ChatBody::Message("hi".into())));
        let id_of = move |target| match target {
            Target::Unknown => unknown,
            Target::Evicted => evicted,
            Target::Plain => plain,
            Target::Command => command,
        };
        (feed, id_of)
    }

    fn moderation_feed() -> ChatFeed {
        let mut feed = feed_with_capacity(10);
        for (id, platform, author) in [
            ("tw1", PlatformId::Twitch, "alice"),
            ("tw2", PlatformId::Twitch, "bob"),
            ("yt1", PlatformId::YouTube, "carol"),
        ] {
            feed.push(ChatMessage::from_row(&feed_row(id, platform, author)));
        }
        feed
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

    fn skipped(messages: u64, events: u64) -> FeedGap {
        FeedGap { messages, events }
    }

    fn pushed(feed: &mut ChatFeed, id: &str) -> u64 {
        let seq = feed.end_seq();
        feed.push(authored(id, "a", vec![], 0));
        seq
    }

    fn spoken_on(platform: PlatformId, id: &str) -> ChatMessage {
        ChatMessage {
            platform,
            ..authored(id, id, vec![], 0)
        }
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

    mod event_body {
        use super::*;

        #[test]
        fn without_detail_joins_segments_into_message() {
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

            assert!(matches!(event_body(&plain), ChatBody::Message(text) if text == "hello @bob"));
        }

        #[rstest]
        #[case::subscription(
            ChatEventDetail::Subscription { tier: 1, months: Some(6), message: Some("hi".to_string()) },
            Some((Some(6), Some("hi".into())))
        )]
        #[case::new_member(
            ChatEventDetail::NewMember { level: "gold".to_string() },
            Some((None, None))
        )]
        #[case::member_milestone(
            ChatEventDetail::MemberMilestone { months: 9, message: None },
            Some((Some(9), None))
        )]
        fn maps_membership_detail_to_subscription(
            #[case] detail: ChatEventDetail,
            #[case] expected: Option<(Option<u32>, Option<SharedString>)>,
        ) {
            assert_eq!(
                subscription_parts(event_body(&detail_row(detail))),
                expected
            );
        }

        #[test]
        fn maps_raid_detail_to_raid() {
            let raid = detail_row(ChatEventDetail::Raid { viewer_count: 50 });

            assert!(matches!(event_body(&raid), ChatBody::Raid { .. }));
        }

        #[rstest]
        #[case::with_message(Some("pog".to_string()), 250, "pog")]
        #[case::without_message(None, 1, "")]
        fn maps_cheer_detail_to_cheer(
            #[case] message: Option<String>,
            #[case] bits: u64,
            #[case] text: &str,
        ) {
            let cheer = detail_row(ChatEventDetail::Cheer { bits, message });

            assert_eq!(cheer_parts(event_body(&cheer)), Some((bits, text.into())));
        }

        #[test]
        fn shows_super_chat_amount_as_subscription_without_currency_code() {
            crate::test_support::install_language(forge_storage::Language::En);
            let super_chat = detail_row(ChatEventDetail::SuperChat {
                amount: MoneyAmount::from_micros(5_000_000, CurrencyCode::parse("USD").unwrap()),
                message: Some("thx".to_string()),
            });

            let ChatBody::Subscription {
                months,
                message,
                descriptor,
                ..
            } = event_body(&super_chat)
            else {
                panic!("super chat must read as subscription row");
            };
            assert_eq!(
                (
                    months,
                    message,
                    descriptor.contains("$5"),
                    descriptor.contains("USD")
                ),
                (None, Some("thx".into()), true, false)
            );
        }
    }

    mod from_row {
        use super::*;

        #[test]
        fn badge_kind_hides_member_badge() {
            let member = UserBadge::Member {
                level: "gold".to_string(),
            };

            assert_eq!(badge_kind(&member), None);
        }

        #[rstest]
        #[case::bot_badge("user", vec![UserBadge::Bot], true)]
        #[case::known_bot_account("Nightbot", vec![], true)]
        #[case::moderator("user", vec![UserBadge::Moderator], false)]
        fn is_bot_flags_bot_badge_or_known_bot_account(
            #[case] author: &str,
            #[case] badges: Vec<UserBadge>,
            #[case] expected: bool,
        ) {
            let message = ChatMessage::from_row(&UnifiedChatRow {
                author: author.to_string(),
                ..row(None, vec![], badges)
            });

            assert_eq!(message.is_bot, expected);
        }

        #[rstest]
        #[case::unmarked(ModerationMarks::default(), false)]
        #[case::deleted(ModerationMarks { deleted: true, ..Default::default() }, true)]
        #[case::timed_out(ModerationMarks { timed_out: true, ..Default::default() }, true)]
        #[case::banned(ModerationMarks { banned: true, ..Default::default() }, true)]
        fn moderated_when_any_mark_is_set(#[case] marks: ModerationMarks, #[case] expected: bool) {
            let mut r = row(None, vec![], vec![]);
            r.moderation = marks;

            assert_eq!(ChatMessage::from_row(&r).moderated, expected);
        }
    }

    mod moderation {
        use super::*;

        #[test]
        fn mark_deleted_flips_only_matching_id_on_its_platform() {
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

        #[rstest]
        #[case::id_match_with_renamed_author(
            PlatformId::Twitch,
            "NewName",
            Some("u1"),
            remove_user(Some("u1"), "OldName"),
            true
        )]
        #[case::id_mismatch_with_same_name(
            PlatformId::Twitch,
            "bob",
            Some("u2"),
            remove_user(Some("u1"), "bob"),
            false
        )]
        #[case::row_without_id_falls_back_to_nocase_name(
            PlatformId::Twitch,
            "Bob",
            None,
            remove_user(Some("u1"), "bob"),
            true
        )]
        #[case::event_without_id_falls_back_to_nocase_name(
            PlatformId::Twitch,
            "BOB",
            Some("u1"),
            remove_user(None, "bob"),
            true
        )]
        #[case::name_fallback_with_different_name(
            PlatformId::Twitch,
            "alice",
            None,
            remove_user(None, "bob"),
            false
        )]
        #[case::name_fallback_folds_ascii_case_only(
            PlatformId::Twitch,
            "Стрімер",
            None,
            remove_user(None, "стрімер"),
            false
        )]
        #[case::id_match_on_other_platform(
            PlatformId::Kick,
            "bob",
            Some("u1"),
            remove_user(Some("u1"), "bob"),
            false
        )]
        fn mark_user_matches_author_by_id_then_ascii_nocase_name_on_own_platform(
            #[case] row_platform: PlatformId,
            #[case] author: &str,
            #[case] author_id: Option<&str>,
            #[case] action: ChatModerationAction,
            #[case] expected: bool,
        ) {
            let mut feed = ChatFeed::default();
            feed.push(ChatMessage::from_row(&UnifiedChatRow {
                author_id: author_id.map(str::to_string),
                ..feed_row("m1", row_platform, author)
            }));

            feed.mark_user(PlatformId::Twitch, &action);

            assert_eq!(moderated_by_id(&feed, "m1"), expected);
        }

        #[test]
        fn clear_platform_flips_only_its_messages() {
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

            assert_eq!(
                (moderated_by_id(&feed, "tw"), moderated_by_id(&feed, "yt")),
                (true, false)
            );
        }

        #[rstest]
        #[case::unknown_id("ghost", false)]
        #[case::retained_row("tw1", true)]
        fn mark_deleted_reports_change_for_newly_moderated_row(
            #[case] id: &str,
            #[case] changed: bool,
        ) {
            let mut feed = moderation_feed();

            assert_eq!(feed.mark_deleted(PlatformId::Twitch, id), changed);
        }

        #[test]
        fn mark_deleted_again_reports_no_change() {
            let mut feed = moderation_feed();
            feed.mark_deleted(PlatformId::Twitch, "tw1");

            assert!(!feed.mark_deleted(PlatformId::Twitch, "tw1"));
        }

        #[rstest]
        #[case::author_on_other_platform(PlatformId::YouTube, false)]
        #[case::author_on_platform(PlatformId::Twitch, true)]
        fn mark_user_reports_change_for_newly_moderated_author(
            #[case] platform: PlatformId,
            #[case] changed: bool,
        ) {
            let mut feed = moderation_feed();

            assert_eq!(feed.mark_user(platform, &remove_user(None, "BOB")), changed);
        }

        #[test]
        fn mark_user_again_reports_no_change() {
            let mut feed = moderation_feed();
            feed.mark_user(PlatformId::Twitch, &remove_user(None, "BOB"));

            assert!(!feed.mark_user(PlatformId::Twitch, &remove_user(None, "bob")));
        }

        #[rstest]
        #[case::platform_without_rows(PlatformId::Kick, false)]
        #[case::platform_with_rows(PlatformId::YouTube, true)]
        fn clear_platform_reports_change_for_newly_moderated_rows(
            #[case] platform: PlatformId,
            #[case] changed: bool,
        ) {
            let mut feed = moderation_feed();

            assert_eq!(feed.clear_platform(platform), changed);
        }

        #[test]
        fn clear_platform_with_every_row_moderated_reports_no_change() {
            let mut feed = moderation_feed();
            feed.clear_platform(PlatformId::Twitch);

            assert!(!feed.clear_platform(PlatformId::Twitch));
        }
    }

    mod annotation {
        use super::*;

        #[test]
        fn mark_command_rewrites_matching_row_to_fresh_command() {
            let (mut feed, target) = two_plain_rows();

            feed.mark_command(target, "!lurk");

            assert_eq!(
                command_parts(&feed.messages()[0].body),
                Some(("!lurk".into(), None))
            );
        }

        #[test]
        fn mark_command_leaves_other_rows_untouched() {
            let (mut feed, target) = two_plain_rows();

            feed.mark_command(target, "!lurk");

            assert!(matches!(feed.messages()[1].body, ChatBody::Message(_)));
        }

        #[test]
        fn mark_command_keeps_existing_trigger_of_command_row() {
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

            assert_eq!(
                command_parts(&feed.messages()[0].body),
                Some(("!new".into(), Some("Greet".into())))
            );
        }

        #[rstest]
        #[case::command(ChatBody::Command { command: "!x".into(), triggered: None })]
        #[case::subscription(ChatBody::Subscription { descriptor: "sub".into(), months: None, message: None, triggered: None })]
        #[case::raid(ChatBody::Raid { descriptor: "raid".into(), viewers: "5".into(), triggered: None })]
        fn set_triggered_fills_trigger_slot(#[case] body: ChatBody) {
            let event_id = EventId::new();
            let mut feed = ChatFeed::default();
            feed.push(message_with(event_id, body));

            feed.set_triggered(event_id, "Act");

            assert_eq!(triggered_of(&feed.messages()[0].body), Some("Act".into()));
        }

        #[test]
        fn set_triggered_marks_only_matching_row() {
            let target = EventId::new();
            let mut feed = ChatFeed::default();
            for id in [target, EventId::new()] {
                feed.push(message_with(
                    id,
                    ChatBody::Command {
                        command: "!x".into(),
                        triggered: None,
                    },
                ));
            }

            feed.set_triggered(target, "Act");

            assert_eq!(
                (
                    triggered_of(&feed.messages()[0].body),
                    triggered_of(&feed.messages()[1].body)
                ),
                (Some("Act".into()), None)
            );
        }

        #[rstest]
        #[case::unknown_row(Target::Unknown, false)]
        #[case::evicted_row(Target::Evicted, false)]
        #[case::plain_message_without_trigger_slot(Target::Plain, false)]
        #[case::command_row(Target::Command, true)]
        fn set_triggered_reports_change_only_for_retained_slot(
            #[case] target: Target,
            #[case] changed: bool,
        ) {
            let (mut feed, id_of) = mutable_feed();

            assert_eq!(feed.set_triggered(id_of(target), "Act"), changed);
        }

        #[rstest]
        #[case::unknown_row(Target::Unknown, false)]
        #[case::evicted_row(Target::Evicted, false)]
        #[case::plain_row(Target::Plain, true)]
        fn mark_command_reports_change_only_for_retained_row(
            #[case] target: Target,
            #[case] changed: bool,
        ) {
            let (mut feed, id_of) = mutable_feed();

            assert_eq!(feed.mark_command(id_of(target), "!y"), changed);
        }

        #[rstest]
        #[case::caused_command_match(caused(CommandMatched::KIND, serde_json::json!({}), EventId::new()), true)]
        #[case::caused_action_start(caused(ActionStarted::KIND, serde_json::json!({}), EventId::new()), true)]
        #[case::uncaused_command_match(
            Event::new(EventSource::Core, CommandMatched::KIND, serde_json::json!({})),
            false
        )]
        #[case::caused_action_done(caused("action.done", serde_json::json!({}), EventId::new()), false)]
        fn annotates_rows_only_for_caused_command_match_or_action_start(
            #[case] event: Event,
            #[case] expected: bool,
        ) {
            assert_eq!(ChatFeed::annotates_rows(&event), expected);
        }
    }

    mod message_from_event {
        use super::*;

        #[rstest]
        #[case::valid(
            Some(serde_json::json!({ "parent_author": "alice", "parent_text": "hello there" })),
            Some(("alice".into(), "hello there".into()))
        )]
        #[case::absent(None, None)]
        #[case::not_object(Some(serde_json::json!("not-an-object")), None)]
        #[case::missing_text(Some(serde_json::json!({ "parent_author": "alice" })), None)]
        fn takes_reply_only_from_valid_chat_reply(
            #[case] reply: Option<serde_json::Value>,
            #[case] expected: Option<(SharedString, SharedString)>,
        ) {
            let message = ChatFeed::message_from_event(&chat_event(reply)).unwrap();

            assert_eq!(message.reply, expected);
        }

        #[rstest]
        #[case::attached_viewer(true, Some(SharedString::from("u42")))]
        #[case::no_viewer(false, None)]
        fn takes_author_id_only_from_attached_viewer(
            #[case] attach: bool,
            #[case] expected: Option<SharedString>,
        ) {
            let mut event = chat_event(None);
            if attach {
                ChatViewer::new("u42", "bob").attach(&mut event.payload);
            }

            assert_eq!(
                ChatFeed::message_from_event(&event).unwrap().author_id,
                expected
            );
        }
    }

    mod capacity {
        use super::*;

        #[rstest]
        #[case::under_cap(PUSH_CAP - 1, 0)]
        #[case::at_cap(PUSH_CAP, 0)]
        #[case::one_over(PUSH_CAP + 1, 1)]
        #[case::seven_over(PUSH_CAP + 7, 7)]
        fn push_keeps_newest_rows_under_contiguous_seqs(
            #[case] pushes: usize,
            #[case] first: usize,
        ) {
            let feed = pushed_rows(pushes);

            assert_eq!(
                (
                    feed.start_seq(),
                    feed.end_seq(),
                    retained_ids(&feed),
                    feed.get(pushes as u64).is_none()
                ),
                (first as u64, pushes as u64, ids(first..pushes), true)
            );
        }

        #[rstest]
        #[case::one_over(PUSH_CAP + 1)]
        #[case::seven_over(PUSH_CAP + 7)]
        fn evicted_seq_no_longer_resolves(#[case] pushes: usize) {
            let feed = pushed_rows(pushes);

            assert!(feed.get(feed.start_seq() - 1).is_none());
        }

        #[rstest]
        #[case::to_two(2, 4)]
        #[case::to_zero_keeps_one(0, 5)]
        fn shrinking_evicts_oldest_rows(#[case] capacity: usize, #[case] first: usize) {
            let mut feed = feed_with_capacity(10);
            for i in 0..6 {
                feed.push(authored(&format!("m{i}"), "a", vec![], 0));
            }

            feed.set_capacity(capacity);

            assert_eq!((retained_ids(&feed), feed.end_seq()), (ids(first..6), 6));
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
        fn seed_past_cap_keeps_live_rows_over_oldest_history() {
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
        fn author_index_matches_full_rescan_after_any_mutation_sequence() {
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
                            let history =
                                (0..rng.below(5)).map(|_| next_message(&mut rng)).collect();
                            feed.seed(history);
                        }
                        2 => {
                            feed.forget_platform(
                                PLATFORMS[rng.below(PLATFORMS.len() as u64) as usize],
                            );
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
    }

    mod gap {
        use super::*;

        #[test]
        fn none_recorded_shows_none_before_any_row() {
            let mut feed = feed_with_capacity(10);
            let first = pushed(&mut feed, "m0");
            let second = pushed(&mut feed, "m1");

            assert_eq!(
                (
                    feed.gap_before(None, first),
                    feed.gap_before(Some(first), second)
                ),
                (FeedGap::default(), FeedGap::default())
            );
        }

        #[test]
        fn empty_gap_is_no_change() {
            let mut feed = feed_with_capacity(10);
            pushed(&mut feed, "m0");

            assert!(!feed.record_gap(FeedGap::default()));
        }

        #[test]
        fn shown_only_before_first_row_after_it() {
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
        fn pending_until_next_row_arrives() {
            let mut feed = feed_with_capacity(10);
            let last = pushed(&mut feed, "m0");
            feed.record_gap(skipped(2, 0));

            assert!(feed.gap_before(None, last).is_empty());
        }

        #[test]
        fn adjacent_gaps_show_combined() {
            let mut feed = feed_with_capacity(10);
            let before = pushed(&mut feed, "m0");
            feed.record_gap(skipped(2, 0));
            feed.record_gap(skipped(1, 4));
            let after = pushed(&mut feed, "m1");

            assert_eq!(feed.gap_before(Some(before), after), skipped(3, 4));
        }

        #[test]
        fn gaps_separated_by_row_stay_apart() {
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
        fn filtered_view_sums_gaps_hidden_between_shown_rows() {
            let mut feed = feed_with_capacity(10);
            let shown = pushed(&mut feed, "m0");
            feed.record_gap(skipped(1, 0));
            pushed(&mut feed, "hidden");
            feed.record_gap(skipped(2, 0));
            let next_shown = pushed(&mut feed, "m2");

            assert_eq!(feed.gap_before(Some(shown), next_shown), skipped(3, 0));
        }

        #[test]
        fn eviction_keeps_gap_before_oldest_retained_row() {
            let mut feed = feed_with_capacity(2);
            pushed(&mut feed, "m0");
            feed.record_gap(skipped(4, 0));
            pushed(&mut feed, "m1");
            pushed(&mut feed, "m2");

            assert_eq!(feed.gap_before(None, feed.start_seq()), skipped(4, 0));
        }

        #[test]
        fn seed_keeps_each_live_gap_before_same_live_row() {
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

        #[rstest]
        #[case::one_message(skipped(1, 0), "1 message skipped here")]
        #[case::many_messages(skipped(12, 0), "12 messages skipped here")]
        #[case::events_only(skipped(0, 7), "7 events skipped here - some may have been messages")]
        #[case::messages_with_events(skipped(3, 9), "3 messages and 9 other events skipped here")]
        fn label_names_exact_counts(#[case] gap: FeedGap, #[case] expected: &str) {
            crate::test_support::install_language(forge_storage::Language::En);

            assert_eq!(
                gap.label()
                    .replace(crate::test_support::FORMAT_ISOLATES, ""),
                expected
            );
        }
    }

    mod forget_platform {
        use super::*;

        #[test]
        fn renumbers_survivors_after_old_end() {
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
        fn clears_every_recorded_gap() {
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
        fn platform_without_rows_changes_nothing() {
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
    }

    mod apply_event {
        use super::*;

        #[test]
        fn delete_from_other_platform_leaves_same_id_row() {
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
        fn reports_change_only_for_events_changing_row() {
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
            let command =
                serde_json::json!({ "command": "!lurk", "kind_id": "twitch.chat.command" });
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
    }
}
