use forge_types::IntegrationId;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use forge_bus::EventBus;
use forge_components::{Density, ThemeId};
use forge_engine::{ActionCancelRegistry, ActionEngineHandle, spawn_action_engine};
use forge_events::{Event, EventSource, PlatformDataErased, TypedEvent};
use forge_platform_core::{
    BanDuration, BanEntry, BanListOutcome, BanListSource, BanListUnavailable, BanPage,
    BanPageToken, RestrictionStatusOutcome, UnbanAbility, UnbanRefusal,
};
use forge_registry::{
    RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRegistry, SubActionRunner,
};
use forge_storage::Language;
use forge_storage::MockHistoryRepo;
use forge_types::PlatformId;
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};
use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use rstest::rstest;

use super::ban_group::lists_only_what_forge_saw;
use super::row_keys::BanCursor;
use super::{
    BAN_RELIST_DEBOUNCE, BanGroup, BanRow, BannedPanel, BannedPanelEvent, GroupStatus, ListResult,
    UNBAN_RELIST_SUPPRESSION, UnbanState, list_pages,
};
use crate::chat::restrictions::{ListingTicket, ViewerRestrictions};
use crate::chat::tests::chat_states;
use crate::chat_author::AuthorKey;
use crate::chat_feed::ChatFeed;
use crate::test_support::{
    ClickArea, NullEventLogRepo, StubActions, click_outside_the_list, click_until, open_under_root,
    runtime, switch_lifecycle,
};
use crate::test_support::{install_language, message_in};
use forge_host::{BuiltinObject, BuiltinRegistry};
use forge_integration_lifecycle::LifecycleState;
use forge_integration_presence::IntegrationLifecycle;
use forge_integration_presence::unavailable_builtin;
use forge_ui_base::RepoFailure;

const UNBAN_KIND: &str = "twitch.moderation.unban_user";

pub(crate) struct FakeBans {
    asked: Mutex<Vec<Option<String>>>,
    answers: Mutex<VecDeque<BanListOutcome>>,
}

impl FakeBans {
    pub(crate) fn answering(answers: Vec<BanListOutcome>) -> Arc<Self> {
        Arc::new(Self {
            asked: Mutex::new(Vec::new()),
            answers: Mutex::new(answers.into()),
        })
    }

    pub(crate) fn asked(&self) -> Vec<Option<String>> {
        self.asked.lock().unwrap().clone()
    }

    pub(crate) fn calls(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl BanListSource for FakeBans {
    async fn list_bans(&self, after: Option<&BanPageToken>) -> BanListOutcome {
        self.asked
            .lock()
            .unwrap()
            .push(after.map(|token| token.as_str().to_owned()));
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| outcome(&["1"], None))
    }

    async fn restriction_status(&self, _viewer_ids: &[String]) -> RestrictionStatusOutcome {
        RestrictionStatusOutcome::Restricted(Vec::new())
    }
}

pub(crate) struct ModerationRunner {
    pub(crate) kind: &'static str,
    pub(crate) seen: Arc<Mutex<Vec<SubActionConfig>>>,
    pub(crate) outcome: SubActionOutcome,
}

impl StepCatalogEntry for ModerationRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        self.kind
    }
    fn summary(&self) -> &str {
        ""
    }
    fn search_text(&self) -> &str {
        ""
    }
    fn icon_name(&self) -> &str {
        ""
    }
}

#[async_trait::async_trait]
impl SubActionRunner for ModerationRunner {
    fn id(&self) -> &str {
        self.kind
    }
    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        self.seen.lock().unwrap().push(config.clone());
        (
            StepTimer::start(ctx, self.kind).finish(self.outcome.clone()),
            None,
        )
    }
}

pub(crate) fn entry(viewer_id: &str, unban: UnbanAbility) -> BanEntry {
    BanEntry {
        viewer_id: viewer_id.to_owned(),
        name: format!("viewer{viewer_id}"),
        reason: None,
        moderator: None,
        created_at: None,
        duration: BanDuration::Permanent,
        unban,
    }
}

pub(crate) fn outcome(ids: &[&str], next: Option<&str>) -> BanListOutcome {
    BanListOutcome::Page(BanPage {
        entries: ids
            .iter()
            .map(|id| entry(id, UnbanAbility::Allowed))
            .collect(),
        next: next.map(BanPageToken::new),
    })
}

fn page(ids: &[&str], next: Option<&str>) -> ListResult {
    ListResult::of(outcome(ids, next))
}

fn ids(group: &BanGroup) -> Vec<String> {
    group
        .rows
        .iter()
        .map(|row| row.entry.viewer_id.clone())
        .collect()
}

fn loaded(ids: &[&str], next: Option<&str>) -> BanGroup {
    let mut group = BanGroup::new(PlatformId::Twitch);
    group.apply(false, page(ids, next));
    group
}

pub(crate) fn engine_with(registry: SubActionRegistry) -> ActionEngineHandle {
    let mut history = MockHistoryRepo::new();
    history.expect_save_batch().returning(|_| Ok(()));
    spawn_action_engine(forge_engine::ActionEngineParts {
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        catalog: crate::test_support::stub_catalog(),
        actions: Arc::new(StubActions),
        history: Arc::new(history),
        sub_action_registry: Arc::new(registry),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: forge_engine::EngineTunables::default(),
    })
}

fn unban_engine(
    outcome: SubActionOutcome,
) -> (ActionEngineHandle, Arc<Mutex<Vec<SubActionConfig>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut registry = SubActionRegistry::new();
    registry
        .register(Box::new(ModerationRunner {
            kind: UNBAN_KIND,
            seen: Arc::clone(&seen),
            outcome,
        }))
        .expect("one unban runner");
    (engine_with(registry), seen)
}

pub(crate) fn registry_with(sources: &[(IntegrationId, Option<Arc<FakeBans>>)]) -> BuiltinRegistry {
    let registry = BuiltinRegistry::default();
    for (integration, source) in sources {
        registry.install(BuiltinObject {
            ban_list: source
                .clone()
                .map(|source| source as Arc<dyn BanListSource>),
            ..unavailable_builtin(&integration.clone())
        });
    }
    registry
}

struct Mount {
    builtins: BuiltinRegistry,
    lifecycle: Option<Entity<IntegrationLifecycle>>,
    bus: Option<Arc<EventBus>>,
    engine: Option<ActionEngineHandle>,
}

impl Mount {
    fn over(builtins: BuiltinRegistry) -> Self {
        Self {
            builtins,
            lifecycle: None,
            bus: None,
            engine: None,
        }
    }

