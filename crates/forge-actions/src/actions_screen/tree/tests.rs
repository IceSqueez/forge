use super::*;
use forge_storage::{GlobalsRepo, QueueRepo, ScriptRepo};
use forge_types::ExecutionMode;
use gpui::MouseButton;
use rstest::rstest;
use std::collections::HashMap;

use forge_components::ThemeId;
use forge_engine::{TIMER_TICK_KIND, TimerTickDescriptor};
use forge_storage::MockActionRepo;
use forge_storage::MockQueueRepo;
use forge_storage::MockSoundboardClipsRepo;
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::{DataProvider, SoundboardClipsRepo};
use forge_types::{PermissionRung, PlatformScope, TriggerInstance, TriggerInstanceId};

use crate::test_support::{
    ActionsRepos, Declares, StubTrigger, actions_deps, actions_screen, runtime, test_backend,
    trigger_registry,
};
use forge_components::Presentation;

const CHAT_KIND: &str = "twitch.chat";
const REWARD_KIND: &str = "twitch.reward_redemption";

struct Seed {
    name: &'static str,
    group: &'static str,
    trigger_kinds: &'static [&'static str],
}

fn action(seed: &Seed) -> Action {
    Action {
        id: ActionId::new(),
        name: seed.name.to_owned(),
        group: Some(seed.group.to_owned()),
        queue_id: QueueId::new(),
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: Default::default(),
        description: None,
        sub_actions: Vec::new(),
    }
}

fn instance(kind_id: &str) -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: kind_id.to_owned(),
        name: kind_id.to_owned(),
        overrides: Default::default(),
        enabled: true,
        user_defined: true,
        platform_scope: PlatformScope::Any,
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    }
}

fn registry() -> TriggerRegistry {
    let mut registry = trigger_registry(vec![
        StubTrigger::new(CHAT_KIND, "Chat", TriggerCategory::Chat, Declares::Nothing),
        StubTrigger::new(
            REWARD_KIND,
            "Reward",
            TriggerCategory::ChannelPoints,
            Declares::Nothing,
        ),
    ]);
    registry.register(Box::new(TimerTickDescriptor)).unwrap();
    registry
}

struct Fixture {
    host: Entity<ScreenActionsView>,
    view: Entity<ActionTree>,
    actions: Vec<Action>,
    rt: tokio::runtime::Runtime,
}

impl Fixture {
    fn new(cx: &mut gpui::TestAppContext, seeds: &[Seed]) -> Self {
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        });
        let rt = runtime();
        let actions: Vec<Action> = seeds.iter().map(action).collect();
        let mut instances = Vec::new();
        let mut users: HashMap<TriggerInstanceId, Vec<ActionId>> = HashMap::new();
        let mut linked: HashMap<ActionId, Vec<TriggerInstance>> = HashMap::new();
        for (seed, action) in seeds.iter().zip(&actions) {
            for kind in seed.trigger_kinds {
                let instance = instance(kind);
                users.insert(instance.id, vec![action.id]);
                linked.entry(action.id).or_default().push(instance.clone());
                instances.push(instance);
            }
        }

        let mut action_repo = MockActionRepo::new();
        let listed = actions.clone();
        action_repo
            .expect_list()
            .returning(move || Ok(listed.clone()));
        let found = actions.clone();
        action_repo
            .expect_get()
            .returning(move |id| Ok(found.iter().find(|a| a.id == id).cloned()));
        action_repo
            .expect_telemetry()
            .returning(|_| Ok(forge_storage::ActionTelemetry::default()));
        let mut trigger_repo = MockTriggerInstanceRepo::new();
        let by_action = linked.clone();
        trigger_repo
            .expect_instances_by_action()
            .returning(move || Ok(by_action.clone().into_iter().collect()));
        trigger_repo
            .expect_list_for_action()
            .returning(move |id| Ok(linked.get(&id).cloned().unwrap_or_default()));
        trigger_repo
            .expect_list_all()
            .returning(move || Ok(instances.clone()));
        trigger_repo
            .expect_actions_by_instance()
            .returning(move || Ok(users.clone()));

        let action_repo: Arc<dyn ActionRepo> = Arc::new(action_repo);
        let mut queues = MockQueueRepo::new();
        queues.expect_list().returning(|| Ok(Vec::new()));
        let queue_repo: Arc<dyn QueueRepo> = Arc::new(queues);
        let trigger_repo: Arc<dyn TriggerInstanceRepo> = Arc::new(trigger_repo);
        let mut stored_clips = MockSoundboardClipsRepo::new();
        stored_clips.expect_list().returning(|| Ok(Vec::new()));
        let clips: Arc<dyn SoundboardClipsRepo> = Arc::new(stored_clips);
        let (backend, _writes) = test_backend();
        let mut globals = forge_storage::MockGlobalsRepo::new();
        globals.expect_list().returning(|| Ok(Vec::new()));
        let deps = actions_deps(
            &rt,
            ActionsRepos {
                actions: action_repo,
                queues: queue_repo,
                triggers: trigger_repo,
                scripts: Arc::new(crate::test_support::MemoryScripts::default())
                    as Arc<dyn ScriptRepo>,
                clips,
                media: backend.media_repo(),
                globals: Arc::new(globals) as Arc<dyn GlobalsRepo>,
                sub_actions: SubActionRegistry::new(),
                trigger_kinds: registry(),
            },
        );
        let host = cx.update(|cx| cx.new(|cx| actions_screen(deps, backend.settings_repo(), cx)));
        let view = host.read_with(cx, |host, _| host.tree.clone());
        let fixture = Self {
            host,
            view,
            actions,
            rt,
        };
        fixture.settle(cx);
        fixture
    }

    fn settle(&self, cx: &mut gpui::TestAppContext) {
        crate::test_support::settle_runtime_work(cx, &self.rt);
    }

    fn set_filter(&self, cx: &mut gpui::TestAppContext, filter: ActionsFilter) {
        self.view.update(cx, |view, cx| view.set_filter(filter, cx));
    }

    fn visible(&self, cx: &mut gpui::TestAppContext, name: &str) -> bool {
        self.view.read_with(cx, |view, _| {
            let action = view
                .groups
                .iter()
                .flat_map(|g| g.actions.iter())
                .find(|a| a.name == name)
                .unwrap();
            view.action_passes(action)
        })
    }

    fn sync_detail(&self, cx: &mut gpui::TestAppContext, name: &str, kinds: &[&str]) {
        let action = self
            .actions
            .iter()
            .find(|a| a.name == name)
            .unwrap()
            .clone();
        let kinds: Vec<String> = kinds.iter().map(|kind| instance(kind).kind_id).collect();
        self.view
            .update(cx, |view, _| view.sync_filter_membership(action.id, &kinds));
    }
}

