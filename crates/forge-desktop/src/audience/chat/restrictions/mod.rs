mod badge;
mod book;
mod lift;
mod signals;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use forge_components::{PushToast, STICKY_TOAST, ToastKind};
use forge_events::PlatformDataErased;
use forge_host::integrations::BuiltinRegistry;
use forge_platform_core::{
    BanListSource, BanListUnavailable, RestrictionStatusOutcome, ViewerRestriction,
};
use forge_runtime::EventBus;
use forge_types::{PlatformId, WallClock};
use gpui::{App, Context, Entity, Subscription, Task};

pub(crate) use self::badge::RestrictionBadge;
pub(crate) use self::book::{IssuedRestriction, ListingTicket};
use self::book::{ReadTicket, Restriction, RestrictionBook};
pub(crate) use self::lift::RestrictionLift;
use self::signals::{RestrictionSignal, restriction_signals};
use super::ban_labels::status_unavailable_notice;
use super::platform_gate::platform_is_running;
use super::viewer_actions::ViewerTarget;
use crate::app::async_bridge::{self, EventBatch};
use crate::audience::chat_author::{AuthorHandle, AuthorKey};
use crate::audience::chat_feed::ChatFeed;
use crate::integrations::integration_lifecycle::IntegrationLifecycle;

const STATUS_READ_DEADLINE: Duration = Duration::from_secs(30);
const COUNTDOWN_TICK: Duration = Duration::from_secs(60);
const PLATFORMS: [PlatformId; 3] = [PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick];

#[derive(Default)]
struct Attention {
    rows: HashMap<PlatformId, HashSet<String>>,
    card: Option<AuthorKey>,
}

impl Attention {
    fn wants(&self, platform: PlatformId, viewer_id: &str) -> bool {
        self.rows
            .get(&platform)
            .is_some_and(|rows| rows.contains(viewer_id))
            || self.card.as_ref().is_some_and(|card| {
                card.platform == platform && viewer_id_of(card) == Some(viewer_id)
            })
    }

    fn wanted(&self, platform: PlatformId) -> impl Iterator<Item = &str> {
        let rows = self
            .rows
            .get(&platform)
            .into_iter()
            .flatten()
            .map(String::as_str);
        let card = self
            .card
            .as_ref()
            .filter(|card| card.platform == platform)
            .and_then(viewer_id_of);
        rows.chain(card)
    }
}

fn viewer_id_of(key: &AuthorKey) -> Option<&str> {
    match &key.handle {
        AuthorHandle::ViewerId(viewer_id) => Some(viewer_id.as_ref()),
        AuthorHandle::Name(_) => None,
    }
}

struct RestrictionLink {
    builtins: BuiltinRegistry,
    lifecycle: Option<Entity<IntegrationLifecycle>>,
    running: HashSet<PlatformId>,
}

pub(crate) struct ViewerRestrictions {
    book: RestrictionBook,
    attention: Attention,
    rt_handle: tokio::runtime::Handle,
    clock: Arc<dyn WallClock>,
    link: Option<RestrictionLink>,
    ticking: bool,
    _reads: HashMap<PlatformId, Task<()>>,
    _retries: HashMap<PlatformId, Task<()>>,
    _tick: Option<Task<()>>,
    _bus_watch: Option<Task<()>>,
    _feed_erased: Subscription,
    _lifecycle_obs: Option<Subscription>,
}

impl ViewerRestrictions {
    pub(crate) fn new(
        feed: Entity<ChatFeed>,
        rt_handle: tokio::runtime::Handle,
        clock: Arc<dyn WallClock>,
        cx: &mut Context<Self>,
    ) -> Self {
        let feed_erased = cx.subscribe(&feed, |this, _, erased: &PlatformDataErased, cx| {
            this.forget_platform(erased.platform_id, cx)
        });
        Self {
            book: RestrictionBook::default(),
            attention: Attention::default(),
            rt_handle,
            clock,
            link: None,
            ticking: false,
            _reads: HashMap::new(),
            _retries: HashMap::new(),
            _tick: None,
            _bus_watch: None,
            _feed_erased: feed_erased,
            _lifecycle_obs: None,
        }
    }