    fn open(self, cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Entity<BannedPanel> {
        let _enter = rt.enter();
        let engine = self
            .engine
            .unwrap_or_else(|| engine_with(SubActionRegistry::new()));
        let panel = cx.new(|cx| {
            BannedPanel::new(
                self.builtins,
                self.lifecycle,
                self.bus,
                crate::test_support::platform_event_catalog(),
                rt.handle().clone(),
                engine,
                cx,
            )
        });
        settle(cx, rt);
        panel
    }

    fn open_under_root<'a>(
        self,
        cx: &'a mut TestAppContext,
        rt: &tokio::runtime::Runtime,
    ) -> (Entity<BannedPanel>, &'a mut VisualTestContext) {
        let _enter = rt.enter();
        let engine = self
            .engine
            .unwrap_or_else(|| engine_with(SubActionRegistry::new()));
        let (builtins, lifecycle, bus) = (self.builtins, self.lifecycle, self.bus);
        crate::test_support::install_presentation(cx);
        let (panel, vcx) = open_under_root(cx, |cx| {
            cx.new(|cx| {
                BannedPanel::new(
                    builtins,
                    lifecycle,
                    bus,
                    crate::test_support::platform_event_catalog(),
                    rt.handle().clone(),
                    engine,
                    cx,
                )
            })
        });
        settle(vcx, rt);
        (panel, vcx)
    }
}

pub(crate) fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
    crate::test_support::settle_runtime_work(cx, rt);
}

fn shown(cx: &mut TestAppContext, panel: &Entity<BannedPanel>) -> Vec<PlatformId> {
    panel.read_with(cx, |panel, _| {
        panel.groups.iter().map(|group| group.platform).collect()
    })
}

fn twitch_ids(cx: &mut TestAppContext, panel: &Entity<BannedPanel>) -> Vec<String> {
    panel.read_with(cx, |panel, _| {
        panel
            .groups
            .iter()
            .find(|group| group.platform == PlatformId::Twitch)
            .map(ids)
            .unwrap_or_default()
    })
}

fn twitch_row_state(
    cx: &mut TestAppContext,
    panel: &Entity<BannedPanel>,
    viewer_id: &str,
) -> Option<UnbanState> {
    panel.read_with(cx, |panel, _| {
        panel
            .groups
            .iter()
            .find(|group| group.platform == PlatformId::Twitch)
            .and_then(|group| {
                group
                    .rows
                    .iter()
                    .find(|row| row.entry.viewer_id == viewer_id)
            })
            .map(|row| row.unban.clone())
    })
}

fn ban_event(kind: &str) -> Event {
    Event::new(EventSource::Twitch, kind, serde_json::Value::Null)
}

fn unban_panel(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    entries: Vec<BanEntry>,
    result: SubActionOutcome,
) -> (Entity<BannedPanel>, Arc<Mutex<Vec<SubActionConfig>>>) {
    let (panel, seen, _twitch) = unban_panel_listing(
        cx,
        rt,
        vec![BanListOutcome::Page(BanPage {
            entries,
            next: None,
        })],
        result,
    );
    (panel, seen)
}

fn unban_panel_listing(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    answers: Vec<BanListOutcome>,
    result: SubActionOutcome,
) -> (
    Entity<BannedPanel>,
    Arc<Mutex<Vec<SubActionConfig>>>,
    Arc<FakeBans>,
) {
    let twitch = FakeBans::answering(answers);
    let (engine, seen) = {
        let _enter = rt.enter();
        unban_engine(result)
    };
    let mut mount = Mount::over(registry_with(&[(
        PlatformId::Twitch.integration_id(),
        Some(Arc::clone(&twitch)),
    )]));
    mount.engine = Some(engine);
    (mount.open(cx, rt), seen, twitch)
}

fn unban(cx: &mut TestAppContext, panel: &Entity<BannedPanel>, viewer_id: &str) {
    let viewer_id = viewer_id.to_owned();
    panel.update(cx, |panel, cx| {
        panel.unban(PlatformId::Twitch, viewer_id, cx)
    });
}

fn group_of<R>(
    cx: &mut TestAppContext,
    panel: &Entity<BannedPanel>,
    platform: PlatformId,
    read: impl FnOnce(&BanGroup) -> R,
) -> R {
    panel.read_with(cx, |panel, _| {
        read(
            panel
                .groups
                .iter()
                .find(|group| group.platform == platform)
                .expect("the platform has a group"),
        )
    })
}

fn set_visible(cx: &mut TestAppContext, panel: &Entity<BannedPanel>, visible: bool) {
    panel.update(cx, |panel, cx| panel.set_visible(visible, cx));
}

fn with_bus(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    sources: &[(IntegrationId, Option<Arc<FakeBans>>)],
) -> (Entity<BannedPanel>, Arc<EventBus>) {
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    let mut mount = Mount::over(registry_with(sources));
    mount.bus = Some(Arc::clone(&bus));
    (mount.open(cx, rt), bus)
}

fn quiet_past_debounce(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
    settle(cx, rt);
    cx.executor()
        .advance_clock(BAN_RELIST_DEBOUNCE + Duration::from_millis(1));
    settle(cx, rt);
}

fn unavailable() -> BanListOutcome {
    BanListOutcome::Unavailable(BanListUnavailable::Transport)
}

fn token(value: &str) -> Option<String> {
    Some(value.to_owned())
}

type Moment = fn(Instant, Instant) -> Instant;

type KeyedPanel<'a> = (
    Entity<BannedPanel>,
    Arc<Mutex<Vec<SubActionConfig>>>,
    Arc<FakeBans>,
    &'a mut VisualTestContext,
);

fn keyed_panel<'a>(
    cx: &'a mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    answers: Vec<BanListOutcome>,
) -> KeyedPanel<'a> {
    let twitch = FakeBans::answering(answers);
    let (engine, seen) = {
        let _enter = rt.enter();
        unban_engine(SubActionOutcome::Success)
    };
    let mut mount = Mount::over(registry_with(&[(
        PlatformId::Twitch.integration_id(),
        Some(Arc::clone(&twitch)),
    )]));
    mount.engine = Some(engine);
    let (panel, vcx) = mount.open_under_root(cx, rt);
    (panel, seen, twitch, vcx)
}

fn menu_open(vcx: &mut VisualTestContext, panel: &Entity<BannedPanel>) -> bool {
    panel.read_with(vcx, |panel, _| panel.row_menu.is_some())
}

fn at_viewer(viewer_id: &str) -> BanCursor {
    BanCursor::Viewer {
        platform: PlatformId::Twitch,
        viewer_id: viewer_id.to_owned(),
    }
}

pub(in crate::chat) fn viewer_at_cursor(
    vcx: &mut VisualTestContext,
    panel: &Entity<BannedPanel>,
) -> Option<String> {
    panel.read_with(vcx, |panel, _| match panel.row_keys.current() {
        Some(BanCursor::Viewer { viewer_id, .. }) => Some(viewer_id.clone()),
        Some(BanCursor::LoadMore(_) | BanCursor::Retry(_)) | None => None,
    })
}

fn cursor_at(vcx: &mut VisualTestContext, panel: &Entity<BannedPanel>, row: &BanCursor) -> bool {
    panel.read_with(vcx, |panel, _| panel.row_keys.is_at(row))
}

fn row_selector(viewer_id: &str) -> String {
    format!("chat-banned-row-{:?}-{viewer_id}", PlatformId::Twitch)
}

fn numbered_ids(count: usize) -> Vec<String> {
    (0..count).map(|index| index.to_string()).collect()
}

