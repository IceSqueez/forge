use forge_types::RecoverMutex;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_bus::EventBus;
use forge_events::{Delivery, Event, EventSubscription, PlatformDataErased};
use gpui::{AsyncApp, Entity};
use tokio::sync::Notify;

use crate::chat_feed::{ChatFeed, FeedGap};
use crate::event_loss::EventLoss;
use crate::platform_erasure::erased_platform;

pub(crate) const UI_CHAT_FEED: &str = "ui_chat_feed";

const INBOX_CAPACITY: usize = 4096;
const REPAINT_INTERVAL: Duration = Duration::from_millis(50);

enum FeedItem {
    Message(Arc<Event>),
    Annotation(Arc<Event>),
    Gap(FeedGap),
}

impl FeedItem {
    fn classify(event: Arc<Event>) -> Option<FeedItem> {
        if ChatFeed::is_message(&event) {
            Some(FeedItem::Message(event))
        } else if ChatFeed::annotates_rows(&event) {
            Some(FeedItem::Annotation(event))
        } else {
            None
        }
    }
}

struct FeedInbox {
    items: VecDeque<FeedItem>,
    queued: usize,
    capacity: usize,
}

impl FeedInbox {
    fn new(capacity: usize) -> Self {
        Self {
            items: VecDeque::new(),
            queued: 0,
            capacity: capacity.max(1),
        }
    }

    fn push(&mut self, item: FeedItem) {
        match item {
            FeedItem::Gap(gap) => self.push_gap(gap),
            event => {
                self.items.push_back(event);
                self.queued += 1;
                while self.queued > self.capacity && self.evict_oldest() {}
            }
        }
    }

    fn take(&mut self) -> Vec<FeedItem> {
        self.queued = 0;
        self.items.drain(..).collect()
    }

    fn push_gap(&mut self, gap: FeedGap) {
        if gap.is_empty() {
            return;
        }
        match self.items.back_mut() {
            Some(FeedItem::Gap(last)) => last.absorb(gap),
            _ => self.items.push_back(FeedItem::Gap(gap)),
        }
    }

    fn evict_oldest(&mut self) -> bool {
        let victim = self
            .items
            .iter()
            .position(|item| matches!(item, FeedItem::Message(_)))
            .or_else(|| {
                self.items.iter().position(
                    |item| matches!(item, FeedItem::Annotation(event) if !ChatFeed::is_erasure(event)),
                )
            });
        let Some(at) = victim else {
            return false;
        };
        let gap = match self.items.remove(at) {
            Some(FeedItem::Message(_)) => FeedGap {
                messages: 1,
                events: 0,
            },
            Some(FeedItem::Annotation(_)) => FeedGap {
                messages: 0,
                events: 1,
            },
            _ => return false,
        };
        self.queued -= 1;
        self.place_gap(at, gap);
        true
    }

    fn place_gap(&mut self, at: usize, gap: FeedGap) {
        let previous_is_gap = at
            .checked_sub(1)
            .is_some_and(|before| matches!(self.items.get(before), Some(FeedItem::Gap(_))));
        if !previous_is_gap {
            match self.items.get_mut(at) {
                Some(FeedItem::Gap(next)) => next.absorb(gap),
                _ => self.items.insert(at, FeedItem::Gap(gap)),
            }
            return;
        }
        let following = match self.items.get(at) {
            Some(FeedItem::Gap(_)) => match self.items.remove(at) {
                Some(FeedItem::Gap(next)) => next,
                _ => FeedGap::default(),
            },
            _ => FeedGap::default(),
        };
        if let Some(FeedItem::Gap(previous)) = self.items.get_mut(at - 1) {
            previous.absorb(gap);
            previous.absorb(following);
        }
    }
}

struct FeedChannel {
    inbox: Mutex<FeedInbox>,
    wake: Notify,
}

impl FeedChannel {
    fn push(&self, item: FeedItem) {
        self.inbox.lock_recover().push(item);
        self.wake.notify_one();
    }

    fn take(&self) -> Vec<FeedItem> {
        self.inbox.lock_recover().take()
    }
}

pub struct ChatFeedBridge {
    channel: Arc<FeedChannel>,
}