    pub(crate) fn connect(
        &mut self,
        builtins: BuiltinRegistry,
        bus: &Arc<EventBus>,
        lifecycle: Option<Entity<IntegrationLifecycle>>,
        cx: &mut Context<Self>,
    ) {
        if self.link.is_some() {
            return;
        }
        self._lifecycle_obs = lifecycle
            .as_ref()
            .map(|lifecycle| cx.observe(lifecycle, |this, _, cx| this.sync_running(cx)));
        self._bus_watch = Some(Self::watch_ban_changes(bus, cx));
        self.link = Some(RestrictionLink {
            builtins,
            lifecycle,
            running: HashSet::new(),
        });
        self.sync_running(cx);
    }

    fn watch_ban_changes(bus: &Arc<EventBus>, cx: &mut Context<Self>) -> Task<()> {
        let mut subscription = bus.subscribe();
        cx.spawn(async move |this, cx| {
            while let EventBatch::Ready(batch) =
                async_bridge::recv_event_batch(&mut subscription).await
            {
                let signals = restriction_signals(&batch);
                if signals.is_empty() {
                    continue;
                }
                let alive = this.update(cx, |this, cx| this.apply_signals(signals, cx));
                if alive.is_err() {
                    break;
                }
            }
        })
    }

    fn readable_source(&self, platform: PlatformId, cx: &App) -> Option<Arc<dyn BanListSource>> {
        let link = self.link.as_ref()?;
        if !platform_is_running(link.lifecycle.as_ref().map(|l| l.read(cx)), platform) {
            return None;
        }
        link.builtins
            .get(&platform.integration_id())
            .and_then(|object| object.ban_list)
    }

    fn sync_running(&mut self, cx: &mut Context<Self>) {
        let running: HashSet<PlatformId> = PLATFORMS
            .into_iter()
            .filter(|platform| self.readable_source(*platform, cx).is_some())
            .collect();
        let Some(link) = self.link.as_mut() else {
            return;
        };
        let reconnected: Vec<PlatformId> = running.difference(&link.running).copied().collect();
        link.running = running;
        for platform in reconnected {
            self.forget_platform(platform, cx);
        }
        self.want_attended(cx);
    }

    pub(crate) fn show_rows(&mut self, rows: &[AuthorKey], cx: &mut Context<Self>) {
        let mut shown: HashMap<PlatformId, HashSet<String>> = HashMap::new();
        for key in rows {
            if let Some(viewer_id) = viewer_id_of(key) {
                shown
                    .entry(key.platform)
                    .or_default()
                    .insert(viewer_id.to_owned());
            }
        }
        self.attention.rows = shown;
        self.want_attended(cx);
    }

    pub(crate) fn open_card(&mut self, key: &AuthorKey, cx: &mut Context<Self>) {
        let Some(viewer_id) = viewer_id_of(key) else {
            self.attention.card = None;
            self.keep_attended();
            return;
        };
        self.attention.card = Some(key.clone());
        self.book.reread(key.platform, viewer_id);
        self.keep_attended();
        self.pump(key.platform, cx);
    }

    fn keep_attended(&mut self) {
        for platform in PLATFORMS {
            self.book.keep_wanted(platform, |viewer_id| {
                self.attention.wants(platform, viewer_id)
            });
        }
    }

    fn want_attended(&mut self, cx: &mut Context<Self>) {
        self.keep_attended();
        let Some(link) = self.link.as_ref() else {
            return;
        };
        let readable: Vec<PlatformId> = PLATFORMS
            .into_iter()
            .filter(|platform| link.running.contains(platform))
            .collect();
        for platform in &readable {
            self.book.want(*platform, self.attention.wanted(*platform));
        }
        for platform in readable {
            self.pump(platform, cx);
        }
    }