fn long_list(next: Option<&str>) -> BanListOutcome {
    let ids = numbered_ids(LONG_LIST);
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    outcome(&ids, next)
}

fn painted(vcx: &mut VisualTestContext, viewer_id: &str) -> bool {
    let selector = row_selector(viewer_id);
    vcx.debug_bounds(selector.leak()).is_some()
}

fn press_times(vcx: &mut VisualTestContext, key: &str, times: usize) {
    for _ in 0..times {
        vcx.simulate_keystrokes(key);
    }
}

const LONG_LIST: usize = 500;
const STEPS_PAST_THE_FOLD: usize = 200;

struct FixedClock(time::OffsetDateTime);

impl forge_types::WallClock for FixedClock {
    fn now(&self) -> time::OffsetDateTime {
        self.0
    }
}

struct Ticketed {
    panel: Entity<BannedPanel>,
    restrictions: Entity<ViewerRestrictions>,
    listed: Rc<RefCell<Vec<ListingTicket>>>,
    _events: gpui::Subscription,
}

impl Ticketed {
    fn open_unsettled(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        twitch: &Arc<FakeBans>,
    ) -> Self {
        let _enter = rt.enter();
        let feed = cx.new(|_| ChatFeed::default());
        let clock: Arc<dyn forge_types::WallClock> = Arc::new(FixedClock(
            time::OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid instant"),
        ));
        let restrictions =
            cx.new(|cx| ViewerRestrictions::new(feed, rt.handle().clone(), clock, cx));
        let builtins = registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(twitch)),
        )]);
        let model = restrictions.clone();
        let panel = cx.new(|cx| {
            BannedPanel::new(
                builtins,
                None,
                None,
                crate::test_support::platform_event_catalog(),
                rt.handle().clone(),
                engine_with(SubActionRegistry::new()),
                cx,
            )
            .with_restrictions(model, cx)
        });
        let listed = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&listed);
        let target = restrictions.clone();
        let events = cx.update(|cx| {
            cx.subscribe(&panel, move |_, event: &BannedPanelEvent, cx| {
                if let BannedPanelEvent::Listed {
                    platform,
                    since,
                    restricted,
                    complete,
                } = event
                {
                    seen.borrow_mut().push(*since);
                    target.update(cx, |restrictions, cx| {
                        restrictions.apply_listing(*platform, *since, restricted, *complete, cx);
                    });
                }
            })
        });
        Self {
            panel,
            restrictions,
            listed,
            _events: events,
        }
    }

    fn tickets(&self) -> Vec<ListingTicket> {
        self.listed.borrow().clone()
    }

    fn banned(&self, cx: &mut TestAppContext, viewer_id: &str) -> bool {
        let key = AuthorKey::by_viewer_id(PlatformId::Twitch, viewer_id);
        self.restrictions
            .read_with(cx, |restrictions, _| restrictions.badge_of(&key).is_some())
    }
}

mod group {
    use super::*;

    #[test]
    fn first_page_replaces_rows_marking_group_loaded() {
        let mut group = loaded(&["1", "2"], Some("p2"));

        group.apply(false, page(&["3"], None));

        assert_eq!(ids(&group), ["3"]);
        assert_eq!(group.status, GroupStatus::Loaded);
        assert_eq!(group.next, None);
    }

    #[test]
    fn load_more_appends_only_unlisted_viewers() {
        let mut group = loaded(&["1", "2"], Some("p2"));

        group.apply(true, page(&["2", "3", "1", "4"], Some("p3")));

        assert_eq!(ids(&group), ["1", "2", "3", "4"]);
        assert_eq!(group.next, Some(BanPageToken::new("p3")));
    }

    #[test]
    fn relist_keeps_unban_state_by_viewer_id() {
        let mut group = loaded(&["1", "2", "3"], None);
        group.rows[0].unban = UnbanState::Running;
        group.rows[1].unban = UnbanState::Failed("rate limited".to_owned());

        group.apply(false, page(&["4", "2", "1"], None));

        let states: Vec<(String, UnbanState)> = group
            .rows
            .iter()
            .map(|row| (row.entry.viewer_id.clone(), row.unban.clone()))
            .collect();
        assert_eq!(
            states,
            [
                ("4".to_owned(), UnbanState::Idle),
                (
                    "2".to_owned(),
                    UnbanState::Failed("rate limited".to_owned())
                ),
                ("1".to_owned(), UnbanState::Running),
            ]
        );
    }

    #[test]
    fn failed_load_more_keeps_rows_with_next_page_reporting_under_button() {
        let mut group = loaded(&["1"], Some("p2"));
        group.loading_more = true;

        group.apply(true, ListResult::Unavailable(BanListUnavailable::Transport));

        assert_eq!(ids(&group), ["1"]);
        assert_eq!(group.next, Some(BanPageToken::new("p2")));
        assert_eq!(group.status, GroupStatus::Loaded);
        assert_eq!(group.more_failed, Some(BanListUnavailable::Transport));
        assert!(!group.loading_more);
    }

    #[test]
    fn successful_load_more_clears_previous_error() {
        let mut group = loaded(&["1"], Some("p2"));
        group.apply(
            true,
            ListResult::Unavailable(BanListUnavailable::MissingScope),
        );

        group.apply(true, page(&["2"], None));

        assert_eq!(group.more_failed, None);
        assert_eq!(ids(&group), ["1", "2"]);
    }

    #[test]
    fn unavailable_first_page_drops_rows_with_next_page() {
        let mut group = loaded(&["1"], Some("p2"));

        group.apply(
            false,
            ListResult::Unavailable(BanListUnavailable::MissingScope),
        );

        assert!(group.rows.is_empty());
        assert_eq!(group.next, None);
        assert_eq!(
            group.status,
            GroupStatus::Unavailable(BanListUnavailable::MissingScope)
        );
    }

