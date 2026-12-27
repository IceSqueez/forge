mod badge;
mod book;
mod lift;
mod signals;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use forge_bus::EventBus;
use forge_components::{PushToast, STICKY_TOAST, ToastKind};
use forge_events::PlatformDataErased;
use forge_host::BuiltinRegistry;
use forge_platform_core::{
    BanListSource, BanListUnavailable, RestrictionStatusOutcome, ViewerRestriction,
};
use forge_types::{PlatformId, WallClock};
use gpui::{App, Context, Entity, Subscription, Task};

pub(crate) use self::badge::RestrictionBadge;
pub(crate) use self::book::{IssuedRestriction, ListingTicket};
use self::book::{ReadTicket, Restriction, RestrictionBook};
pub(crate) use self::lift::RestrictionLift;
pub(crate) use self::signals::restriction_platform;
use self::signals::{RestrictionSignal, restriction_signals};
use super::ban_labels::status_unavailable_notice;
use super::platform_gate::platform_is_running;
use super::viewer_actions::ViewerTarget;
use crate::chat_author::{AuthorHandle, AuthorKey};
use crate::chat_feed::ChatFeed;
use crate::event_categories::EventCategories;
use forge_integration_presence::IntegrationLifecycle;
use forge_ui_base::EventBatch;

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
        catalog: EventCategories,
        lifecycle: Option<Entity<IntegrationLifecycle>>,
        cx: &mut Context<Self>,
    ) {
        if self.link.is_some() {
            return;
        }
        self._lifecycle_obs = lifecycle
            .as_ref()
            .map(|lifecycle| cx.observe(lifecycle, |this, _, cx| this.sync_running(cx)));
        self._bus_watch = Some(Self::watch_ban_changes(bus, catalog, cx));
        self.link = Some(RestrictionLink {
            builtins,
            lifecycle,
            running: HashSet::new(),
        });
        self.sync_running(cx);
    }

    fn watch_ban_changes(
        bus: &Arc<EventBus>,
        catalog: EventCategories,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let mut subscription = bus.subscribe();
        cx.spawn(async move |this, cx| {
            while let EventBatch::Ready(batch) =
                forge_ui_base::recv_event_batch(&mut subscription).await
            {
                let signals = restriction_signals(&batch, &catalog);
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
        let reply = forge_ui_base::on_runtime(&self.rt_handle, async move {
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

    fn apply_read(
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

    fn on_retry_due(&mut self, platform: PlatformId, cx: &mut Context<Self>) {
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

    fn apply_signals(&mut self, signals: Vec<RestrictionSignal>, cx: &mut Context<Self>) {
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

    fn forget_platform(&mut self, platform: PlatformId, cx: &mut Context<Self>) {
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

    fn on_tick(&mut self, cx: &mut Context<Self>) -> bool {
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
    use rstest::rstest;
    use time::OffsetDateTime;

    use forge_bus::EventBus;
    use forge_host::{BuiltinObject, BuiltinRegistry};
    use forge_integration_lifecycle::LifecycleState;
    use forge_platform_core::{BanListOutcome, BanListSource, BanPageToken, ViewerRestriction};

    use super::book::{IssuedRestriction, Restriction};
    use super::signals::RestrictionSignal;
    use super::{COUNTDOWN_TICK, ViewerRestrictions};
    use crate::chat::tests::{chat_states, message};
    use crate::chat::viewer_actions::ViewerTarget;
    use crate::chat_author::AuthorKey;
    use crate::chat_feed::{ChatFeed, ChatMessage};
    use crate::test_support::{quiet_bus, runtime, settle_runtime_work, switch_lifecycle};
    use forge_integration_presence::IntegrationLifecycle;
    use forge_integration_presence::unavailable_builtin;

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
        let feed = cx.new(|_| ChatFeed::default());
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

    fn countdown_state(cx: &mut TestAppContext, past_end: bool) -> (Option<Restriction>, bool) {
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);
        let end = start() + Duration::from_secs(90);
        restrict(cx, &restrictions, BanDuration::Until(end));

        tick(cx);
        if past_end {
            clock.set(end);
            tick(cx);
        }
        state(cx, &restrictions)
    }

    mod countdown {
        use super::*;

        #[gpui::test]
        fn keeps_timeout_ticking_before_end(cx: &mut TestAppContext) {
            let end = start() + Duration::from_secs(90);

            assert_eq!(
                countdown_state(cx, false),
                (
                    Some(Restriction::Restricted {
                        duration: BanDuration::Until(end),
                        unban: UnbanAbility::Allowed,
                    }),
                    true,
                )
            );
        }

        #[gpui::test]
        fn clears_timeout_on_first_tick_past_end(cx: &mut TestAppContext) {
            assert_eq!(countdown_state(cx, true).0, Some(Restriction::Clear));
        }

        #[gpui::test]
        fn stops_once_timeout_cleared(cx: &mut TestAppContext) {
            assert!(!countdown_state(cx, true).1);
        }

        #[gpui::test]
        fn permanent_ban_starts_none(cx: &mut TestAppContext) {
            let clock = Arc::new(SteppedClock(Mutex::new(start())));
            let restrictions = mount(cx, &clock);

            restrict(cx, &restrictions, BanDuration::Permanent);

            assert!(!state(cx, &restrictions).1);
        }
    }

    #[rstest]
    #[case::by_viewer_id(AuthorKey::by_viewer_id(PlatformId::Twitch, "42"), true)]
    #[case::by_name(AuthorKey::by_name(PlatformId::Twitch, "42"), false)]
    fn badge_shown_only_for_author_known_by_viewer_id(
        #[case] author: AuthorKey,
        #[case] shown: bool,
    ) {
        let mut cx = TestAppContext::single();
        let cx = &mut cx;
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);
        restrict(cx, &restrictions, BanDuration::Permanent);

        assert_eq!(
            restrictions.read_with(cx, |restrictions, _| restrictions
                .badge_of(&author)
                .is_some()),
            shown
        );
    }

    #[rstest]
    #[case::with_id(Some("42"), true)]
    #[case::without_id(None, false)]
    fn lift_offered_only_for_viewer_known_by_viewer_id(
        #[case] viewer_id: Option<&str>,
        #[case] offered: bool,
    ) {
        let mut cx = TestAppContext::single();
        let cx = &mut cx;
        let clock = Arc::new(SteppedClock(Mutex::new(start())));
        let restrictions = mount(cx, &clock);
        restrict(cx, &restrictions, BanDuration::Permanent);
        let viewer = ViewerTarget {
            platform: PlatformId::Twitch,
            name: "42".to_owned(),
            viewer_id: viewer_id.map(str::to_owned),
        };

        assert_eq!(
            restrictions.read_with(cx, |restrictions, _| restrictions
                .lift_of(&viewer)
                .is_some()),
            offered
        );
    }

    fn target(platform: PlatformId, viewer_id: Option<&str>) -> ViewerTarget {
        ViewerTarget {
            platform,
            name: "viewer".to_owned(),
            viewer_id: viewer_id.map(str::to_owned),
        }
    }

    fn queued(
        cx: &mut TestAppContext,
        restrictions: &Entity<ViewerRestrictions>,
        platform: PlatformId,
    ) -> Option<Vec<String>> {
        restrictions.update(cx, |restrictions, _| {
            restrictions
                .book
                .take_batch(platform)
                .map(|ticket| ticket.viewer_ids)
        })
    }

    fn twitch_viewer(viewer_id: &str) -> AuthorKey {
        AuthorKey::by_viewer_id(PlatformId::Twitch, viewer_id)
    }

    mod record_issued {
        use super::*;

        fn recorded(cx: &mut TestAppContext, issued: IssuedRestriction) -> Restrictions {
            let clock = Arc::new(SteppedClock(Mutex::new(start())));
            let restrictions = mount(cx, &clock);

            restrictions.update(cx, |restrictions, cx| {
                restrictions.record_issued(&target(PlatformId::Twitch, Some("42")), issued, cx)
            });
            restrictions
        }

        type Restrictions = Entity<ViewerRestrictions>;

        #[rstest]
        #[case::ban(IssuedRestriction::Ban, BanDuration::Permanent)]
        #[case::timeout(
            IssuedRestriction::Timeout(Duration::from_secs(600)),
            BanDuration::Until(start() + Duration::from_secs(600))
        )]
        fn records_restriction_at_once(
            #[case] issued: IssuedRestriction,
            #[case] expected: BanDuration,
        ) {
            let mut cx = TestAppContext::single();
            let restrictions = recorded(&mut cx, issued);

            assert_eq!(
                state(&mut cx, &restrictions).0,
                Some(Restriction::Restricted {
                    duration: expected,
                    unban: UnbanAbility::Allowed,
                })
            );
        }

        #[gpui::test]
        fn queues_no_read(cx: &mut TestAppContext) {
            let restrictions = recorded(cx, IssuedRestriction::Ban);

            assert_eq!(queued(cx, &restrictions, PlatformId::Twitch), None);
        }

        #[gpui::test]
        fn ignores_viewer_without_id(cx: &mut TestAppContext) {
            let clock = Arc::new(SteppedClock(Mutex::new(start())));
            let restrictions = mount(cx, &clock);

            restrictions.update(cx, |restrictions, cx| {
                restrictions.record_issued(
                    &target(PlatformId::Twitch, None),
                    IssuedRestriction::Ban,
                    cx,
                )
            });

            assert_eq!(state(cx, &restrictions).0, None);
        }
    }

    #[derive(Default)]
    struct StatusReads {
        asked: Mutex<Vec<Vec<String>>>,
        restricted: Mutex<Vec<String>>,
    }

    impl StatusReads {
        fn asked(&self) -> Vec<Vec<String>> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl BanListSource for StatusReads {
        async fn list_bans(&self, _after: Option<&BanPageToken>) -> BanListOutcome {
            BanListOutcome::Unavailable(BanListUnavailable::Transport)
        }

        async fn restriction_status(&self, viewer_ids: &[String]) -> RestrictionStatusOutcome {
            self.asked.lock().unwrap().push(viewer_ids.to_vec());
            let restricted = self.restricted.lock().unwrap().clone();
            RestrictionStatusOutcome::Restricted(
                viewer_ids
                    .iter()
                    .filter(|viewer_id| restricted.contains(viewer_id))
                    .map(|viewer_id| ViewerRestriction {
                        viewer_id: viewer_id.clone(),
                        duration: BanDuration::Permanent,
                        unban: UnbanAbility::Allowed,
                    })
                    .collect(),
            )
        }
    }

    struct Linked {
        rt: tokio::runtime::Runtime,
        _bus: Arc<EventBus>,
        feed: Entity<ChatFeed>,
        lifecycle: Entity<IntegrationLifecycle>,
        restrictions: Entity<ViewerRestrictions>,
        twitch: Arc<StatusReads>,
        kick: Arc<StatusReads>,
    }

    impl Linked {
        fn mount(cx: &mut TestAppContext, kick_state: LifecycleState) -> Self {
            let rt = runtime();
            let _enter = rt.enter();
            let twitch = Arc::new(StatusReads::default());
            let kick = Arc::new(StatusReads::default());
            let builtins = BuiltinRegistry::default();
            for (platform, source) in [(PlatformId::Twitch, &twitch), (PlatformId::Kick, &kick)] {
                builtins.install(BuiltinObject {
                    ban_list: Some(Arc::clone(source) as Arc<dyn BanListSource>),
                    ..unavailable_builtin(&platform.integration_id())
                });
            }
            let lifecycle = cx.new(|_| {
                IntegrationLifecycle::new(chat_states(&[
                    (PlatformId::Twitch.integration_id(), LifecycleState::Running),
                    (PlatformId::Kick.integration_id(), kick_state),
                ]))
            });
            let feed = cx.new(|_| ChatFeed::default());
            let clock: Arc<dyn WallClock> = Arc::new(SteppedClock(Mutex::new(start())));
            let handle = rt.handle().clone();
            let watched = feed.clone();
            let restrictions = cx.new(|cx| ViewerRestrictions::new(watched, handle, clock, cx));
            let bus = quiet_bus(&rt);
            let link = lifecycle.clone();
            restrictions.update(cx, |restrictions, cx| {
                restrictions.connect(
                    builtins,
                    &bus,
                    crate::test_support::platform_event_catalog(),
                    Some(link),
                    cx,
                )
            });
            settle_runtime_work(cx, &rt);
            Self {
                rt,
                _bus: bus,
                feed,
                lifecycle,
                restrictions,
                twitch,
                kick,
            }
        }

        fn show(&self, cx: &mut TestAppContext, rows: &[AuthorKey]) {
            self.restrictions
                .update(cx, |restrictions, cx| restrictions.show_rows(rows, cx));
            settle_runtime_work(cx, &self.rt);
        }

        fn open_card(&self, cx: &mut TestAppContext, key: &AuthorKey) {
            self.restrictions
                .update(cx, |restrictions, cx| restrictions.open_card(key, cx));
            settle_runtime_work(cx, &self.rt);
        }

        fn twitch_restriction(
            &self,
            cx: &mut TestAppContext,
            viewer_id: &str,
        ) -> Option<Restriction> {
            self.restrictions.read_with(cx, |restrictions, _| {
                restrictions.book.restriction(PlatformId::Twitch, viewer_id)
            })
        }
    }

    fn ids(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|id| (*id).to_owned()).collect()
    }

    fn reconnected(cx: &mut TestAppContext) -> Linked {
        let linked = Linked::mount(cx, LifecycleState::Running);
        linked.show(cx, &[twitch_viewer("a")]);
        linked.restrictions.update(cx, |restrictions, cx| {
            restrictions.apply_signals(
                vec![RestrictionSignal::Set {
                    platform: PlatformId::Twitch,
                    viewer_id: "z".to_owned(),
                    restriction: Restriction::Restricted {
                        duration: BanDuration::Permanent,
                        unban: UnbanAbility::Allowed,
                    },
                }],
                cx,
            )
        });
        linked
            .twitch
            .restricted
            .lock()
            .unwrap()
            .push("a".to_owned());

        for state in [LifecycleState::Starting, LifecycleState::Running] {
            switch_lifecycle(
                cx,
                &linked.lifecycle,
                chat_states(&[(PlatformId::Twitch.integration_id(), state)]),
            );
            settle_runtime_work(cx, &linked.rt);
        }
        linked
    }

    mod reconnect {
        use super::*;

        #[gpui::test]
        fn forgets_known_restrictions(cx: &mut TestAppContext) {
            let linked = reconnected(cx);

            assert_eq!(linked.twitch_restriction(cx, "z"), None);
        }

        #[gpui::test]
        fn rereads_viewers_in_view(cx: &mut TestAppContext) {
            let linked = reconnected(cx);

            assert_eq!(linked.twitch.asked(), [ids(&["a"]), ids(&["a"])]);
        }

        #[gpui::test]
        fn records_reread_status(cx: &mut TestAppContext) {
            let linked = reconnected(cx);

            assert_eq!(
                linked.twitch_restriction(cx, "a"),
                Some(Restriction::Restricted {
                    duration: BanDuration::Permanent,
                    unban: UnbanAbility::Allowed,
                })
            );
        }
    }

    mod queue {
        use super::*;

        #[gpui::test]
        fn new_card_drops_previous_off_screen_viewer(cx: &mut TestAppContext) {
            let clock = Arc::new(SteppedClock(Mutex::new(start())));
            let restrictions = mount(cx, &clock);

            restrictions.update(cx, |restrictions, cx| {
                restrictions.open_card(&twitch_viewer("a"), cx);
                restrictions.open_card(&twitch_viewer("b"), cx);
            });

            assert_eq!(
                queued(cx, &restrictions, PlatformId::Twitch),
                Some(vec!["b".to_owned()])
            );
        }

        #[gpui::test]
        fn name_only_card_drops_previous_viewer(cx: &mut TestAppContext) {
            let clock = Arc::new(SteppedClock(Mutex::new(start())));
            let restrictions = mount(cx, &clock);

            restrictions.update(cx, |restrictions, cx| {
                restrictions.open_card(&twitch_viewer("a"), cx);
                restrictions.open_card(&AuthorKey::by_name(PlatformId::Twitch, "a"), cx);
            });

            assert_eq!(queued(cx, &restrictions, PlatformId::Twitch), None);
        }

        #[rstest]
        #[case::card_open(true)]
        #[case::card_closed(false)]
        fn off_screen_viewer_stays_only_while_card_open(#[case] card_open: bool) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let clock = Arc::new(SteppedClock(Mutex::new(start())));
            let restrictions = mount(cx, &clock);

            restrictions.update(cx, |restrictions, cx| {
                restrictions.book.want(PlatformId::Twitch, ["a"]);
                if card_open {
                    restrictions.open_card(&twitch_viewer("a"), cx);
                }
                restrictions.show_rows(&[], cx);
            });

            assert_eq!(
                queued(cx, &restrictions, PlatformId::Twitch).is_some(),
                card_open
            );
        }
    }

    mod status_read {
        use super::*;

        #[gpui::test]
        fn covers_only_unknown_viewers_in_view(cx: &mut TestAppContext) {
            let linked = Linked::mount(cx, LifecycleState::Running);

            linked.show(cx, &[twitch_viewer("a"), twitch_viewer("b")]);
            linked.show(
                cx,
                &[twitch_viewer("a"), twitch_viewer("b"), twitch_viewer("c")],
            );

            assert_eq!(linked.twitch.asked(), [ids(&["a", "b"]), ids(&["c"])]);
        }

        #[gpui::test]
        fn skips_platform_not_running(cx: &mut TestAppContext) {
            let linked = Linked::mount(cx, LifecycleState::Disabled);

            linked.show(cx, &[AuthorKey::by_viewer_id(PlatformId::Kick, "a")]);

            assert!(linked.kick.asked().is_empty());
        }

        #[gpui::test]
        fn skipped_for_new_feed_message(cx: &mut TestAppContext) {
            let linked = Linked::mount(cx, LifecycleState::Running);

            linked.feed.update(cx, |feed, cx| {
                feed.push(ChatMessage {
                    author_id: Some("a".into()),
                    ..message(0, false)
                });
                cx.notify();
            });
            settle_runtime_work(cx, &linked.rt);

            assert!(linked.twitch.asked().is_empty());
        }

        #[gpui::test]
        fn repeats_on_every_card_open(cx: &mut TestAppContext) {
            let linked = Linked::mount(cx, LifecycleState::Running);

            linked.open_card(cx, &twitch_viewer("a"));
            linked.open_card(cx, &twitch_viewer("a"));

            assert_eq!(linked.twitch.asked(), [ids(&["a"]), ids(&["a"])]);
        }

        #[rstest]
        #[case::before_wait(false, None)]
        #[case::after_wait(true, Some(vec!["42".to_owned()]))]
        fn repeats_for_parked_viewers_once_transport_wait_elapsed(
            #[case] wait_elapsed: bool,
            #[case] expected: Option<Vec<String>>,
        ) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let clock = Arc::new(SteppedClock(Mutex::new(start())));
            let restrictions = mount(cx, &clock);
            restrictions.update(cx, |restrictions, cx| {
                restrictions.show_rows(&[twitch_viewer("42")], cx);
                restrictions.book.want(PlatformId::Twitch, ["42"]);
                let ticket = restrictions
                    .book
                    .take_batch(PlatformId::Twitch)
                    .expect("read starts");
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
            if wait_elapsed {
                clock.set(start() + wait);
                cx.executor().advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
            }
            let due = restrictions.update(cx, |restrictions, _| {
                restrictions
                    .book
                    .take_batch(PlatformId::Twitch)
                    .map(|ticket| ticket.viewer_ids)
            });

            assert_eq!(due, expected);
        }
    }
}