struct Hosting(Entity<ScreenActionsView>);

impl Render for Hosting {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

impl Fixture {
    fn in_window(&self, cx: &mut gpui::TestAppContext) -> gpui::VisualTestContext {
        cx.update(forge_ui_base::register_key_bindings);
        let hosted = self.host.clone();
        let window = cx.add_window(|_, _| Hosting(hosted));
        let vcx = gpui::VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();
        vcx
    }

    fn collapse(&self, cx: &mut gpui::TestAppContext, group: &str) {
        self.view.update(cx, |view, cx| {
            let name = group.to_uppercase();
            let index = view.groups.iter().position(|g| g.name == name).unwrap();
            view.toggle_group(index, cx);
        });
    }

    fn search(&self, cx: &mut gpui::TestAppContext, query: &str) {
        self.view.update(cx, |view, cx| {
            view.search
                .on_changed(&InputEvent::Changed(query.to_owned().into()));
            cx.notify();
        });
    }

    fn name_of(&self, id: ActionId) -> &str {
        let found = self.actions.iter().find(|a| a.id == id);
        &found.unwrap().name
    }

    fn press(&self, vcx: &mut gpui::VisualTestContext, keys: &str) {
        vcx.simulate_keystrokes(keys);
        vcx.run_until_parked();
    }

    fn cursor_name(&self, vcx: &mut gpui::VisualTestContext) -> Option<String> {
        let ids: Vec<ActionId> = self.actions.iter().map(|a| a.id).collect();
        self.view.read_with(vcx, |view, _| {
            let at = ids.iter().find(|id| view.keys.is_at(id));
            at.map(|id| self.name_of(*id).to_owned())
        })
    }

    fn selected_name(&self, vcx: &mut gpui::VisualTestContext) -> Option<String> {
        let selected = self.view.read_with(vcx, |view, _| view.selected);
        selected.map(|id| self.name_of(id).to_owned())
    }

    fn keyboard_walk(&self, vcx: &mut gpui::VisualTestContext, rows: usize) -> Vec<String> {
        (0..rows)
            .map(|_| {
                self.press(vcx, "down");
                self.cursor_name(vcx).unwrap()
            })
            .collect()
    }

    fn row_bounds(
        &self,
        vcx: &mut gpui::VisualTestContext,
        position: usize,
    ) -> gpui::Bounds<Pixels> {
        self.view.read_with(vcx, |view, _| {
            let child = view.tree_action_rows()[position].child_index;
            view.scroll.bounds_for_item(child).unwrap()
        })
    }

    fn click_step_counter(&self, vcx: &mut gpui::VisualTestContext, position: usize) {
        let bounds = self.row_bounds(vcx, position);
        let counter = gpui::point(
            bounds.right() - forge_components::design_px(ROW_GUTTER + RIGHT_SLOT_W / 2.0),
            bounds.center().y,
        );
        vcx.simulate_click(counter, gpui::Modifiers::none());
        self.settle(vcx);
    }

    fn right_click_row(&self, vcx: &mut gpui::VisualTestContext, position: usize) {
        let center = self.row_bounds(vcx, position).center();
        vcx.simulate_mouse_down(center, MouseButton::Right, gpui::Modifiers::none());
        vcx.simulate_mouse_up(center, MouseButton::Right, gpui::Modifiers::none());
        vcx.run_until_parked();
    }

    fn click_row(&self, vcx: &mut gpui::VisualTestContext, position: usize) {
        let bounds = self.row_bounds(vcx, position);
        let name_area = gpui::point(bounds.left() + ROW_INDENT, bounds.center().y);
        vcx.simulate_click(name_area, gpui::Modifiers::none());
        self.settle(vcx);
    }