    #[rstest]
    #[case::allowed_idle(PlatformId::Twitch, "1", UnbanAbility::Allowed, UnbanState::Idle, true)]
    #[case::allowed_failed(PlatformId::Twitch, "1", UnbanAbility::Allowed, UnbanState::Failed("x".to_owned()), true)]
    #[case::running(
        PlatformId::Twitch,
        "1",
        UnbanAbility::Allowed,
        UnbanState::Running,
        false
    )]
    #[case::refused(
        PlatformId::Twitch,
        "1",
        UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge),
        UnbanState::Idle,
        false
    )]
    #[case::blank_viewer_id(PlatformId::Twitch, "", UnbanAbility::Allowed, UnbanState::Idle, false)]
    #[case::youtube_channel_id(
        PlatformId::YouTube,
        "UCabc",
        UnbanAbility::Allowed,
        UnbanState::Idle,
        true
    )]
    #[case::kick_numeric_id(
        PlatformId::Kick,
        "4242",
        UnbanAbility::Allowed,
        UnbanState::Idle,
        true
    )]
    #[case::kick_username(
        PlatformId::Kick,
        "kick_user",
        UnbanAbility::Allowed,
        UnbanState::Idle,
        false
    )]
    fn can_unban_only_allowed_idle_or_failed_row_with_viewer_id(
        #[case] platform: PlatformId,
        #[case] viewer_id: &str,
        #[case] ability: UnbanAbility,
        #[case] state: UnbanState,
        #[case] expected: bool,
    ) {
        let mut row = BanRow::listed(entry(viewer_id, ability));
        row.unban = state;

        assert_eq!(row.can_unban(platform), expected);
    }

    #[rstest]
    #[case::successful_load_more_adds_page(&[(true, true)], 2)]
    #[case::failed_load_more_keeps_depth(&[(true, true), (true, false)], 2)]
    #[case::relisted_first_page_keeps_depth(&[(true, true), (false, true)], 2)]
    #[case::failed_first_page_resets_depth(&[(true, true), (false, false)], 1)]
    fn relist_depth_counts_successful_load_mores(
        #[case] applies: &[(bool, bool)],
        #[case] depth: usize,
    ) {
        let mut group = loaded(&["1"], Some("p2"));

        for (more, succeeded) in applies {
            let result = if *succeeded {
                page(&["2"], Some("p3"))
            } else {
                ListResult::Unavailable(BanListUnavailable::Transport)
            };
            group.apply(*more, result);
        }

        assert_eq!(group.pages, depth);
    }

    #[rstest]
    #[case::window_start((|start, _| start) as Moment, vec!["2"], true)]
    #[case::just_before_end((|_, until| until - Duration::from_millis(1)) as Moment, vec!["2"], true)]
    #[case::at_end((|_, until| until) as Moment, vec!["1", "2"], false)]
    #[case::after_end((|_, until| until + Duration::from_secs(1)) as Moment, vec!["1", "2"], false)]
    fn recent_unban_hides_viewer_until_suppression_window_ends(
        #[case] moment: Moment,
        #[case] expected: Vec<&str>,
        #[case] still_suppressed: bool,
    ) {
        let start = Instant::now();
        let until = start + UNBAN_RELIST_SUPPRESSION;
        let now = moment(start, until);
        let mut group = BanGroup::new(PlatformId::Kick);
        group.recently_unbanned = vec![("1".to_owned(), until)];

        let shown = match group.without_recent_unbans(page(&["1", "2"], None), now) {
            ListResult::Page { rows, .. } => rows
                .into_iter()
                .map(|row| row.entry.viewer_id)
                .collect::<Vec<_>>(),
            ListResult::Unavailable(_) => Vec::new(),
        };

        assert_eq!(
            (shown, !group.recently_unbanned.is_empty()),
            (
                expected.into_iter().map(str::to_owned).collect(),
                still_suppressed
            )
        );
    }
}

mod list_pages {
    use super::*;

    #[rstest]
    #[case::three_pages(
        vec![outcome(&["1", "2"], Some("a")), outcome(&["2", "3"], Some("b")), outcome(&["4"], Some("c"))],
        3,
        vec![None, token("a"), token("b")],
        Some((vec!["1", "2", "3", "4"], Some("c")))
    )]
    #[case::list_ends_early(
        vec![outcome(&["1"], Some("a")), outcome(&["2"], None)],
        3,
        vec![None, token("a")],
        Some((vec!["1", "2"], None))
    )]
    #[case::second_page_fails(
        vec![outcome(&["1"], Some("a")), unavailable()],
        3,
        vec![None, token("a")],
        Some((vec!["1"], Some("a")))
    )]
    #[case::third_page_fails(
        vec![outcome(&["1"], Some("a")), outcome(&["2"], Some("b")), unavailable()],
        3,
        vec![None, token("a"), token("b")],
        Some((vec!["1", "2"], Some("b")))
    )]
    #[case::depth_one(
        vec![outcome(&["1"], Some("a")), outcome(&["2"], Some("b"))],
        1,
        vec![None],
        Some((vec!["1"], Some("a")))
    )]
    #[case::first_page_fails(vec![unavailable(), outcome(&["2"], None)], 3, vec![None], None)]
    fn relist_walks_loaded_depth_keeping_pages_before_failure(
        #[case] answers: Vec<BanListOutcome>,
        #[case] depth: usize,
        #[case] asked: Vec<Option<String>>,
        #[case] expected: Option<(Vec<&str>, Option<&str>)>,
    ) {
        let source = FakeBans::answering(answers);

        let result = runtime().block_on(list_pages(source.as_ref(), None, depth));

        let listed = match result {
            ListResult::Page { rows, next } => Some((
                rows.into_iter()
                    .map(|row| row.entry.viewer_id)
                    .collect::<Vec<_>>(),
                next,
            )),
            ListResult::Unavailable(_) => None,
        };
        assert_eq!(
            (source.asked(), listed),
            (
                asked,
                expected.map(|(ids, next)| (
                    ids.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                    next.map(BanPageToken::new)
                ))
            )
        );
    }

    #[test]
    fn load_more_reads_one_page_from_its_token() {
        let source = FakeBans::answering(vec![outcome(&["5"], Some("c")), outcome(&["6"], None)]);

        let result =
            runtime().block_on(list_pages(source.as_ref(), Some(BanPageToken::new("b")), 1));

        assert_eq!(source.asked(), [Some("b".to_owned())]);
        assert!(matches!(
            result,
            ListResult::Page { next: Some(ref next), .. } if *next == BanPageToken::new("c")
        ));
    }
}

mod panel {
    use super::*;

    #[gpui::test]
    fn only_running_platforms_with_ban_list_get_group(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(Vec::new());
        let youtube = FakeBans::answering(Vec::new());
        let lifecycle = cx.new(|_| {
            IntegrationLifecycle::new(chat_states(&[
                (PlatformId::Twitch.integration_id(), LifecycleState::Running),
                (
                    PlatformId::YouTube.integration_id(),
                    LifecycleState::Failed(crate::test_support::start_failure("quota")),
                ),
                (PlatformId::Kick.integration_id(), LifecycleState::Running),
            ]))
        });
        let mut mount = Mount::over(registry_with(&[
            (
                PlatformId::Twitch.integration_id(),
                Some(Arc::clone(&twitch)),
            ),
            (
                PlatformId::YouTube.integration_id(),
                Some(Arc::clone(&youtube)),
            ),
            (PlatformId::Kick.integration_id(), None),
        ]));
        mount.lifecycle = Some(lifecycle);

        let panel = mount.open(cx, &rt);

        assert_eq!(shown(cx, &panel), [PlatformId::Twitch]);
        assert_eq!(twitch.asked(), [None]);
        assert_eq!(youtube.calls(), 0);
    }

    #[gpui::test]
    fn groups_follow_platform_order_whatever_install_order(cx: &mut TestAppContext) {
        let rt = runtime();
        let sources = [
            (
                PlatformId::Kick.integration_id(),
                Some(FakeBans::answering(Vec::new())),
            ),
            (
                PlatformId::Twitch.integration_id(),
                Some(FakeBans::answering(Vec::new())),
            ),
            (
                PlatformId::YouTube.integration_id(),
                Some(FakeBans::answering(Vec::new())),
            ),
        ];

        let panel = Mount::over(registry_with(&sources)).open(cx, &rt);

        assert_eq!(
            shown(cx, &panel),
            [PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick]
        );
    }

