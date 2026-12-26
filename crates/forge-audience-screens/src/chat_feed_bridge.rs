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