    fn clicked_walk(&self, vcx: &mut gpui::VisualTestContext) -> Vec<String> {
        let rows = self
            .view
            .read_with(vcx, |view, _| view.tree_action_rows().len());
        (0..rows)
            .map(|position| {
                self.click_row(vcx, position);
                self.selected_name(vcx).unwrap()
            })
            .collect()
    }
}

fn seeds() -> Vec<Seed> {
    vec![
        Seed {
            name: "Hydrate",
            group: "Chat Commands",
            trigger_kinds: &[TIMER_TICK_KIND],
        },
        Seed {
            name: "Lurk",
            group: "Chat Commands",
            trigger_kinds: &[CHAT_KIND],
        },
        Seed {
            name: "Raid train",
            group: "Timers",
            trigger_kinds: &[],
        },
        Seed {
            name: "Stretch",
            group: "Misc",
            trigger_kinds: &[TIMER_TICK_KIND],
        },
        Seed {
            name: "Hug",
            group: "Misc",
            trigger_kinds: &[REWARD_KIND],
        },
        Seed {
            name: "Shoutout",
            group: "Misc",
            trigger_kinds: &[CHAT_KIND],
        },
        Seed {
            name: "Free hug",
            group: "Channel Points",
            trigger_kinds: &[],
        },
        Seed {
            name: "Spin the wheel",
            group: "Misc",
            trigger_kinds: &[TIMER_TICK_KIND, REWARD_KIND],
        },
    ]
}

mod trigger_filter {
    use super::*;

    #[rstest]
    #[case::chat(ActionsFilter::Chat, "Shoutout")]
    #[case::timers(ActionsFilter::Timers, "Hydrate")]
    #[case::points(ActionsFilter::Points, "Hug")]
    fn shows_matching_action_outside_filter_group(
        #[case] filter: ActionsFilter,
        #[case] name: &str,
    ) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());

        fixture.set_filter(&mut cx, filter);

        assert!(fixture.visible(&mut cx, name));
    }

    #[rstest]
    #[case::chat_hides_reward_action(ActionsFilter::Chat, "Hug")]
    #[case::chat_hides_timer_action(ActionsFilter::Chat, "Stretch")]
    #[case::timers_hides_chat_action(ActionsFilter::Timers, "Lurk")]
    #[case::timers_hides_reward_action(ActionsFilter::Timers, "Hug")]
    #[case::points_hides_chat_action(ActionsFilter::Points, "Lurk")]
    #[case::points_hides_timer_action(ActionsFilter::Points, "Hydrate")]
    #[case::timers_ignores_timers_group(ActionsFilter::Timers, "Raid train")]
    #[case::chat_ignores_chat_group(ActionsFilter::Chat, "Hydrate")]
    #[case::points_ignores_points_group(ActionsFilter::Points, "Free hug")]
    fn hides_action_without_matching_trigger(#[case] filter: ActionsFilter, #[case] name: &str) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());

        fixture.set_filter(&mut cx, filter);

        assert!(!fixture.visible(&mut cx, name));
    }

    #[rstest]
    #[case::timers(ActionsFilter::Timers)]
    #[case::points(ActionsFilter::Points)]
    fn shows_multi_trigger_action_under_each_filter(#[case] filter: ActionsFilter) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());

        fixture.set_filter(&mut cx, filter);

        assert!(fixture.visible(&mut cx, "Spin the wheel"));
    }

    #[rstest]
    #[case::timers(ActionsFilter::Timers, "Hydrate")]
    #[case::points(ActionsFilter::Points, "Hug")]
    fn drops_action_once_last_matching_trigger_removed(
        #[case] filter: ActionsFilter,
        #[case] name: &str,
    ) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        fixture.set_filter(&mut cx, filter);

        fixture.sync_detail(&mut cx, name, &[CHAT_KIND]);

        assert!(!fixture.visible(&mut cx, name));
    }

    #[rstest]
    #[case::timer_left(TIMER_TICK_KIND, ActionsFilter::Timers)]
    #[case::reward_left(REWARD_KIND, ActionsFilter::Points)]
    fn keeps_action_under_remaining_trigger_filter(
        #[case] remaining: &str,
        #[case] kept: ActionsFilter,
    ) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        fixture.sync_detail(&mut cx, "Spin the wheel", &[remaining]);

        fixture.set_filter(&mut cx, kept);

        assert!(fixture.visible(&mut cx, "Spin the wheel"));
    }

    #[rstest]
    #[case::timer_left(TIMER_TICK_KIND, ActionsFilter::Points)]
    #[case::reward_left(REWARD_KIND, ActionsFilter::Timers)]
    fn drops_action_from_removed_trigger_filter(
        #[case] remaining: &str,
        #[case] dropped: ActionsFilter,
    ) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        fixture.sync_detail(&mut cx, "Spin the wheel", &[remaining]);

        fixture.set_filter(&mut cx, dropped);

        assert!(!fixture.visible(&mut cx, "Spin the wheel"));
    }

    #[rstest]
    #[case::timers(ActionsFilter::Timers)]
    #[case::points(ActionsFilter::Points)]
    fn adds_action_once_matching_trigger_added(#[case] filter: ActionsFilter) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        fixture.sync_detail(&mut cx, "Lurk", &[CHAT_KIND, TIMER_TICK_KIND, REWARD_KIND]);

        fixture.set_filter(&mut cx, filter);

        assert!(fixture.visible(&mut cx, "Lurk"));
    }
}

mod actions_by_trigger_filter {
    use super::*;

    struct Bucketed {
        members: HashMap<ActionsFilter, HashSet<ActionId>>,
        first: ActionId,
        second: ActionId,
        redeemer: ActionId,
    }