    #[gpui::test]
    fn first_page_listed_without_token_shows_loaded(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![outcome(&["7", "8"], Some("p2"))]);

        let panel = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]))
        .open(cx, &rt);

        assert_eq!(twitch.asked(), [None]);
        assert_eq!(twitch_ids(cx, &panel), ["7", "8"]);
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.groups[0].status.clone()),
            GroupStatus::Loaded
        );
    }

    #[gpui::test]
    fn load_more_asks_for_next_token(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![
            outcome(&["1", "2"], Some("p2")),
            outcome(&["2", "3"], None),
        ]);
        let panel = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]))
        .open(cx, &rt);

        panel.update(cx, |panel, cx| panel.load_more(PlatformId::Twitch, cx));
        settle(cx, &rt);

        assert_eq!(twitch.asked(), [None, Some("p2".to_owned())]);
    }

    #[gpui::test]
    fn load_more_on_last_page_asks_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let last = FakeBans::answering(vec![outcome(&["1"], None)]);
        let panel = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&last)),
        )]))
        .open(cx, &rt);

        panel.update(cx, |panel, cx| panel.load_more(PlatformId::Twitch, cx));
        settle(cx, &rt);

        assert_eq!(last.calls(), 1);
    }

    #[gpui::test]
    fn load_more_while_one_is_in_flight_asks_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let paged = FakeBans::answering(vec![outcome(&["1"], Some("p2"))]);
        let panel = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&paged)),
        )]))
        .open(cx, &rt);

        panel.update(cx, |panel, cx| {
            panel.load_more(PlatformId::Twitch, cx);
            panel.load_more(PlatformId::Twitch, cx);
        });
        settle(cx, &rt);

        assert_eq!(paged.calls(), 2);
    }

    #[gpui::test]
    fn superseded_result_is_dropped(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![outcome(&["1"], None)]);
        let panel = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]))
        .open(cx, &rt);
        let current = panel.read_with(cx, |panel, _| panel.groups[0].request_id);

        panel.update(cx, |panel, cx| {
            panel.apply_listed(
                PlatformId::Twitch,
                current - 1,
                false,
                page(&["9"], None),
                cx,
            );
        });
        assert_eq!(twitch_ids(cx, &panel), ["1"]);

        panel.update(cx, |panel, cx| {
            panel.apply_listed(PlatformId::Twitch, current, false, page(&["9"], None), cx);
        });
        assert_eq!(twitch_ids(cx, &panel), ["9"]);
    }

    #[gpui::test]
    fn retry_after_unavailable_list_loads_group(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![
            BanListOutcome::Unavailable(BanListUnavailable::Transport),
            outcome(&["5"], None),
        ]);
        let panel = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]))
        .open(cx, &rt);
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.groups[0].status.clone()),
            GroupStatus::Unavailable(BanListUnavailable::Transport)
        );

        panel.update(cx, |panel, cx| panel.retry(PlatformId::Twitch, cx));
        settle(cx, &rt);

        assert_eq!(twitch.asked(), [None, None]);
        assert_eq!(twitch_ids(cx, &panel), ["5"]);
    }
}

mod relist {
    use super::*;

    #[gpui::test]
    fn burst_of_ban_events_relists_once_after_debounce(cx: &mut TestAppContext) {
        let rt = runtime();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let twitch = FakeBans::answering(Vec::new());
        let mut mount = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]));
        mount.bus = Some(Arc::clone(&bus));
        let _panel = mount.open(cx, &rt);
        let half = BAN_RELIST_DEBOUNCE / 2;

        bus.publish(ban_event("twitch.channel.ban"));
        settle(cx, &rt);
        cx.executor().advance_clock(half);
        settle(cx, &rt);
        bus.publish(ban_event("twitch.channel.unban"));
        settle(cx, &rt);
        cx.executor().advance_clock(half);
        settle(cx, &rt);
        assert_eq!(twitch.calls(), 1);

        cx.executor().advance_clock(half + Duration::from_millis(1));
        settle(cx, &rt);
        assert_eq!(twitch.calls(), 2);

        cx.executor().advance_clock(BAN_RELIST_DEBOUNCE * 4);
        settle(cx, &rt);
        assert_eq!(twitch.calls(), 2);
    }

    #[gpui::test]
    fn non_ban_events_never_relist_twitch(cx: &mut TestAppContext) {
        let rt = runtime();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let twitch = FakeBans::answering(Vec::new());
        let mut mount = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]));
        mount.bus = Some(Arc::clone(&bus));
        let _panel = mount.open(cx, &rt);

        bus.publish(ban_event("twitch.chat.message"));
        bus.publish(Event::new(
            EventSource::Kick,
            "kick.moderation.banned",
            serde_json::Value::Null,
        ));
        settle(cx, &rt);
        cx.executor().advance_clock(BAN_RELIST_DEBOUNCE * 2);
        settle(cx, &rt);

        assert_eq!(twitch.calls(), 1);
    }

    #[gpui::test]
    fn erasure_drops_only_that_platforms_listed_bans(cx: &mut TestAppContext) {
        let rt = runtime();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let twitch = FakeBans::answering(vec![
            outcome(&["1", "2"], Some("p2")),
            outcome(&["3"], None),
        ]);
        let kick = FakeBans::answering(Vec::new());
        let mut mount = Mount::over(registry_with(&[
            (
                PlatformId::Twitch.integration_id(),
                Some(Arc::clone(&twitch)),
            ),
            (PlatformId::Kick.integration_id(), Some(Arc::clone(&kick))),
        ]));
        mount.bus = Some(Arc::clone(&bus));
        let panel = mount.open(cx, &rt);

        bus.publish(
            PlatformDataErased {
                platform_id: PlatformId::Twitch,
            }
            .into_event(EventSource::Core, None),
        );
        settle(cx, &rt);

        assert_eq!(
            (
                twitch_ids(cx, &panel),
                twitch.asked().last().cloned(),
                kick.calls()
            ),
            (vec!["3".to_owned()], Some(None), 1)
        );
    }

    #[gpui::test]
    fn platform_restart_reloads_ban_list(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![outcome(&["1"], None), outcome(&["2"], None)]);
        let lifecycle = cx.new(|_| {
            IntegrationLifecycle::new(chat_states(&[(
                PlatformId::Twitch.integration_id(),
                LifecycleState::Running,
            )]))
        });
        let mut mount = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]));
        mount.lifecycle = Some(lifecycle.clone());
        let panel = mount.open(cx, &rt);

        switch_lifecycle(
            cx,
            &lifecycle,
            chat_states(&[(
                PlatformId::Twitch.integration_id(),
                LifecycleState::Starting,
            )]),
        );
        settle(cx, &rt);
        assert!(shown(cx, &panel).is_empty());

        switch_lifecycle(
            cx,
            &lifecycle,
            chat_states(&[(PlatformId::Twitch.integration_id(), LifecycleState::Running)]),
        );
        settle(cx, &rt);

        assert_eq!(twitch.calls(), 2);
        assert_eq!(twitch_ids(cx, &panel), ["2"]);
    }

    #[gpui::test]
    fn other_platform_lifecycle_change_does_not_refetch(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(Vec::new());
        let lifecycle = cx.new(|_| {
            IntegrationLifecycle::new(chat_states(&[
                (PlatformId::Twitch.integration_id(), LifecycleState::Running),
                (PlatformId::Kick.integration_id(), LifecycleState::Starting),
            ]))
        });
        let mut mount = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]));
        mount.lifecycle = Some(lifecycle.clone());
        let _panel = mount.open(cx, &rt);

        switch_lifecycle(
            cx,
            &lifecycle,
            chat_states(&[
                (PlatformId::Twitch.integration_id(), LifecycleState::Running),
                (PlatformId::Kick.integration_id(), LifecycleState::Running),
            ]),
        );
        settle(cx, &rt);

        assert_eq!(twitch.calls(), 1);
    }

    #[gpui::test]
    fn relist_after_load_more_keeps_every_loaded_page(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![
            outcome(&["1", "2"], Some("p2")),
            outcome(&["3"], Some("p3")),
            outcome(&["1", "2"], Some("p2")),
            outcome(&["3", "4"], Some("p3")),
        ]);
        let (panel, bus) = with_bus(
            cx,
            &rt,
            &[(
                PlatformId::Twitch.integration_id(),
                Some(Arc::clone(&twitch)),
            )],
        );
        panel.update(cx, |panel, cx| panel.load_more(PlatformId::Twitch, cx));
        settle(cx, &rt);

        bus.publish(ban_event("twitch.channel.ban"));
        quiet_past_debounce(cx, &rt);

        let p2 = Some("p2".to_owned());
        assert_eq!(twitch.asked(), [None, p2.clone(), None, p2]);
        assert_eq!(twitch_ids(cx, &panel), ["1", "2", "3", "4"]);
        assert_eq!(
            group_of(cx, &panel, PlatformId::Twitch, |group| group.next.clone()),
            Some(BanPageToken::new("p3"))
        );
    }
}