    fn pump(&mut self, platform: PlatformId, cx: &mut Context<Self>) {
        let Some(source) = self.readable_source(platform, cx) else {
            return;
        };
        let Some(ticket) = self.book.take_batch(platform) else {
            return;
        };
        let viewer_ids = ticket.viewer_ids.clone();
        let reply = async_bridge::on_runtime(&self.rt_handle, async move {
            tokio::time::timeout(STATUS_READ_DEADLINE, source.restriction_status(&viewer_ids))
                .await
                .unwrap_or(RestrictionStatusOutcome::Unavailable(
                    BanListUnavailable::Transport,
                ))
        });
        let read = cx.spawn(async move |this, cx| {
            let outcome = reply.await.unwrap_or(RestrictionStatusOutcome::Unavailable(
                BanListUnavailable::Transport,
            ));
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| {
                this.apply_read(platform, &ticket, outcome, cx);
            });
        });
        self._reads.insert(platform, read);
    }

    pub(crate) fn apply_read(
        &mut self,
        platform: PlatformId,
        ticket: &ReadTicket,
        outcome: RestrictionStatusOutcome,
        cx: &mut Context<Self>,
    ) {
        let now = self.clock.now();
        let unreadable = match &outcome {
            RestrictionStatusOutcome::Unavailable(reason) => Some(*reason),
            RestrictionStatusOutcome::Restricted(_) => None,
        };
        if self.book.apply_read(platform, ticket, outcome, now) {
            if let Some(reason) = unreadable {
                self.report_unreadable(platform, reason, cx);
            }
            self.arm_retry(platform, cx);
            self.changed(cx);
        }
        self.pump(platform, cx);
    }

    fn report_unreadable(
        &mut self,
        platform: PlatformId,
        reason: BanListUnavailable,
        cx: &mut Context<Self>,
    ) {
        let Some(notice) = status_unavailable_notice(platform, reason) else {
            return;
        };
        if self.book.first_report_of(platform, reason) {
            cx.push_toast_full(ToastKind::Info, notice, None, None, STICKY_TOAST);
        }
    }

    fn arm_retry(&mut self, platform: PlatformId, cx: &mut Context<Self>) {
        let Some(wait) = self.book.retry_wait(platform, self.clock.now()) else {
            self._retries.remove(&platform);
            return;
        };
        let retry = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the retry is due"
            )]
            let _ = this.update(cx, |this, cx| this.on_retry_due(platform, cx));
        });
        self._retries.insert(platform, retry);
    }

    pub(crate) fn on_retry_due(&mut self, platform: PlatformId, cx: &mut Context<Self>) {
        self.book.keep_wanted(platform, |viewer_id| {
            self.attention.wants(platform, viewer_id)
        });
        if self.book.retry_if_due(platform, self.clock.now()) {
            self._retries.remove(&platform);
            self.pump(platform, cx);
        } else {
            self.arm_retry(platform, cx);
        }
    }

    pub(crate) fn apply_signals(
        &mut self,
        signals: Vec<RestrictionSignal>,
        cx: &mut Context<Self>,
    ) {
        let now = self.clock.now();
        let mut reread: Vec<PlatformId> = Vec::new();
        for signal in signals {
            match signal {
                RestrictionSignal::Set {
                    platform,
                    viewer_id,
                    restriction,
                } => self
                    .book
                    .apply_change(platform, &viewer_id, restriction, now),
                RestrictionSignal::Reread {
                    platform,
                    viewer_id,
                } => {
                    self.book.reread(platform, &viewer_id);
                    if !reread.contains(&platform) {
                        reread.push(platform);
                    }
                }
            }
        }
        for platform in reread {
            self.pump(platform, cx);
        }
        self.changed(cx);
    }

    pub(crate) fn record_issued(
        &mut self,
        target: &ViewerTarget,
        issued: IssuedRestriction,
        cx: &mut Context<Self>,
    ) {
        let Some(viewer_id) = target.viewer_id.as_deref() else {
            return;
        };
        let now = self.clock.now();
        self.book.apply_change(
            target.platform,
            viewer_id,
            Restriction::issued(issued, now),
            now,
        );
        self.changed(cx);
    }

    pub(crate) fn listing_ticket(&mut self, platform: PlatformId) -> ListingTicket {
        self.book.listing_ticket(platform)
    }

    pub(crate) fn apply_listing(
        &mut self,
        platform: PlatformId,
        ticket: ListingTicket,
        listed: &[ViewerRestriction],
        complete: bool,
        cx: &mut Context<Self>,
    ) {
        let now = self.clock.now();
        if self
            .book
            .apply_listing(platform, ticket, listed, complete, now)
        {
            self.changed(cx);
        }
    }

    pub(crate) fn badge_of(&self, key: &AuthorKey) -> Option<RestrictionBadge> {
        let AuthorHandle::ViewerId(viewer_id) = &key.handle else {
            return None;
        };
        let restriction = self.book.restriction(key.platform, viewer_id)?;
        RestrictionBadge::of(key.platform, restriction, self.clock.now())
    }

    pub(crate) fn lift_of(&self, target: &ViewerTarget) -> Option<RestrictionLift> {
        let viewer_id = target.viewer_id.as_deref()?;
        let restriction = self.book.restriction(target.platform, viewer_id)?;
        RestrictionLift::of(restriction, self.clock.now())
    }

    pub(crate) fn apply_unbanned(
        &mut self,
        platform: PlatformId,
        viewer_id: &str,
        cx: &mut Context<Self>,
    ) {
        let now = self.clock.now();
        self.book
            .apply_change(platform, viewer_id, Restriction::Clear, now);
        self.changed(cx);
    }

    pub(crate) fn forget_platform(&mut self, platform: PlatformId, cx: &mut Context<Self>) {
        self.book.forget(platform);
        self._reads.remove(&platform);
        self._retries.remove(&platform);
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.ensure_tick(cx);
        cx.notify();
    }

    fn ensure_tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking || !self.book.counts_down() {
            return;
        }
        self.ticking = true;
        self._tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(COUNTDOWN_TICK).await;
                let keeps_ticking = this.update(cx, |this, cx| this.on_tick(cx));
                if !matches!(keeps_ticking, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(crate) fn on_tick(&mut self, cx: &mut Context<Self>) -> bool {
        self.book.prune(self.clock.now());
        self.ticking = self.book.counts_down();
        cx.notify();
        self.ticking
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use forge_platform_core::{
        BanDuration, BanListUnavailable, RestrictionStatusOutcome, UnbanAbility,
    };
    use forge_types::{PlatformId, WallClock};
    use gpui::{AppContext, Entity, TestAppContext};
    use time::OffsetDateTime;

    use super::book::Restriction;
    use super::signals::RestrictionSignal;
    use super::{COUNTDOWN_TICK, ViewerRestrictions};
    use crate::audience::chat::viewer_actions::ViewerTarget;
    use crate::audience::chat_author::AuthorKey;
    use crate::audience::chat_feed::ChatFeed;
    use crate::test_support::runtime;

    struct SteppedClock(Mutex<OffsetDateTime>);

    impl SteppedClock {
        fn set(&self, now: OffsetDateTime) {
            *self.0.lock().unwrap() = now;
        }
    }

    impl WallClock for SteppedClock {
        fn now(&self) -> OffsetDateTime {
            *self.0.lock().unwrap()
        }
    }

    fn start() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid instant")
    }

    fn mount(cx: &mut TestAppContext, clock: &Arc<SteppedClock>) -> Entity<ViewerRestrictions> {
        let rt = runtime();
        let feed = cx.new(|_| ChatFeed::new());
        let clock: Arc<dyn WallClock> = clock.clone();
        cx.new(|cx| ViewerRestrictions::new(feed, rt.handle().clone(), clock, cx))
    }

    fn restrict(
        cx: &mut TestAppContext,
        restrictions: &Entity<ViewerRestrictions>,
        duration: BanDuration,
    ) {
        restrictions.update(cx, |restrictions, cx| {
            restrictions.apply_signals(
                vec![RestrictionSignal::Set {
                    platform: PlatformId::Twitch,
                    viewer_id: "42".to_owned(),
                    restriction: Restriction::Restricted {
                        duration,
                        unban: UnbanAbility::Allowed,
                    },
                }],
                cx,
            )
        });
    }

    fn tick(cx: &mut TestAppContext) {
        cx.executor().advance_clock(COUNTDOWN_TICK);
        cx.run_until_parked();
    }

    fn state(
        cx: &mut TestAppContext,
        restrictions: &Entity<ViewerRestrictions>,
    ) -> (Option<Restriction>, bool) {
        restrictions.read_with(cx, |restrictions, _| {
            (
                restrictions.book.restriction(PlatformId::Twitch, "42"),
                restrictions.ticking,
            )
        })
    }

    #[gpui::test]
    fn a_timeout_turns_clear_on_the_first_countdown_tick_past_its_end_and_the_tick_stops(
        cx: &mut TestAppContext,
    ) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);
        let end = start() + Duration::from_secs(90);
        restrict(cx, &restrictions, BanDuration::Until(end));

        tick(cx);
        let before_end = state(cx, &restrictions);
        clock.set(end);
        tick(cx);

        assert_eq!(
            before_end,
            (
                Some(Restriction::Restricted {
                    duration: BanDuration::Until(end),
                    unban: UnbanAbility::Allowed,
                }),
                true,
            )
        );
        assert_eq!(state(cx, &restrictions), (Some(Restriction::Clear), false));
    }

    #[gpui::test]
    fn a_badge_is_looked_up_only_for_an_author_known_by_viewer_id(cx: &mut TestAppContext) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);
        restrict(cx, &restrictions, BanDuration::Permanent);

        let shown = restrictions.read_with(cx, |restrictions, _| {
            (
                restrictions
                    .badge_of(&AuthorKey::by_viewer_id(PlatformId::Twitch, "42"))
                    .is_some(),
                restrictions
                    .badge_of(&AuthorKey::by_name(PlatformId::Twitch, "42"))
                    .is_some(),
            )
        });

        assert_eq!(shown, (true, false));
    }

    #[gpui::test]
    fn a_lift_is_offered_only_for_a_viewer_known_by_viewer_id(cx: &mut TestAppContext) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);
        restrict(cx, &restrictions, BanDuration::Permanent);
        let viewer = |viewer_id: Option<&str>| ViewerTarget {
            platform: PlatformId::Twitch,
            name: "42".to_owned(),
            viewer_id: viewer_id.map(str::to_owned),
        };

        let offered = restrictions.read_with(cx, |restrictions, _| {
            (
                restrictions.lift_of(&viewer(Some("42"))).is_some(),
                restrictions.lift_of(&viewer(None)).is_some(),
            )
        });

        assert_eq!(offered, (true, false));
    }

    #[gpui::test]
    fn a_permanent_ban_starts_no_countdown(cx: &mut TestAppContext) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);

        restrict(cx, &restrictions, BanDuration::Permanent);

        assert!(!state(cx, &restrictions).1);
    }

    fn target(platform: PlatformId, viewer_id: Option<&str>) -> ViewerTarget {
        ViewerTarget {
            platform,
            name: "viewer".to_owned(),
            viewer_id: viewer_id.map(str::to_owned),
        }
    }

    #[gpui::test]
    fn moderating_a_viewer_queues_a_fresh_status_read_on_every_platform(cx: &mut TestAppContext) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);

        let queued = restrictions.update(cx, |restrictions, cx| {
            [PlatformId::Twitch, PlatformId::Kick, PlatformId::YouTube].map(|platform| {
                restrictions.note_moderated(&target(platform, Some("42")), cx);
                restrictions
                    .book
                    .take_batch(platform)
                    .map(|ticket| ticket.viewer_ids)
            })
        });

        assert_eq!(queued, [(); 3].map(|()| Some(vec!["42".to_owned()])));
    }

    #[gpui::test]
    fn moderating_a_viewer_without_an_id_queues_nothing(cx: &mut TestAppContext) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);

        let queued = restrictions.update(cx, |restrictions, cx| {
            restrictions.note_moderated(&target(PlatformId::Twitch, None), cx);
            restrictions.book.take_batch(PlatformId::Twitch).is_some()
        });

        assert!(!queued);
    }

    #[gpui::test]
    fn a_transport_failure_rereads_the_parked_viewers_once_the_wait_has_elapsed(
        cx: &mut TestAppContext,
    ) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);
        restrictions.update(cx, |restrictions, cx| {
            restrictions.book.want(PlatformId::Twitch, ["42"]);
            let ticket = restrictions
                .book
                .take_batch(PlatformId::Twitch)
                .expect("a read starts");
            restrictions.apply_read(
                PlatformId::Twitch,
                &ticket,
                RestrictionStatusOutcome::Unavailable(BanListUnavailable::Transport),
                cx,
            );
        });
        let wait = Duration::from_secs(15);

        cx.executor().advance_clock(wait - Duration::from_secs(1));
        cx.run_until_parked();
        let early = restrictions.update(cx, |restrictions, _| {
            restrictions.book.take_batch(PlatformId::Twitch)
        });
        clock.set(start() + wait);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let due = restrictions.update(cx, |restrictions, _| {
            restrictions
                .book
                .take_batch(PlatformId::Twitch)
                .map(|ticket| ticket.viewer_ids)
        });

        assert!(early.is_none());
        assert_eq!(due, Some(vec!["42".to_owned()]));
    }
}