    fn bucketed() -> Bucketed {
        let timer_a = instance(TIMER_TICK_KIND);
        let timer_b = instance(TIMER_TICK_KIND);
        let reward = instance(REWARD_KIND);
        let chat = instance(CHAT_KIND);
        let (first, second, redeemer, chatter) = (
            ActionId::new(),
            ActionId::new(),
            ActionId::new(),
            ActionId::new(),
        );
        let users: HashMap<TriggerInstanceId, Vec<ActionId>> = HashMap::from([
            (timer_a.id, vec![first]),
            (timer_b.id, vec![second]),
            (reward.id, vec![first, redeemer]),
            (chat.id, vec![chatter]),
        ]);
        let instances = vec![timer_a, timer_b, reward, chat];
        let mut repo = MockTriggerInstanceRepo::new();
        repo.expect_list_all()
            .returning(move || Ok(instances.clone()));
        repo.expect_actions_by_instance()
            .returning(move || Ok(users.clone()));
        let filter_by_kind = HashMap::from([
            (TIMER_TICK_KIND.to_owned(), ActionsFilter::Timers),
            (REWARD_KIND.to_owned(), ActionsFilter::Points),
        ]);

        let members = runtime()
            .block_on(actions_by_trigger_filter(&repo, &filter_by_kind))
            .unwrap();
        Bucketed {
            members,
            first,
            second,
            redeemer,
        }
    }

    #[test]
    fn buckets_actions_per_filter() {
        let bucketed = bucketed();

        assert_eq!(
            (
                bucketed.members.get(&ActionsFilter::Timers).cloned(),
                bucketed.members.get(&ActionsFilter::Points).cloned()
            ),
            (
                Some(HashSet::from([bucketed.first, bucketed.second])),
                Some(HashSet::from([bucketed.first, bucketed.redeemer]))
            )
        );
    }

    #[test]
    fn skips_unmapped_kinds() {
        assert!(!bucketed().members.contains_key(&ActionsFilter::Chat));
    }
}

mod delete_scheduled_note {
    use super::*;

    const UNKNOWN_EN: &str = "Any pending scheduled runs of this action will be cancelled too.";
    const UNKNOWN_UK: &str = "Також буде скасовано всі її заплановані запуски, що очікують.";

    #[derive(Clone, Copy)]
    enum Count {
        NotLoaded,
        OtherAction,
        Zero,
        NoRepo,
        Pending,
    }

    fn note(count: Count, language: forge_storage::Language) -> Option<String> {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        let id = fixture.actions[0].id;
        let repo: Arc<dyn forge_storage::ScheduledRunRepo> =
            Arc::new(forge_storage::MockScheduledRunRepo::new());
        let (with_repo, stored) = match count {
            Count::NotLoaded => (true, None),
            Count::OtherAction => (true, Some((ActionId::new(), 3))),
            Count::Zero => (true, Some((id, 0))),
            Count::NoRepo => (false, None),
            Count::Pending => (true, Some((id, 3))),
        };
        crate::test_support::install_language(language);
        fixture.view.update(&mut cx, |view, _| {
            view.scheduled_runs = with_repo.then(|| Arc::clone(&repo));
            view.delete_scheduled_count = stored;
            view.delete_scheduled_note(id)
        })
    }

    #[rstest]
    #[case::en(forge_storage::Language::En, UNKNOWN_EN)]
    #[case::uk(forge_storage::Language::Uk, UNKNOWN_UK)]
    fn warns_of_unknown_runs_without_own_count(
        #[case] language: forge_storage::Language,
        #[case] unknown: &str,
        #[values(Count::NotLoaded, Count::OtherAction)] count: Count,
    ) {
        assert_eq!(note(count, language).as_deref(), Some(unknown));
    }

    #[rstest]
    fn stays_silent_without_runs_to_cancel(
        #[values(forge_storage::Language::En, forge_storage::Language::Uk)]
        language: forge_storage::Language,
        #[values(Count::Zero, Count::NoRepo)] count: Count,
    ) {
        assert_eq!(note(count, language), None);
    }

    #[rstest]
    #[case::en(forge_storage::Language::En, UNKNOWN_EN)]
    #[case::uk(forge_storage::Language::Uk, UNKNOWN_UK)]
    fn names_known_count(#[case] language: forge_storage::Language, #[case] unknown: &str) {
        assert!(note(Count::Pending, language).is_some_and(|text| text != unknown));
    }
}

#[gpui::test]
fn editor_pickers_share_app_wide_favorites(cx: &mut gpui::TestAppContext) {
    use forge_form_kit::{SUB_ACTION_FAVORITES, StoredFavorites, TRIGGER_FAVORITES};
    let fixture = Fixture::new(cx, &[]);
    let (elsewhere, _writes) = test_backend();
    let handle = fixture.rt.handle().clone();

    let app_wide = cx.update(|cx| {
        let repo = elsewhere.settings_repo();
        (
            StoredFavorites::shared(SUB_ACTION_FAVORITES, Arc::clone(&repo), &handle, cx)
                .entity_id(),
            StoredFavorites::shared(TRIGGER_FAVORITES, repo, &handle, cx).entity_id(),
        )
    });

    let editor = fixture.host.read_with(cx, |host, _| host.editor.clone());
    let own = editor.read_with(cx, |view, _| {
        (
            view.sub_action_favorites.entity_id(),
            view.trigger_favorites.entity_id(),
        )
    });
    assert_eq!(own, app_wide);
}

const ALL_ROWS: [&str; 8] = [
    "Free hug",
    "Hydrate",
    "Lurk",
    "Hug",
    "Shoutout",
    "Spin the wheel",
    "Stretch",
    "Raid train",
];