mod unban {
    use super::*;

    #[gpui::test]
    fn runs_twitch_unban_step_removing_row(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, seen) = unban_panel(
            cx,
            &rt,
            vec![
                entry("1001", UnbanAbility::Allowed),
                entry("1002", UnbanAbility::Allowed),
            ],
            SubActionOutcome::Success,
        );

        unban(cx, &panel, "1001");
        settle(cx, &rt);

        assert_eq!(
            *seen.lock().unwrap(),
            [SubActionConfig::from([(
                "target_user_id".to_owned(),
                Variant::String("1001".to_owned())
            )])]
        );
        assert_eq!(twitch_ids(cx, &panel), ["1002"]);
    }

    #[gpui::test]
    fn failure_keeps_row_marking_only_it_failed(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen) = unban_panel(
            cx,
            &rt,
            vec![
                entry("1001", UnbanAbility::Allowed),
                entry("1002", UnbanAbility::Allowed),
            ],
            SubActionOutcome::Failed(forge_types::VerbatimText::new("missing scope").into()),
        );

        unban(cx, &panel, "1001");
        settle(cx, &rt);

        assert_eq!(twitch_ids(cx, &panel), ["1001", "1002"]);
        assert_eq!(
            twitch_row_state(cx, &panel, "1001"),
            Some(UnbanState::Failed("missing scope".to_owned()))
        );
        assert_eq!(twitch_row_state(cx, &panel, "1002"), Some(UnbanState::Idle));
    }

    #[gpui::test]
    fn second_click_while_running_dispatches_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, seen) = unban_panel(
            cx,
            &rt,
            vec![entry("1001", UnbanAbility::Allowed)],
            SubActionOutcome::Failed(forge_types::VerbatimText::new("busy").into()),
        );

        unban(cx, &panel, "1001");
        assert_eq!(
            twitch_row_state(cx, &panel, "1001"),
            Some(UnbanState::Running)
        );
        unban(cx, &panel, "1001");
        settle(cx, &rt);

        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[gpui::test]
    fn ban_placed_outside_forge_is_never_unbanned(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, seen) = unban_panel(
            cx,
            &rt,
            vec![entry(
                "1001",
                UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge),
            )],
            SubActionOutcome::Success,
        );

        unban(cx, &panel, "1001");
        settle(cx, &rt);

        assert!(seen.lock().unwrap().is_empty());
        assert_eq!(twitch_row_state(cx, &panel, "1001"), Some(UnbanState::Idle));
    }

    #[gpui::test]
    fn unbanned_viewer_stays_off_lists_inside_suppression_window(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch) = unban_panel_listing(
            cx,
            &rt,
            vec![
                outcome(&["1001", "1002"], Some("p2")),
                outcome(&["1001", "1002"], Some("p2")),
                outcome(&["1001", "1003"], None),
            ],
            SubActionOutcome::Success,
        );
        unban(cx, &panel, "1001");
        settle(cx, &rt);
        cx.executor()
            .advance_clock(UNBAN_RELIST_SUPPRESSION - Duration::from_millis(1));

        panel.update(cx, |panel, cx| panel.retry(PlatformId::Twitch, cx));
        settle(cx, &rt);
        panel.update(cx, |panel, cx| panel.load_more(PlatformId::Twitch, cx));
        settle(cx, &rt);

        assert_eq!(twitch_ids(cx, &panel), ["1002", "1003"]);
    }

    #[gpui::test]
    fn unbanned_viewer_listed_after_suppression_window_is_shown(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch) = unban_panel_listing(
            cx,
            &rt,
            vec![
                outcome(&["1001", "1002"], None),
                outcome(&["1001", "1002"], None),
            ],
            SubActionOutcome::Success,
        );
        unban(cx, &panel, "1001");
        settle(cx, &rt);
        cx.executor().advance_clock(UNBAN_RELIST_SUPPRESSION);

        panel.update(cx, |panel, cx| panel.retry(PlatformId::Twitch, cx));
        settle(cx, &rt);

        assert_eq!(twitch_ids(cx, &panel), ["1001", "1002"]);
    }

    #[gpui::test]
    fn cancelled_unban_reported_in_ui_language(cx: &mut TestAppContext) {
        install_language(Language::Uk);
        let rt = runtime();
        let (panel, seen) = unban_panel(
            cx,
            &rt,
            vec![entry("1001", UnbanAbility::Allowed)],
            SubActionOutcome::Success,
        );

        let cancelled = message_in(Language::Uk, "chat_dispatch_cancelled");
        assert_ne!(cancelled, "chat_dispatch_cancelled");

        unban(cx, &panel, "1001");
        drop(rt);
        cx.run_until_parked();

        assert!(seen.lock().unwrap().is_empty());
        assert_eq!(
            twitch_row_state(cx, &panel, "1001"),
            Some(UnbanState::Failed(cancelled))
        );
    }
}

mod notes {
    use super::*;