impl ChatFeedBridge {
    pub fn subscribe(bus: &EventBus, rt_handle: &tokio::runtime::Handle) -> Self {
        let channel = Arc::new(FeedChannel {
            inbox: Mutex::new(FeedInbox::new(INBOX_CAPACITY)),
            wake: Notify::new(),
        });
        rt_handle.spawn(forward(
            bus.subscribe_observer(UI_CHAT_FEED),
            Arc::clone(&channel),
        ));
        Self { channel }
    }

    pub fn start(self, cx: &mut AsyncApp, feed: Entity<ChatFeed>, loss: Entity<EventLoss>) {
        let channel = self.channel;
        cx.spawn(async move |cx| {
            loop {
                channel.wake.notified().await;
                let items = channel.take();
                let dropped_here: u64 = items
                    .iter()
                    .map(|item| match item {
                        FeedItem::Gap(gap) => gap.messages,
                        FeedItem::Message(_) | FeedItem::Annotation(_) => 0,
                    })
                    .sum();
                feed.update(cx, |feed, cx| {
                    let mut changed = false;
                    for item in items {
                        changed |= match item {
                            FeedItem::Message(event) | FeedItem::Annotation(event) => {
                                match erased_platform(&event) {
                                    Some(platform_id) => {
                                        feed.forget_platform(platform_id);
                                        cx.emit(PlatformDataErased { platform_id });
                                        true
                                    }
                                    None => feed.apply_event(&event),
                                }
                            }
                            FeedItem::Gap(gap) => feed.record_gap(gap),
                        };
                    }
                    if changed {
                        cx.notify();
                    }
                });
                loss.update(cx, |loss, cx| {
                    if loss.record_display_dropped(dropped_here) {
                        cx.notify();
                    }
                });
                cx.background_executor().timer(REPAINT_INTERVAL).await;
            }
        })
        .detach();
    }
}