type Hide = fn(&Fixture, &mut gpui::VisualTestContext);

fn collapse_chat_commands(fixture: &Fixture, vcx: &mut gpui::VisualTestContext) {
    fixture.collapse(vcx, "Chat Commands");
}

mod keys {
    use super::*;

    fn listed_rows(
        filter: ActionsFilter,
        query: &str,
        collapsed: Option<&str>,
        walk: fn(&Fixture, &mut gpui::VisualTestContext, usize) -> Vec<String>,
        rows: usize,
    ) -> Vec<String> {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        let vcx = &mut fixture.in_window(&mut cx);
        fixture.set_filter(vcx, filter);
        fixture.search(vcx, query);
        if let Some(group) = collapsed {
            fixture.collapse(vcx, group);
        }
        vcx.run_until_parked();
        walk(&fixture, vcx, rows)
    }

    #[rstest]
    #[case::all_rows(ActionsFilter::All, "", None, ALL_ROWS.to_vec())]
    #[case::collapsed_group(
        ActionsFilter::All,
        "",
        Some("Misc"),
        vec!["Free hug", "Hydrate", "Lurk", "Raid train"]
    )]
    #[case::filtered(
        ActionsFilter::Timers,
        "",
        None,
        vec!["Hydrate", "Spin the wheel", "Stretch"]
    )]
    #[case::filtered_collapsed(
        ActionsFilter::Timers,
        "",
        Some("Chat Commands"),
        vec!["Spin the wheel", "Stretch"]
    )]
    #[case::searched(ActionsFilter::All, "hu", None, vec!["Free hug", "Hug"])]
    fn arrows_walk_rows_in_rendered_order(
        #[case] filter: ActionsFilter,
        #[case] query: &str,
        #[case] collapsed: Option<&str>,
        #[case] expected: Vec<&str>,
    ) {
        let keyed = listed_rows(
            filter,
            query,
            collapsed,
            |fixture, vcx, rows| fixture.keyboard_walk(vcx, rows),
            expected.len(),
        );
        let rendered = listed_rows(
            filter,
            query,
            collapsed,
            |fixture, vcx, _| fixture.clicked_walk(vcx),
            expected.len(),
        );

        assert_eq!((keyed, rendered), (names(&expected), names(&expected)));
    }

    #[gpui::test]
    fn enter_opens_same_action_as_click(cx: &mut gpui::TestAppContext) {
        let opened = |fixture: &Fixture, vcx: &mut gpui::VisualTestContext| {
            fixture.settle(vcx);
            let editor = fixture.host.read_with(vcx, |host, _| host.editor.clone());
            let detail = editor.read_with(vcx, |view, _| view.open_action_id());
            (
                fixture.selected_name(vcx),
                detail.map(|id| fixture.name_of(id).to_owned()),
            )
        };

        let by_key = Fixture::new(cx, &seeds());
        let vcx = &mut by_key.in_window(cx);
        by_key.press(vcx, "down down down enter");
        let entered = opened(&by_key, vcx);

        let by_mouse = Fixture::new(cx, &seeds());
        let vcx = &mut by_mouse.in_window(cx);
        by_mouse.click_row(vcx, 2);
        let clicked = opened(&by_mouse, vcx);

        let lurk = (Some("Lurk".to_owned()), Some("Lurk".to_owned()));
        assert_eq!((entered, clicked), (lurk.clone(), lurk));
    }

    fn cursor_on_hidden_row(
        hide: Hide,
    ) -> (gpui::TestAppContext, Fixture, gpui::VisualTestContext) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        let mut vcx = fixture.in_window(&mut cx);
        fixture.press(&mut vcx, "down down");
        assert_eq!(fixture.cursor_name(&mut vcx).as_deref(), Some("Hydrate"));
        hide(&fixture, &mut vcx);
        vcx.run_until_parked();
        (cx, fixture, vcx)
    }

    #[rstest]
    #[case::collapse(collapse_chat_commands as Hide)]
    #[case::filter(
        (|fixture: &Fixture, vcx: &mut gpui::VisualTestContext| {
            fixture.set_filter(vcx, ActionsFilter::Points)
        }) as Hide
    )]
    #[case::search(
        (|fixture: &Fixture, vcx: &mut gpui::VisualTestContext| fixture.search(vcx, "raid"))
            as Hide
    )]
    fn enter_selects_nothing_once_cursor_row_unlisted(#[case] hide: Hide) {
        let (_cx, fixture, mut vcx) = cursor_on_hidden_row(hide);

        fixture.press(&mut vcx, "enter");

        assert_eq!(fixture.selected_name(&mut vcx), None);
    }

    #[rstest]
    #[case::collapse(collapse_chat_commands as Hide)]
    #[case::filter(
        (|fixture: &Fixture, vcx: &mut gpui::VisualTestContext| {
            fixture.set_filter(vcx, ActionsFilter::Points)
        }) as Hide
    )]
    #[case::search(
        (|fixture: &Fixture, vcx: &mut gpui::VisualTestContext| fixture.search(vcx, "raid"))
            as Hide
    )]
    fn down_restarts_at_first_row_once_cursor_row_unlisted(#[case] hide: Hide) {
        let (_cx, fixture, mut vcx) = cursor_on_hidden_row(hide);
        let first = fixture
            .view
            .read_with(&vcx, |view, _| view.tree_action_rows()[0].id);

        fixture.press(&mut vcx, "down");

        assert_eq!(
            fixture.cursor_name(&mut vcx).as_deref(),
            Some(fixture.name_of(first))
        );
    }

    #[gpui::test]
    fn inline_rename_silences_list_keys(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.press(vcx, "down");
        let renamed = fixture.actions[0].id;
        fixture.view.update_in(vcx, |view, window, cx| {
            view.start_rename(renamed, window, cx);
            view.step_list(ListStep::Next, cx);
            view.activate_list(window, cx);
        });
        vcx.run_until_parked();

        assert_eq!(
            (fixture.cursor_name(vcx), fixture.selected_name(vcx)),
            (Some("Free hug".to_owned()), None)
        );
    }

    #[gpui::test]
    fn arrows_continue_from_clicked_row(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.press(vcx, "down");

        fixture.click_row(vcx, 3);
        fixture.press(vcx, "down");

        assert_eq!(fixture.cursor_name(vcx).as_deref(), Some("Shoutout"));
    }

    #[gpui::test]
    fn enter_after_click_opens_clicked_row(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.press(vcx, "down");

        fixture.click_row(vcx, 3);
        fixture.press(vcx, "enter");
        fixture.settle(vcx);

        assert_eq!(fixture.selected_name(vcx).as_deref(), Some("Hug"));
    }

    fn open_lurk_menu(fixture: &Fixture, vcx: &mut gpui::VisualTestContext) {
        fixture.press(vcx, "down");
        fixture.right_click_row(vcx, 2);
        let menu_row = fixture.view.read_with(vcx, |view, _| view.row_open);
        assert_eq!(menu_row.map(|id| fixture.name_of(id)), Some("Lurk"));
    }

    #[gpui::test]
    fn open_row_menu_holds_list_keys(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        open_lurk_menu(&fixture, vcx);

        fixture.press(vcx, "enter down");

        assert_eq!(
            (fixture.cursor_name(vcx), fixture.selected_name(vcx)),
            (Some("Free hug".to_owned()), None)
        );
    }

    #[gpui::test]
    fn escape_from_row_menu_returns_arrows_to_list(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        open_lurk_menu(&fixture, vcx);

        fixture.press(vcx, "escape");
        fixture.press(vcx, "down");

        assert_eq!(fixture.cursor_name(vcx).as_deref(), Some("Hydrate"));
    }

    #[gpui::test]
    fn hidden_cursor_row_yields_arrows_to_visible_selection(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.click_row(vcx, 3);
        fixture.press(vcx, "down");
        assert_eq!(fixture.cursor_name(vcx).as_deref(), Some("Shoutout"));

        fixture.search(vcx, "hu");
        vcx.run_until_parked();
        fixture.press(vcx, "up");

        assert_eq!(fixture.cursor_name(vcx).as_deref(), Some("Free hug"));
    }
}