    #[rstest]
    #[case::twitch(PlatformId::Twitch, false)]
    #[case::youtube(PlatformId::YouTube, true)]
    #[case::kick(PlatformId::Kick, true)]
    fn shown_only_for_lists_limited_to_what_forge_saw(
        #[case] platform: PlatformId,
        #[case] seen_by_forge: bool,
    ) {
        let mut cx = TestAppContext::single();
        let palette = ThemeId::ForgeDefault.palette();
        crate::test_support::install_presentation(&mut cx);

        let notes = cx.update(|cx| {
            BannedPanel::render_group_notes(platform, 0, &palette, Density::Cozy, cx).is_some()
        });

        assert_eq!(
            (lists_only_what_forge_saw(platform), notes),
            (seen_by_forge, seen_by_forge)
        );
    }

    #[gpui::test]
    fn full_page_of_complete_list_adds_no_cap_note(cx: &mut TestAppContext) {
        let palette = ThemeId::ForgeDefault.palette();
        crate::test_support::install_presentation(cx);

        let notes_absent = cx.update(|cx| {
            BannedPanel::render_group_notes(
                PlatformId::Twitch,
                forge_storage::BAN_LEDGER_LIST_CAP,
                &palette,
                Density::Cozy,
                cx,
            )
            .is_none()
        });

        assert!(notes_absent);
    }
}

mod visibility {
    use super::*;

    #[gpui::test]
    fn hidden_ban_event_fetches_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(Vec::new());
        let (panel, bus) = with_bus(
            cx,
            &rt,
            &[(
                PlatformId::Twitch.integration_id(),
                Some(Arc::clone(&twitch)),
            )],
        );

        set_visible(cx, &panel, false);
        bus.publish(ban_event("twitch.channel.ban"));
        quiet_past_debounce(cx, &rt);

        assert_eq!(twitch.calls(), 1);
    }

    #[gpui::test]
    fn hidden_ban_event_for_stopped_platform_adds_no_group(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(Vec::new());
        let bus = crate::test_support::quiet_bus(&rt);
        let lifecycle = cx.new(|_| {
            IntegrationLifecycle::new(chat_states(&[(
                PlatformId::Twitch.integration_id(),
                LifecycleState::Disabled,
            )]))
        });
        let mut mount = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]));
        mount.lifecycle = Some(lifecycle);
        mount.bus = Some(Arc::clone(&bus));
        let panel = mount.open(cx, &rt);

        set_visible(cx, &panel, false);
        bus.publish(ban_event("twitch.channel.ban"));
        quiet_past_debounce(cx, &rt);

        assert_eq!(shown(cx, &panel), Vec::<PlatformId>::new());
    }

    #[gpui::test]
    fn each_show_relists_every_group(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![
            outcome(&["1"], None),
            outcome(&["2"], None),
            outcome(&["3"], None),
        ]);
        let kick = FakeBans::answering(Vec::new());
        let (panel, _bus) = with_bus(
            cx,
            &rt,
            &[
                (
                    PlatformId::Twitch.integration_id(),
                    Some(Arc::clone(&twitch)),
                ),
                (PlatformId::Kick.integration_id(), Some(Arc::clone(&kick))),
            ],
        );

        for _ in 0..2 {
            set_visible(cx, &panel, false);
            set_visible(cx, &panel, true);
            settle(cx, &rt);
        }

        assert_eq!((twitch.calls(), kick.calls()), (3, 3));
        assert_eq!(twitch_ids(cx, &panel), ["3"]);
    }

    #[gpui::test]
    fn debounced_relist_due_after_hiding_fetches_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(Vec::new());
        let (panel, bus) = with_bus(
            cx,
            &rt,
            &[(
                PlatformId::Twitch.integration_id(),
                Some(Arc::clone(&twitch)),
            )],
        );

        bus.publish(ban_event("twitch.channel.ban"));
        settle(cx, &rt);
        set_visible(cx, &panel, false);
        quiet_past_debounce(cx, &rt);

        assert_eq!(twitch.calls(), 1);
    }

    #[gpui::test]
    fn restart_while_hidden_listed_only_once_shown(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![outcome(&["1"], None), outcome(&["2"], None)]);
        let lifecycle = cx.new(|_| {
            IntegrationLifecycle::new(chat_states(&[(
                PlatformId::Twitch.integration_id(),
                LifecycleState::Running,
            )]))
        });
        let mut mount = Mount::over(registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(&twitch)),
        )]));
        mount.lifecycle = Some(lifecycle.clone());
        let panel = mount.open(cx, &rt);
        set_visible(cx, &panel, false);

        for state in [LifecycleState::Starting, LifecycleState::Running] {
            switch_lifecycle(
                cx,
                &lifecycle,
                chat_states(&[(PlatformId::Twitch.integration_id(), state)]),
            );
            settle(cx, &rt);
        }
        assert_eq!(twitch.calls(), 1);

        set_visible(cx, &panel, true);
        settle(cx, &rt);

        assert_eq!(twitch.calls(), 2);
        assert_eq!(twitch_ids(cx, &panel), ["2"]);
    }
}

mod keyboard {
    use super::*;

    #[gpui::test]
    fn unbans_cursor_viewer_after_click_outside(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, seen, _twitch, vcx) =
            keyed_panel(cx, &rt, vec![outcome(&["1001", "1002"], None)]);

        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down down enter");
        assert!(menu_open(vcx, &panel));
        vcx.simulate_keystrokes("down enter");
        settle(vcx, &rt);