async fn forward(mut subscription: EventSubscription, channel: Arc<FeedChannel>) {
    loop {
        match subscription.next().await {
            Delivery::Event(event) => {
                if let Some(item) = FeedItem::classify(event) {
                    channel.push(item);
                }
            }
            Delivery::Skipped(events) => channel.push(FeedItem::Gap(FeedGap {
                messages: 0,
                events,
            })),
            Delivery::Closed => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use forge_bus::{BusTunables, NullEventLogRepo};
    use forge_events::EventSource;
    use forge_events::TypedEvent;
    use forge_types::{
        AuthorAccount, ChatModerationAction, ChatModerationPayload, ChatPayload, ChatSegment,
        EventId, ModerationMarks, PlatformId,
    };
    use gpui::{AppContext as _, TestAppContext};
    use rstest::rstest;

    use super::*;

    const CAP: usize = 4;

    fn chat_event(msg_id: &str) -> Event {
        let payload = ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: msg_id.to_owned(),
            author: "bob".to_owned(),
            author_color: None,
            segments: vec![ChatSegment::Text {
                text: "hi".to_owned(),
            }],
            badges: vec![],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::default(),
            mirrored: false,
        };
        Event::new(
            EventSource::Twitch,
            "chat.message",
            serde_json::json!({ ChatPayload::KEY: payload }),
        )
    }

    fn delete_event(msg_id: &str) -> Event {
        let payload = ChatModerationPayload {
            action: ChatModerationAction::DeleteMessage {
                message_id: msg_id.to_owned(),
            },
        };
        Event::new(
            EventSource::Twitch,
            "chat.moderation",
            serde_json::json!({ ChatModerationPayload::KEY: payload }),
        )
    }

    fn message(msg_id: &str) -> FeedItem {
        FeedItem::Message(Arc::new(chat_event(msg_id)))
    }

    fn annotation(msg_id: &str) -> FeedItem {
        FeedItem::Annotation(Arc::new(delete_event(msg_id)))
    }

    fn gap(messages: u64, events: u64) -> FeedItem {
        FeedItem::Gap(FeedGap { messages, events })
    }

    fn erasure(platform_id: PlatformId) -> FeedItem {
        FeedItem::Annotation(Arc::new(
            PlatformDataErased { platform_id }.into_event(EventSource::Core, None),
        ))
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Shape {
        Msg(String),
        Note,
        Erased,
        Gap(u64, u64),
    }

    fn shapes(items: Vec<FeedItem>) -> Vec<Shape> {
        items
            .into_iter()
            .map(|item| match item {
                FeedItem::Message(event) => Shape::Msg(
                    event.payload[ChatPayload::KEY]["platform_msg_id"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                ),
                FeedItem::Annotation(event) if ChatFeed::is_erasure(&event) => Shape::Erased,
                FeedItem::Annotation(_) => Shape::Note,
                FeedItem::Gap(gap) => Shape::Gap(gap.messages, gap.events),
            })
            .collect()
    }

    fn msg(id: &str) -> Shape {
        Shape::Msg(id.to_owned())
    }

    fn inbox_after(pushes: Vec<FeedItem>) -> Vec<Shape> {
        let mut inbox = FeedInbox::new(CAP);
        for item in pushes {
            inbox.push(item);
        }
        shapes(inbox.take())
    }

    fn channel() -> Arc<FeedChannel> {
        Arc::new(FeedChannel {
            inbox: Mutex::new(FeedInbox::new(INBOX_CAPACITY)),
            wake: Notify::new(),
        })
    }

    fn small_bus(observer_capacity: usize) -> Arc<EventBus> {
        let config = BusTunables {
            bus_observer_capacity: observer_capacity,
            ..BusTunables::default()
        };
        EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig {
                config,
                ..forge_bus::EventBusConfig::default()
            },
        )
    }

    fn started_bridge(
        cx: &mut TestAppContext,
        items: Vec<FeedItem>,
    ) -> (Entity<ChatFeed>, Entity<EventLoss>) {
        let channel = channel();
        for item in items {
            channel.push(item);
        }
        let feed = cx.new(|_| ChatFeed::default());
        let loss = cx.new(|_| EventLoss::new());
        ChatFeedBridge { channel }.start(&mut cx.to_async(), feed.clone(), loss.clone());
        cx.run_until_parked();
        (feed, loss)
    }

    fn feed_repaints_after(cx: &mut TestAppContext, item: FeedItem) -> usize {
        let channel = channel();
        channel.push(item);
        let feed = cx.new(|_| ChatFeed::default());
        let notified = Rc::new(Cell::new(0_usize));
        let _observer = cx.update(|cx| {
            let notified = Rc::clone(&notified);
            cx.observe(&feed, move |_, _| notified.set(notified.get() + 1))
        });

        ChatFeedBridge { channel }.start(
            &mut cx.to_async(),
            feed.clone(),
            cx.new(|_| EventLoss::new()),
        );
        cx.run_until_parked();
        notified.get()
    }

    mod inbox {
        use super::*;

        #[test]
        fn at_capacity_drops_nothing() {
            let pushed = (0..CAP).map(|i| message(&format!("m{i}"))).collect();

            assert_eq!(
                inbox_after(pushed),
                vec![msg("m0"), msg("m1"), msg("m2"), msg("m3")]
            );
        }

        #[rstest]
        #[case::one(1)]
        #[case::three(3)]
        #[case::nine(9)]
        fn overflow_drops_oldest_messages_into_one_counted_leading_gap(#[case] over: usize) {
            let pushed = (0..CAP + over).map(|i| message(&format!("m{i}"))).collect();

            let mut expected = vec![Shape::Gap(over as u64, 0)];
            expected.extend((over..CAP + over).map(|i| msg(&format!("m{i}"))));
            assert_eq!(inbox_after(pushed), expected);
        }

        #[test]
        fn overflow_evicts_messages_behind_older_annotation_keeping_it() {
            let mut pushed = vec![annotation("m0")];
            pushed.extend((0..=CAP).map(|i| message(&format!("m{i}"))));

            assert_eq!(
                inbox_after(pushed),
                vec![
                    Shape::Note,
                    Shape::Gap(2, 0),
                    msg("m2"),
                    msg("m3"),
                    msg("m4")
                ]
            );
        }

        #[test]
        fn annotation_evicted_into_skipped_event_only_without_messages() {
            let pushed = (0..=CAP).map(|i| annotation(&format!("m{i}"))).collect();

            assert_eq!(
                inbox_after(pushed),
                vec![
                    Shape::Gap(0, 1),
                    Shape::Note,
                    Shape::Note,
                    Shape::Note,
                    Shape::Note
                ]
            );
        }

        #[test]
        fn overflow_spares_erasure_queued_ahead() {
            let mut pushed = vec![erasure(PlatformId::Twitch)];
            pushed.extend((0..CAP).map(|i| annotation(&format!("m{i}"))));

            assert_eq!(
                inbox_after(pushed),
                vec![
                    Shape::Erased,
                    Shape::Gap(0, 1),
                    Shape::Note,
                    Shape::Note,
                    Shape::Note
                ]
            );
        }

        #[test]
        fn overflow_keeps_every_erasure() {
            let pushed = (0..CAP + 2).map(|_| erasure(PlatformId::Kick)).collect();

            assert_eq!(
                inbox_after(pushed),
                (0..CAP + 2).map(|_| Shape::Erased).collect::<Vec<_>>()
            );
        }

        #[test]
        fn evicted_message_between_gaps_merges_them() {
            let mut pushed = vec![annotation("x"), gap(0, 2), message("m0"), gap(0, 3)];
            pushed.extend((1..CAP).map(|i| message(&format!("m{i}"))));

            assert_eq!(
                inbox_after(pushed),
                vec![
                    Shape::Note,
                    Shape::Gap(1, 5),
                    msg("m1"),
                    msg("m2"),
                    msg("m3")
                ]
            );
        }

        #[test]
        fn eviction_folds_into_following_skip_gap() {
            let mut pushed = vec![message("m0"), gap(0, 5)];
            pushed.extend((1..=CAP).map(|i| message(&format!("m{i}"))));

            assert_eq!(
                inbox_after(pushed),
                vec![Shape::Gap(1, 5), msg("m1"), msg("m2"), msg("m3"), msg("m4")]
            );
        }

        #[rstest]
        #[case::adjacent_merge(vec![gap(0, 2), gap(0, 3)], vec![Shape::Gap(0, 5)])]
        #[case::separated_by_message(
            vec![gap(0, 2), message("m0"), gap(0, 4)],
            vec![Shape::Gap(0, 2), msg("m0"), Shape::Gap(0, 4)]
        )]
        fn skip_gaps_merge_only_when_adjacent(
            #[case] pushed: Vec<FeedItem>,
            #[case] expected: Vec<Shape>,
        ) {
            assert_eq!(inbox_after(pushed), expected);
        }

        #[test]
        fn empty_gap_is_never_queued() {
            assert_eq!(
                inbox_after(vec![message("m0"), gap(0, 0), message("m1")]),
                vec![msg("m0"), msg("m1")]
            );
        }

        #[test]
        fn gaps_do_not_count_against_capacity() {
            let mut pushed = Vec::new();
            for i in 0..CAP {
                pushed.push(gap(0, 1));
                pushed.push(message(&format!("m{i}")));
            }

            assert_eq!(inbox_after(pushed).len(), 2 * CAP);
        }

        #[test]
        fn take_frees_whole_capacity_for_next_batch() {
            let mut inbox = FeedInbox::new(CAP);
            for i in 0..CAP {
                inbox.push(message(&format!("a{i}")));
            }
            inbox.take();
            for i in 0..CAP {
                inbox.push(message(&format!("b{i}")));
            }

            assert_eq!(
                shapes(inbox.take()),
                vec![msg("b0"), msg("b1"), msg("b2"), msg("b3")]
            );
        }
    }

    mod forward {
        use super::*;

        #[tokio::test]
        async fn passes_only_chat_rows_with_annotations_in_order() {
            let bus = small_bus(64);
            let subscription = bus.subscribe_observer(UI_CHAT_FEED);
            let parent = EventId::new();
            bus.publish(chat_event("m0"));
            bus.publish(Event::new(
                EventSource::Core,
                "timer.tick",
                serde_json::json!({}),
            ));
            bus.publish(Event::child_of(
                EventSource::Core,
                "command.matched",
                serde_json::json!({ "command": "!lurk" }),
                parent,
            ));
            bus.publish(Event::new(
                EventSource::Core,
                "command.matched",
                serde_json::json!({ "command": "!lurk" }),
            ));
            bus.publish(delete_event("m0"));
            bus.publish(chat_event("m1"));
            drop(bus);
            let channel = channel();

            forward(subscription, Arc::clone(&channel)).await;

            assert_eq!(
                shapes(channel.take()),
                vec![msg("m0"), Shape::Note, Shape::Note, msg("m1")]
            );
        }

        #[tokio::test]
        async fn turns_observer_lag_into_leading_event_gap() {
            const OBSERVER_CAP: usize = 2;
            const PUBLISHED: usize = 5;
            let bus = small_bus(OBSERVER_CAP);
            let subscription = bus.subscribe_observer(UI_CHAT_FEED);
            for i in 0..PUBLISHED {
                bus.publish(chat_event(&format!("m{i}")));
            }
            drop(bus);
            let channel = channel();

            forward(subscription, Arc::clone(&channel)).await;

            assert_eq!(
                shapes(channel.take()),
                vec![
                    Shape::Gap(0, (PUBLISHED - OBSERVER_CAP) as u64),
                    msg("m3"),
                    msg("m4")
                ]
            );
        }
    }

    mod bridge {
        use super::*;

        #[gpui::test]
        fn places_queued_gap_between_its_rows(cx: &mut TestAppContext) {
            let (feed, _) = started_bridge(cx, vec![message("m0"), gap(2, 1), message("m1")]);

            feed.read_with(cx, |feed, _| {
                let first = feed.start_seq();
                assert_eq!(
                    (
                        feed.messages().len(),
                        feed.gap_before(None, first),
                        feed.gap_before(Some(first), first + 1),
                    ),
                    (
                        2,
                        FeedGap::default(),
                        FeedGap {
                            messages: 2,
                            events: 1
                        }
                    )
                );
            });
        }

        #[gpui::test]
        fn deletion_queued_ahead_of_flood_marks_its_row(cx: &mut TestAppContext) {
            let channel = Arc::new(FeedChannel {
                inbox: Mutex::new(FeedInbox::new(CAP)),
                wake: Notify::new(),
            });
            channel.push(annotation("m0"));
            for i in 1..=2 * CAP {
                channel.push(message(&format!("m{i}")));
            }
            let feed = cx.new(|_| {
                let mut feed = ChatFeed::default();
                feed.apply_event(&chat_event("m0"));
                feed
            });

            ChatFeedBridge { channel }.start(
                &mut cx.to_async(),
                feed.clone(),
                cx.new(|_| EventLoss::new()),
            );
            cx.run_until_parked();

            feed.read_with(cx, |feed, _| {
                let first = feed.get(feed.start_seq()).unwrap();
                assert_eq!((first.id.as_ref(), first.moderated), ("m0", true));
            });
        }

        #[gpui::test]
        fn adds_only_display_drops_to_loss_total(cx: &mut TestAppContext) {
            let (_, loss) = started_bridge(cx, vec![gap(3, 0), message("m0"), gap(0, 7)]);

            assert_eq!(loss.read_with(cx, |loss, _| loss.total()), 3);
        }

        #[gpui::test]
        fn announces_erasure_after_dropping_rows_before_repaint(cx: &mut TestAppContext) {
            let channel = channel();
            channel.push(erasure(PlatformId::Twitch));
            let feed = cx.new(|_| {
                let mut feed = ChatFeed::default();
                feed.apply_event(&chat_event("m0"));
                feed
            });
            let seen: Rc<std::cell::RefCell<Vec<(&str, usize)>>> = Rc::default();
            let (_erased, _observer) = cx.update(|cx| {
                let on_erased = Rc::clone(&seen);
                let on_notify = Rc::clone(&seen);
                (
                    cx.subscribe(&feed, move |feed, erased: &PlatformDataErased, cx| {
                        assert_eq!(erased.platform_id, PlatformId::Twitch);
                        on_erased
                            .borrow_mut()
                            .push(("erased", feed.read(cx).messages().len()));
                    }),
                    cx.observe(&feed, move |feed, cx| {
                        on_notify
                            .borrow_mut()
                            .push(("repaint", feed.read(cx).messages().len()));
                    }),
                )
            });

            ChatFeedBridge { channel }.start(
                &mut cx.to_async(),
                feed.clone(),
                cx.new(|_| EventLoss::new()),
            );
            cx.run_until_parked();

            assert_eq!(*seen.borrow(), vec![("erased", 0), ("repaint", 0)]);
        }

        #[rstest]
        #[case::unmatched_annotation(annotation("ghost"), 0)]
        #[case::new_message(message("m0"), 1)]
        fn batch_repaints_feed_only_when_row_changed(
            #[case] item: FeedItem,
            #[case] repaints: usize,
        ) {
            let mut cx = TestAppContext::single();

            assert_eq!(feed_repaints_after(&mut cx, item), repaints);
        }
    }
}