mod click {
    use super::*;

    #[gpui::test]
    fn step_counter_selects_row(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.press(vcx, "down");

        fixture.click_step_counter(vcx, 3);

        assert_eq!(
            (fixture.selected_name(vcx), fixture.cursor_name(vcx)),
            (Some("Hug".to_owned()), Some("Hug".to_owned()))
        );
    }

    #[gpui::test]
    fn renaming_row_ignores_click(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        let renamed = fixture
            .view
            .read_with(vcx, |view, _| view.tree_action_rows()[3].id);
        fixture.view.update_in(vcx, |view, window, cx| {
            view.start_rename(renamed, window, cx)
        });
        vcx.run_until_parked();

        fixture.click_step_counter(vcx, 3);

        assert_eq!(fixture.selected_name(vcx), None);
    }
}

fn grouped_action(name: &str, group: Option<&str>) -> Action {
    Action {
        id: ActionId::new(),
        name: name.to_owned(),
        group: group.map(str::to_owned),
        queue_id: QueueId::new(),
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::default(),
        description: None,
        sub_actions: Vec::new(),
    }
}

fn shape(actions: Vec<Action>) -> Vec<(String, Vec<String>)> {
    group_actions(actions)
        .into_iter()
        .map(|group| {
            (
                group.name.to_string(),
                group.actions.into_iter().map(|a| a.name).collect(),
            )
        })
        .collect()
}

mod group_actions {
    use super::*;

    fn chat_and_alerts() -> Vec<(String, Vec<String>)> {
        shape(vec![
            grouped_action("zeta", Some(" chat ")),
            grouped_action("Alpha", Some("CHAT")),
            grouped_action("beta", Some("Chat")),
            grouped_action("solo", Some("alerts")),
        ])
    }

    #[test]
    fn merges_groups_by_folded_name() {
        let names: Vec<String> = chat_and_alerts()
            .into_iter()
            .map(|(name, _)| name)
            .collect();

        assert_eq!(names, ["ALERTS", "CHAT"]);
    }

    #[test]
    fn sorts_group_members_by_name() {
        let chat = chat_and_alerts()
            .into_iter()
            .find(|(name, _)| name == "CHAT")
            .map(|(_, members)| members);

        assert_eq!(chat, Some(names(&["Alpha", "beta", "zeta"])));
    }

    #[rstest]
    #[case::missing(None)]
    #[case::empty(Some(""))]
    #[case::spaces(Some("   "))]
    fn files_blank_group_as_ungrouped(#[case] group: Option<&str>) {
        let groups = shape(vec![grouped_action("solo", group)]);

        assert_eq!(
            groups,
            vec![(
                tr!("actions_group_ungrouped").to_uppercase(),
                names(&["solo"])
            )]
        );
    }
}