        assert_eq!(
            *seen.lock().unwrap(),
            [SubActionConfig::from([(
                "target_user_id".to_owned(),
                Variant::String("1002".to_owned())
            )])]
        );
        assert_eq!(twitch_ids(vcx, &panel), ["1001"]);
        assert!(!menu_open(vcx, &panel));
    }

    #[gpui::test]
    fn menu_key_opens_same_menu_as_enter(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![outcome(&["1001"], None)]);

        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down shift-f10");

        assert!(menu_open(vcx, &panel));
    }

    #[gpui::test]
    fn enter_on_opened_row_menu_unbans_nobody(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![outcome(&["1001"], None)]);

        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down enter enter");
        settle(vcx, &rt);

        assert!(seen.lock().unwrap().is_empty());
        assert!(menu_open(vcx, &panel));
    }

    #[gpui::test]
    fn escape_closes_row_menu_returning_arrows_to_list(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![outcome(&["1", "2"], None)]);

        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down enter");
        crate::test_support::settle_focus(vcx);
        assert!(menu_open(vcx, &panel));
        vcx.simulate_keystrokes("escape");
        crate::test_support::settle_focus(vcx);
        assert!(!menu_open(vcx, &panel));

        vcx.simulate_keystrokes("down");

        assert!(cursor_at(vcx, &panel, &at_viewer("2")));
    }

    #[gpui::test]
    fn refused_viewer_row_menu_offers_nothing_to_confirm(cx: &mut TestAppContext) {
        let rt = runtime();
        let refused = BanListOutcome::Page(BanPage {
            entries: vec![entry(
                "1001",
                UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge),
            )],
            next: None,
        });
        let (panel, seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![refused]);

        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down enter down enter");
        settle(vcx, &rt);

        assert!(seen.lock().unwrap().is_empty());
        assert!(menu_open(vcx, &panel));
    }

    #[gpui::test]
    fn reaches_load_more_past_last_row(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, twitch, vcx) = keyed_panel(
            cx,
            &rt,
            vec![outcome(&["1"], Some("p2")), outcome(&["2"], None)],
        );

        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down down enter");
        settle(vcx, &rt);

        assert_eq!(twitch.asked(), [None, Some("p2".to_owned())]);
        assert_eq!(twitch_ids(vcx, &panel), ["1", "2"]);
    }

    #[gpui::test]
    fn retries_unavailable_group(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, twitch, vcx) =
            keyed_panel(cx, &rt, vec![unavailable(), outcome(&["5"], None)]);

        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down enter");
        settle(vcx, &rt);

        assert_eq!(twitch.calls(), 2);
        assert_eq!(twitch_ids(vcx, &panel), ["5"]);
    }

    #[gpui::test]
    fn row_click_moves_cursor_there(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch, vcx) =
            keyed_panel(cx, &rt, vec![outcome(&["1", "2", "3"], None)]);
        let middle = at_viewer("2");

        let hit = click_until(
            vcx,
            &ClickArea {
                x: 40.0..41.0,
                y: 40.0..400.0,
                step_x: 1.0,
                step_y: 4.0,
            },
            |vcx| cursor_at(vcx, &panel, &middle),
        );

        assert!(hit);
        vcx.simulate_keystrokes("down");
        assert!(cursor_at(vcx, &panel, &at_viewer("3")));
    }

    #[gpui::test]
    fn row_menu_closes_when_relist_drops_viewer(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![outcome(&["1"], None)]);
        click_outside_the_list(vcx);
        vcx.simulate_keystrokes("down enter");
        crate::test_support::settle_focus(vcx);

        let current = panel.read_with(vcx, |panel, _| panel.groups[0].request_id);
        panel.update(vcx, |panel, cx| {
            panel.apply_listed(PlatformId::Twitch, current, false, page(&["2"], None), cx);
        });
        crate::test_support::settle_focus(vcx);

        assert!(!menu_open(vcx, &panel));
    }
}

mod long_list {
    use super::*;

    #[gpui::test]
    fn paints_only_rows_in_view(cx: &mut TestAppContext) {
        let rt = runtime();
        let (_panel, _seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![long_list(None)]);

        assert!(painted(vcx, "0"));
        assert!(!painted(vcx, "499"));
    }

    #[gpui::test]
    fn stepping_past_fold_scrolls_cursor_row_into_view(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![long_list(None)]);
        click_outside_the_list(vcx);

        press_times(vcx, "down", STEPS_PAST_THE_FOLD);
        vcx.run_until_parked();

        let target = (STEPS_PAST_THE_FOLD - 1).to_string();
        assert!(cursor_at(vcx, &panel, &at_viewer(&target)));
        assert!(painted(vcx, &target));
        assert!(!painted(vcx, "0"));
        let window_height = vcx.update(|window, _| window.viewport_size().height);
        let selector = row_selector(&target);
        let row = vcx
            .debug_bounds(selector.leak())
            .expect("the cursor row paints");
        assert!(row.bottom() <= window_height);
    }

    #[gpui::test]
    fn enter_on_scrolled_away_cursor_row_brings_it_back_with_menu(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![long_list(None)]);
        click_outside_the_list(vcx);
        press_times(vcx, "down", STEPS_PAST_THE_FOLD);
        vcx.run_until_parked();
        panel.read_with(vcx, |panel, _| {
            panel.groups[0]
                .row_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(gpui::Point::default());
        });
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
        let target = (STEPS_PAST_THE_FOLD - 1).to_string();
        assert!(!painted(vcx, &target));

        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();

        assert!(menu_open(vcx, &panel));
        assert!(painted(vcx, &target));
    }

    #[gpui::test]
    fn load_more_stays_reachable_appending_next_page(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, twitch, vcx) = keyed_panel(
            cx,
            &rt,
            vec![long_list(Some("page-2")), outcome(&["fresh"], None)],
        );
        click_outside_the_list(vcx);

        press_times(vcx, "down", LONG_LIST + 1);
        assert!(cursor_at(
            vcx,
            &panel,
            &BanCursor::LoadMore(PlatformId::Twitch)
        ));
        vcx.simulate_keystrokes("enter");
        settle(vcx, &rt);

        assert_eq!(twitch.asked(), [None, Some("page-2".to_owned())]);
        assert_eq!(twitch_ids(vcx, &panel).len(), LONG_LIST + 1);
    }

    #[gpui::test]
    fn failed_unban_keeps_row_height_showing_note_on_row(cx: &mut TestAppContext) {
        let rt = runtime();
        let (panel, _seen, _twitch, vcx) = keyed_panel(cx, &rt, vec![long_list(None)]);
        let row_before = vcx
            .debug_bounds(row_selector("1").leak())
            .expect("the row paints");

        panel.update(vcx, |panel, cx| {
            panel.apply_unban(
                PlatformId::Twitch,
                "1",
                Err(RepoFailure::localized("refused".to_owned())),
                cx,
            );
        });
        vcx.run_until_parked();

        let row_after = vcx
            .debug_bounds(row_selector("1").leak())
            .expect("the row paints");
        let note = vcx
            .debug_bounds("chat-banned-note-Twitch-1")
            .expect("the failure note paints");
        assert_eq!(row_after, row_before);
        assert!(row_after.contains(&note.center()));
    }
}

mod ticket {
    use super::*;

    #[gpui::test]
    fn loaded_more_page_reported_under_first_page_ticket(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![outcome(&["1"], Some("p2")), outcome(&["2"], None)]);
        let rig = Ticketed::open_unsettled(cx, &rt, &twitch);
        settle(cx, &rt);

        rig.panel
            .update(cx, |panel, cx| panel.load_more(PlatformId::Twitch, cx));
        settle(cx, &rt);

        let tickets = rig.tickets();
        assert_eq!(tickets.len(), 2);
        assert_eq!(tickets[0], tickets[1]);
    }

    #[gpui::test]
    fn relisted_first_page_reported_under_fresh_ticket(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![outcome(&["1"], None), outcome(&["1"], None)]);
        let rig = Ticketed::open_unsettled(cx, &rt, &twitch);
        settle(cx, &rt);

        rig.panel
            .update(cx, |panel, cx| panel.retry(PlatformId::Twitch, cx));
        settle(cx, &rt);

        let tickets = rig.tickets();
        assert_eq!(tickets.len(), 2);
        assert_ne!(tickets[0], tickets[1]);
    }

    #[gpui::test]
    fn unban_during_list_load_not_undone_by_it(cx: &mut TestAppContext) {
        let rt = runtime();
        let twitch = FakeBans::answering(vec![outcome(&["1", "2"], None)]);
        let rig = Ticketed::open_unsettled(cx, &rt, &twitch);

        rig.restrictions.update(cx, |restrictions, cx| {
            restrictions.apply_unbanned(PlatformId::Twitch, "1", cx);
        });
        settle(cx, &rt);

        assert_eq!((rig.banned(cx, "1"), rig.banned(cx, "2")), (false, true));
    }
}