const BULK_DELETE_BUTTON: &str = "actions-bulk-delete";

impl Fixture {
    fn modified_click(
        &self,
        vcx: &mut gpui::VisualTestContext,
        position: usize,
        modifiers: gpui::Modifiers,
    ) {
        let bounds = self.row_bounds(vcx, position);
        let name_area = gpui::point(bounds.left() + ROW_INDENT, bounds.center().y);
        vcx.simulate_click(name_area, modifiers);
        self.settle(vcx);
    }

    fn secondary_click(&self, vcx: &mut gpui::VisualTestContext, position: usize) {
        let secondary = vcx.update(|_, cx| gpui::Modifiers::secondary_key(cx));
        self.modified_click(vcx, position, secondary);
    }

    fn marked_names(&self, cx: &mut gpui::VisualTestContext) -> Vec<String> {
        let ids = self
            .view
            .read_with(cx, |view, _| view.marked.ids().to_vec());
        ids.into_iter()
            .map(|id| self.name_of(id).to_owned())
            .collect()
    }

    fn opened_name(&self, vcx: &mut gpui::VisualTestContext) -> Option<String> {
        let editor = self.host.read_with(vcx, |host, _| host.editor.clone());
        let opened = editor.read_with(vcx, |view, _| view.open_action_id());
        opened.map(|id| self.name_of(id).to_owned())
    }

    fn search_typed(&self, cx: &mut gpui::VisualTestContext, query: &str) {
        let changed = InputEvent::Changed(query.to_owned().into());
        self.view.update(cx, |view, cx| {
            let field = view.search.field().clone();
            view.on_search_event(field, &changed, cx);
        });
    }

    fn all_row_bounds(&self, vcx: &mut gpui::VisualTestContext) -> Vec<gpui::Bounds<Pixels>> {
        let rows = self
            .view
            .read_with(vcx, |view, _| view.tree_action_rows().len());
        (0..rows)
            .map(|position| self.row_bounds(vcx, position))
            .collect()
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

mod bulk_selection {
    use super::*;

    #[gpui::test]
    fn secondary_click_marks_row(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.click_row(vcx, 0);

        fixture.secondary_click(vcx, 2);

        assert_eq!(fixture.marked_names(vcx), names(&["Free hug", "Lurk"]));
    }

    #[gpui::test]
    fn secondary_click_keeps_open_row_open(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.click_row(vcx, 0);

        fixture.secondary_click(vcx, 2);

        assert_eq!(
            (fixture.selected_name(vcx), fixture.opened_name(vcx)),
            (Some("Free hug".to_owned()), Some("Free hug".to_owned()))
        );
    }

    #[gpui::test]
    fn shift_click_marks_rendered_range(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.collapse(vcx, "Misc");
        vcx.run_until_parked();
        fixture.click_row(vcx, 0);

        fixture.modified_click(vcx, 3, gpui::Modifiers::shift());

        assert_eq!(
            fixture.marked_names(vcx),
            names(&["Free hug", "Hydrate", "Lurk", "Raid train"])
        );
    }

    fn plain_click_after_range(cx: &mut gpui::TestAppContext) -> (Vec<String>, Option<String>) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.click_row(vcx, 0);
        fixture.modified_click(vcx, 2, gpui::Modifiers::shift());

        fixture.click_row(vcx, 4);

        (fixture.marked_names(vcx), fixture.opened_name(vcx))
    }

    #[gpui::test]
    fn plain_click_collapses_to_clicked_row(cx: &mut gpui::TestAppContext) {
        assert_eq!(plain_click_after_range(cx).0, names(&["Shoutout"]));
    }

    #[gpui::test]
    fn plain_click_opens_clicked_row(cx: &mut gpui::TestAppContext) {
        assert_eq!(plain_click_after_range(cx).1.as_deref(), Some("Shoutout"));
    }

    #[gpui::test]
    fn escape_collapses_to_open_row(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.click_row(vcx, 1);
        fixture.secondary_click(vcx, 3);
        fixture.secondary_click(vcx, 5);

        fixture.press(vcx, "escape");

        assert_eq!(
            (fixture.marked_names(vcx), fixture.selected_name(vcx)),
            (names(&["Hydrate"]), Some("Hydrate".to_owned()))
        );
    }

    #[rstest]
    #[case::collapse(collapse_chat_commands as Hide, &["Free hug"])]
    #[case::filter(
        (|fixture: &Fixture, vcx: &mut gpui::VisualTestContext| {
            fixture.set_filter(vcx, ActionsFilter::Chat)
        }) as Hide,
        &["Lurk"]
    )]
    #[case::search(
        (|fixture: &Fixture, vcx: &mut gpui::VisualTestContext| fixture.search_typed(vcx, "hu"))
            as Hide,
        &["Free hug"]
    )]
    fn drops_unlisted_rows(#[case] hide: Hide, #[case] kept: &[&str]) {
        let mut cx = gpui::TestAppContext::single();
        let fixture = Fixture::new(&mut cx, &seeds());
        let vcx = &mut fixture.in_window(&mut cx);
        fixture.click_row(vcx, 0);
        fixture.modified_click(vcx, 2, gpui::Modifiers::shift());

        hide(&fixture, vcx);
        vcx.run_until_parked();

        assert_eq!(fixture.marked_names(vcx), names(kept));
    }
}

mod bulk_bar {
    use super::*;

    #[gpui::test]
    fn shows_once_second_row_marked(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.click_row(vcx, 0);
        let with_one = vcx.debug_bounds(BULK_DELETE_BUTTON).is_some();

        fixture.secondary_click(vcx, 1);
        vcx.run_until_parked();

        assert_eq!(
            (with_one, vcx.debug_bounds(BULK_DELETE_BUTTON).is_some()),
            (false, true)
        );
    }

    #[gpui::test]
    fn marking_keeps_row_positions(cx: &mut gpui::TestAppContext) {
        let fixture = Fixture::new(cx, &seeds());
        let vcx = &mut fixture.in_window(cx);
        fixture.click_row(vcx, 0);
        let before = fixture.all_row_bounds(vcx);

        fixture.modified_click(vcx, 7, gpui::Modifiers::shift());
        vcx.run_until_parked();

        assert_eq!(fixture.all_row_bounds(vcx), before);
    }
}

type EnabledWrites = std::rc::Rc<std::cell::RefCell<Vec<(ActionId, bool)>>>;

fn record_enabled_writes(
    cx: &mut gpui::TestAppContext,
    tree: &Entity<ActionTree>,
) -> EnabledWrites {
    let writes = EnabledWrites::default();
    let sink = writes.clone();
    cx.update(|cx| {
        cx.subscribe(tree, move |_, event: &ActionTreeEvent, _| {
            if let ActionTreeEvent::Write(id, ActionWrite::SetEnabled(enabled)) = event {
                sink.borrow_mut().push((*id, *enabled));
            }
        })
        .detach();
    });
    writes
}

mod bulk_set_enabled {
    use super::*;
    use crate::actions_screen::editor::action_writes::tests::Screen;

    fn marked_with_bravo_off(cx: &mut gpui::TestAppContext) -> Screen {
        let screen = Screen::open(cx);
        let bravo = screen.bravo;
        screen.write(cx, bravo, ActionWrite::SetEnabled(false));
        screen.settle(cx);
        let bravo_listed_off = screen
            .tree
            .read_with(cx, |view, _| view.find(bravo).map(|a| a.enabled));
        assert_eq!(bravo_listed_off, Some(false));
        screen.tree.update(cx, |view, cx| {
            view.click_row(bravo, SelectGesture::Toggle, cx)
        });
        screen
    }

    #[gpui::test]
    fn enable_all_writes_only_disabled_marked_rows(cx: &mut gpui::TestAppContext) {
        let screen = marked_with_bravo_off(cx);
        let writes = record_enabled_writes(cx, &screen.tree);

        screen
            .tree
            .update(cx, |view, cx| view.bulk_set_enabled(true, cx));

        assert_eq!(writes.borrow().clone(), vec![(screen.bravo, true)]);
    }

    #[gpui::test]
    fn disable_all_writes_only_enabled_marked_rows(cx: &mut gpui::TestAppContext) {
        let screen = marked_with_bravo_off(cx);
        let writes = record_enabled_writes(cx, &screen.tree);

        screen
            .tree
            .update(cx, |view, cx| view.bulk_set_enabled(false, cx));

        assert_eq!(writes.borrow().clone(), vec![(screen.alpha, false)]);
    }
}

fn undo_toasts(cx: &mut gpui::TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        cx.global::<forge_components::Toasts>()
            .items()
            .iter()
            .filter(|toast| toast.kind == forge_components::ToastKind::Undo)
            .map(|toast| toast.message.to_string())
            .collect()
    })
}

fn delete_both_marked(
    cx: &mut gpui::TestAppContext,
    screen: &crate::actions_screen::editor::action_writes::tests::Screen,
) {
    let bravo = screen.bravo;
    screen.tree.update(cx, |view, cx| {
        view.click_row(bravo, SelectGesture::Toggle, cx);
        view.request_bulk_delete(cx);
        view.confirm_bulk_delete(cx);
    });
}

mod bulk_delete {
    use super::*;
    use crate::actions_screen::editor::action_writes::tests::Screen;

    #[gpui::test]
    fn raises_one_undo_toast_after_last_archive_lands(cx: &mut gpui::TestAppContext) {
        let screen = Screen::open(cx);
        let release = screen.hold_next_list();
        delete_both_marked(cx, &screen);
        screen.settle(cx);
        let while_one_is_pending = undo_toasts(cx);

        release.send(()).unwrap();
        screen.settle(cx);

        assert_eq!(
            (while_one_is_pending, undo_toasts(cx)),
            (
                Vec::<String>::new(),
                vec![tr!("bulk_deleted_actions_toast", count = 2).to_string()]
            )
        );
    }

    #[gpui::test]
    fn undo_relists_every_deleted_action(cx: &mut gpui::TestAppContext) {
        let screen = Screen::open(cx);
        let (alpha, bravo) = (screen.alpha, screen.bravo);
        let listed = |cx: &mut gpui::TestAppContext| {
            screen.tree.read_with(cx, |view, _| {
                (view.find(alpha).is_some(), view.find(bravo).is_some())
            })
        };
        delete_both_marked(cx, &screen);
        screen.settle(cx);
        let after_delete = listed(cx);

        crate::test_support::press_undo(cx);
        screen.settle(cx);

        assert_eq!((after_delete, listed(cx)), ((false, false), (true, true)));
    }
}
