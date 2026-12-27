use forge_types::IntegrationId;
use std::sync::{Arc, Mutex};

use crate::chat_row::ChatBody;
use forge_bus::EventBus;
use forge_components::{FORGE_DEFAULT, InputEvent};
use forge_engine::{ActionCancelRegistry, ActionEngineHandle, spawn_action_engine};
use forge_host::reply_step;
use forge_platform_core::ViewerStep;
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRegistry, SubActionRunner,
};
use forge_storage::Language;
use forge_storage::MockChatHistoryRepo;
use forge_storage::MockHistoryRepo;
use forge_storage::MockViewerRepo;
use forge_storage::MockVoiceAliasRepo;
use forge_types::EventId;
use forge_types::PlatformId;
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};
use gpui::{App, AppContext as _, Context, Entity, TestAppContext, VisualTestContext};
use rstest::rstest;
use time::OffsetDateTime;

use super::timeline::ChatTimeline;
use super::viewer_actions::ViewerTarget;
use super::viewer_count::{StaleViewer, note_refreshed, read_viewers};
use super::{ChatServices, ChatView, PlatformFilter};
use crate::chat_author::AuthorKey;
use crate::chat_feed::{ChatFeed, ChatMessage};
use crate::home_stats::HomeStats;
use crate::test_support::install_language;
use crate::test_support::{
    NullEventLogRepo, StubActions, install_presentation, pump, pump_until, runtime,
    switch_lifecycle,
};
use forge_components::{DurationPick, Toasts};
use forge_integration_lifecycle::{LifecycleState, LifecycleStates};
use forge_integration_presence::IntegrationLifecycle;
use forge_storage::{ChatAuthorKey, StorageError, Viewer};
use std::collections::HashMap;

const CAP: usize = 5;
const OVERFLOW: usize = 8;

fn at(unix: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(unix).unwrap()
}

fn stored_viewer(platform: PlatformId, viewer_id: &str, last_seen_at: i64) -> Viewer {
    Viewer {
        viewer_id: viewer_id.to_owned(),
        platform,
        username: viewer_id.to_owned(),
        first_seen_at: at(0),
        last_seen_at: at(last_seen_at),
    }
}

fn line_by(key: &AuthorKey, unix: i64) -> ChatMessage {
    let (author_id, username) = match &key.handle {
        crate::chat_author::AuthorHandle::ViewerId(id) => (Some(id.clone()), id.clone()),
        crate::chat_author::AuthorHandle::Name(name) => (None, name.clone()),
    };
    ChatMessage {
        platform: key.platform,
        received_at: at(unix),
        username,
        author_id,
        ..message(0, false)
    }
}

fn stale_keys(
    view: &Entity<ChatView>,
    refreshed: &HashMap<AuthorKey, OffsetDateTime>,
    cx: &mut TestAppContext,
) -> Vec<(AuthorKey, OffsetDateTime)> {
    view.read_with(cx, |view, cx| {
        view.drawer
            .read(cx)
            .stale_viewers(refreshed, cx)
            .into_iter()
            .map(|stale| (stale.key, stale.seen_at))
            .collect()
    })
}

pub(super) fn message(ix: usize, is_bot: bool) -> ChatMessage {
    ChatMessage {
        id: format!("m{ix}").into(),
        event_id: EventId::new(),
        received_at: OffsetDateTime::from_unix_timestamp(0).unwrap(),
        platform: PlatformId::Twitch,
        badges: vec![],
        username: format!("user{ix}").into(),
        author_id: None,
        author_color: None,
        body: ChatBody::Message("hi".into()),
        is_event: false,
        is_bot,
        moderated: false,
        reply: None,
    }
}

pub(super) fn mount(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
) -> (Entity<ChatFeed>, Entity<ChatView>) {
    mount_gated(cx, rt, None, MockChatHistoryRepo::new())
}

pub(super) fn mount_with_chat_history(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    chat_history: MockChatHistoryRepo,
) -> (Entity<ChatFeed>, Entity<ChatView>) {
    mount_gated(cx, rt, None, chat_history)
}

pub(super) fn new_view(
    feed: Entity<ChatFeed>,
    rt: &tokio::runtime::Runtime,
    chat_history: MockChatHistoryRepo,
    voice_aliases: MockVoiceAliasRepo,
    cx: &mut Context<ChatView>,
) -> ChatView {
    let home_stats = cx.new(|_| HomeStats::default());
    let mut viewers = MockViewerRepo::new();
    viewers.expect_get().returning(|_, _| Ok(None));
    let engine = crate::test_support::stub_action_engine(EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    ));
    ChatView::new(
        feed,
        home_stats,
        Arc::new(viewers),
        ChatServices {
            rt_handle: rt.handle().clone(),
            action_engine: engine,
            chat_history_repo: Arc::new(chat_history),
            voice_alias_repo: Arc::new(voice_aliases),
            speak: None,
            bot_accounts: forge_types::Shared::default(),
        },
        FORGE_DEFAULT,
        cx,
    )
}

fn capped_feed(cx: &mut App) -> Entity<ChatFeed> {
    cx.new(|_| {
        let mut feed = ChatFeed::default();
        feed.set_capacity(CAP);
        feed
    })
}

pub(super) fn mount_gated(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    lifecycle: Option<Entity<IntegrationLifecycle>>,
    chat_history: MockChatHistoryRepo,
) -> (Entity<ChatFeed>, Entity<ChatView>) {
    let _enter = rt.enter();
    let feed = cx.update(capped_feed);
    let view = cx.new(|cx| {
        let view = new_view(
            feed.clone(),
            rt,
            chat_history,
            MockVoiceAliasRepo::new(),
            cx,
        );
        match lifecycle {
            Some(lifecycle) => view.with_lifecycle(lifecycle, cx),
            None => view,
        }
    });
    (feed, view)
}

pub(super) fn mount_in_window<'a>(
    cx: &'a mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    voice_aliases: MockVoiceAliasRepo,
) -> (Entity<ChatView>, &'a mut VisualTestContext) {
    install_language(Language::En);
    install_presentation(cx);
    cx.update(|cx| cx.set_global(Toasts::new()));
    let _enter = rt.enter();
    let feed = cx.update(capped_feed);
    let (view, vcx) = cx.add_window_view(|_window, cx| {
        new_view(feed, rt, MockChatHistoryRepo::new(), voice_aliases, cx)
    });
    vcx.update(|window, cx| {
        window.activate_window();
        forge_components::bind_text_input_keys(cx);
    });
    (view, vcx)
}

pub(super) fn mount_under_root<'a>(
    cx: &'a mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    decorate: impl FnOnce(ChatView, &mut Context<ChatView>) -> ChatView,
) -> (Entity<ChatView>, &'a mut VisualTestContext) {
    install_language(Language::En);
    install_presentation(cx);
    cx.update(|cx| cx.set_global(Toasts::new()));
    let _enter = rt.enter();
    let feed = cx.update(capped_feed);
    let (view, vcx) = crate::test_support::open_under_root(cx, |cx| {
        cx.new(|cx| {
            let view = new_view(
                feed,
                rt,
                MockChatHistoryRepo::new(),
                MockVoiceAliasRepo::new(),
                cx,
            );
            decorate(view, cx)
        })
    });
    (view, vcx)
}

pub(super) fn push_each(
    cx: &mut TestAppContext,
    feed: &Entity<ChatFeed>,
    messages: Vec<ChatMessage>,
) {
    for message in messages {
        feed.update(cx, |feed, cx| {
            feed.push(message);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

fn request_context_menu_ban(view: &Entity<ChatView>, vcx: &mut VisualTestContext) {
    view.update(vcx, |view, cx| {
        view.open_user_menu(
            gpui::point(gpui::px(0.0), gpui::px(0.0)),
            ViewerTarget {
                platform: PlatformId::Twitch,
                name: "spammer".to_owned(),
                viewer_id: Some("42".to_owned()),
            },
            Some("m1".to_owned()),
            cx,
        );
        view.ctx_choose_duration(cx);
        view.moderation.update(cx, |moderation, cx| {
            moderation.pick_duration(DurationPick::Permanent, cx)
        });
    });
}

fn ban_pending(view: &Entity<ChatView>, vcx: &mut VisualTestContext) -> bool {
    view.read_with(vcx, |view, cx| {
        view.moderation.read(cx).pending_ban.get().is_some()
    })
}

fn toast_count(vcx: &mut VisualTestContext) -> usize {
    vcx.update(|_, cx| cx.global::<Toasts>().items().len())
}

pub(super) fn chat_states(entries: &[(IntegrationId, LifecycleState)]) -> LifecycleStates {
    entries
        .iter()
        .map(|(integration, state)| (integration.clone(), state.clone()))
        .collect()
}

fn offered(cx: &mut TestAppContext, view: &Entity<ChatView>) -> [bool; 4] {
    view.read_with(cx, |view, cx| {
        [
            PlatformFilter::All,
            PlatformFilter::Single(PlatformId::Twitch),
            PlatformFilter::Single(PlatformId::YouTube),
            PlatformFilter::Single(PlatformId::Kick),
        ]
        .map(|filter| view.filter_offered(filter, cx))
    })
}

fn filtering_kick(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
) -> (Entity<IntegrationLifecycle>, Entity<ChatView>) {
    let lifecycle = cx.new(|_| {
        IntegrationLifecycle::new(chat_states(&[
            (PlatformId::Twitch.integration_id(), LifecycleState::Running),
            (PlatformId::Kick.integration_id(), LifecycleState::Running),
        ]))
    });
    let (_feed, view) = mount_gated(cx, rt, Some(lifecycle.clone()), MockChatHistoryRepo::new());
    view.update(cx, |view, cx| {
        view.timeline.update(cx, |timeline, cx| {
            timeline.set_platform_filter(PlatformFilter::Single(PlatformId::Kick), cx)
        })
    });
    (lifecycle, view)
}

fn drawer_avatar_color(username: &str) -> gpui::Rgba {
    let activity = crate::chat_feed::AuthorActivity {
        name: username.to_owned().into(),
        message_count: 1,
        last_seq: 0,
        role: None,
        last_received_at: OffsetDateTime::from_unix_timestamp(0).unwrap(),
    };
    crate::chat_drawer::summary_from_activity(
        &crate::chat_author::AuthorKey::by_name(PlatformId::Twitch, username),
        &activity,
        1,
        &FORGE_DEFAULT,
    )
    .avatar_color
}

struct DrawerRig<'a> {
    view: Entity<ChatView>,
    vcx: &'a mut VisualTestContext,
}

const NEWEST: &str = "ada";
const MIDDLE: &str = "ben";
const OLDEST: &str = "cy";

impl<'a> DrawerRig<'a> {
    fn mount(cx: &'a mut TestAppContext, rt: &tokio::runtime::Runtime) -> Self {
        let (view, vcx) = mount_in_window(cx, rt, MockVoiceAliasRepo::new());
        vcx.update(|_, cx| forge_ui_base::register_key_bindings(cx));
        let feed = view.read_with(vcx, |view, cx| view.timeline.read(cx).feed.clone());
        push_each(
            vcx,
            &feed,
            [(OLDEST, 1), (MIDDLE, 2), (NEWEST, 3)]
                .into_iter()
                .map(|(name, unix)| line_by(&Self::key(name), unix))
                .collect(),
        );
        let focus = view.read_with(vcx, |view, cx| {
            view.drawer.read(cx).drawer_list_keys.focus().clone()
        });
        vcx.update(|window, cx| window.focus(&focus, cx));
        vcx.run_until_parked();
        Self { view, vcx }
    }

    fn key(name: &str) -> AuthorKey {
        AuthorKey::by_viewer_id(PlatformId::Kick, name)
    }

    fn press(&mut self, keys: &str) {
        self.vcx.simulate_keystrokes(keys);
        self.vcx.run_until_parked();
    }

    fn search(&mut self, query: &str) {
        let changed = forge_components::InputEvent::Changed(query.to_owned().into());
        self.view.update(self.vcx, |view, cx| {
            let field = view.drawer.read(cx).drawer_search.field().clone();
            view.drawer.update(cx, |drawer, cx| {
                drawer.on_drawer_search_event(field, &changed, cx)
            });
        });
        self.vcx.run_until_parked();
    }

    fn selected(&mut self) -> Option<AuthorKey> {
        self.view.read_with(self.vcx, |view, cx| {
            view.drawer.read(cx).selected_viewer.clone()
        })
    }

    fn add_viewer(&mut self, name: &str, unix: i64) {
        let feed = self
            .view
            .read_with(self.vcx, |view, cx| view.timeline.read(cx).feed.clone());
        push_each(self.vcx, &feed, vec![line_by(&Self::key(name), unix)]);
    }

    fn click_row(&mut self, position: usize) {
        let (bounds, row_height) = self.view.read_with(self.vcx, |view, cx| {
            let scroll = view.drawer.read(cx).drawer_list_scroll.0.borrow();
            let contents = scroll.last_item_size.unwrap().contents;
            let rows = view.drawer.read(cx).drawer_keys.len() as f32;
            (scroll.base_handle.bounds(), contents.height / rows)
        });
        let row_center = gpui::point(
            bounds.center().x,
            bounds.top() + row_height * (position as f32 + 0.5),
        );
        self.vcx.simulate_click(row_center, gpui::Modifiers::none());
        self.vcx.run_until_parked();
    }

    fn at(&mut self, name: &str) -> bool {
        self.view.read_with(self.vcx, |view, cx| {
            view.drawer
                .read(cx)
                .drawer_list_keys
                .is_at(&Self::key(name))
        })
    }
}

#[derive(Clone, Copy)]
enum ExternalOpen {
    Card,
    Whisper,
}

fn keyboard_opened_user_menu<'a>(
    cx: &'a mut TestAppContext,
    rt: &tokio::runtime::Runtime,
) -> (Entity<ChatView>, &'a mut VisualTestContext) {
    let (view, vcx) = mount_under_root(cx, rt, |view, _| view);
    let feed = view.read_with(vcx, |view, cx| view.timeline.read(cx).feed.clone());
    let mut said = message(1, false);
    said.author_id = Some("42".into());
    feed.update(vcx, |feed, cx| {
        feed.push(said);
        cx.notify();
    });
    pump(rt);
    crate::test_support::settle_focus(vcx);
    crate::test_support::click_outside_the_list(vcx);
    vcx.simulate_keystrokes("down shift-f10");
    (view, vcx)
}

type SentConfigs = Arc<Mutex<Vec<SubActionConfig>>>;

fn twitch_reply(parent_message_id: &str, message: &str) -> ViewerStep {
    reply_step(PlatformId::Twitch, parent_message_id, message).expect("Twitch replies to messages")
}

fn twitch_reply_kind() -> &'static str {
    twitch_reply("", "").kind_id
}

struct RecordingReply {
    sent: SentConfigs,
}

impl StepCatalogEntry for RecordingReply {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        twitch_reply_kind()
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
impl SubActionRunner for RecordingReply {
    fn id(&self) -> &str {
        twitch_reply_kind()
    }
    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }
    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }
    fn validate_config(&self, _: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }
    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        self.sent
            .lock()
            .expect("the sent list is not poisoned")
            .push(config.clone());
        (
            StepTimer::start(ctx, twitch_reply_kind()).finish(SubActionOutcome::Success),
            None,
        )
    }
}

fn reply_recording_engine(sent: SentConfigs) -> ActionEngineHandle {
    let mut registry = SubActionRegistry::new();
    registry
        .register(Box::new(RecordingReply { sent }))
        .expect("one runner in a fresh registry");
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

struct FeedRig<'a> {
    view: Entity<ChatView>,
    vcx: &'a mut VisualTestContext,
}

impl<'a> FeedRig<'a> {
    const FIRST: &'static str = "ada";
    const SECOND: &'static str = "bob";
    const THIRD: &'static str = "cyd";

    fn mount(cx: &'a mut TestAppContext, rt: &tokio::runtime::Runtime) -> Self {
        let (view, vcx) = mount_in_window(cx, rt, MockVoiceAliasRepo::new());
        vcx.update(|_, cx| forge_ui_base::register_key_bindings(cx));
        let feed = view.read_with(vcx, |view, cx| view.timeline.read(cx).feed.clone());
        push_each(
            vcx,
            &feed,
            [Self::FIRST, Self::SECOND, Self::THIRD]
                .into_iter()
                .zip(1..)
                .map(|(name, unix)| line_by(&Self::key(name), unix))
                .collect(),
        );
        let focus = view.read_with(vcx, |view, cx| {
            view.timeline.read(cx).feed_keys.focus().clone()
        });
        vcx.update(|window, cx| window.focus(&focus, cx));
        vcx.run_until_parked();
        Self { view, vcx }
    }

    fn key(name: &str) -> AuthorKey {
        AuthorKey::by_viewer_id(PlatformId::Twitch, name)
    }

    fn press(&mut self, keys: &str) {
        self.vcx.simulate_keystrokes(keys);
        self.vcx.run_until_parked();
    }

    fn cursor_row(&mut self) -> Option<usize> {
        self.view.read_with(self.vcx, |view, cx| {
            let timeline = view.timeline.read(cx);
            let seq = *timeline.feed_keys.current()?;
            timeline.visible.iter().position(|row| *row == seq)
        })
    }
}

fn cursor_on_second_then_two_arrive<'a>(
    cx: &'a mut TestAppContext,
    rt: &tokio::runtime::Runtime,
) -> FeedRig<'a> {
    let mut rig = FeedRig::mount(cx, rt);
    rig.press("up up");
    let feed = rig
        .view
        .read_with(rig.vcx, |view, cx| view.timeline.read(cx).feed.clone());
    push_each(
        rig.vcx,
        &feed,
        vec![
            line_by(&FeedRig::key("dee"), 4),
            line_by(&FeedRig::key("eli"), 5),
        ],
    );
    rig
}

fn whisper_draft_for(
    view: &Entity<ChatView>,
    key: AuthorKey,
    draft: &str,
    vcx: &mut VisualTestContext,
) {
    view.update_in(vcx, |view, window, cx| {
        view.drawer.update(cx, |drawer, cx| {
            drawer.open_whisper(key, window, cx);
            drawer
                .whisper_input
                .update(cx, |input, cx| input.set_content(draft.to_owned(), cx));
        })
    });
    vcx.run_until_parked();
}

fn whisper_state(view: &Entity<ChatView>, vcx: &mut VisualTestContext) -> (bool, String) {
    view.read_with(vcx, |view, cx| {
        let drawer = view.drawer.read(cx);
        (
            drawer.whisper_open,
            drawer.whisper_input.read(cx).content().to_owned(),
        )
    })
}

mod viewer_count {
    use super::*;

    #[rstest]
    #[case::same_moment(vec![stored_viewer(PlatformId::Twitch, "42", 100)], true)]
    #[case::row_is_newer(vec![stored_viewer(PlatformId::Twitch, "42", 101)], true)]
    #[case::row_is_older(vec![stored_viewer(PlatformId::Twitch, "42", 99)], false)]
    #[case::other_platform(vec![stored_viewer(PlatformId::Kick, "42", 100)], false)]
    #[case::other_viewer(vec![stored_viewer(PlatformId::Twitch, "7", 100)], false)]
    #[case::not_stored_yet(Vec::new(), false)]
    fn note_refreshed_records_only_author_whose_stored_row_caught_up(
        #[case] viewers: Vec<Viewer>,
        #[case] caught_up: bool,
    ) {
        let twitch = AuthorKey::by_viewer_id(PlatformId::Twitch, "42");
        let mut refreshed = HashMap::new();

        note_refreshed(
            vec![StaleViewer {
                key: twitch.clone(),
                seen_at: at(100),
            }],
            &viewers,
            &mut refreshed,
        );

        assert_eq!(refreshed.get(&twitch).copied(), caught_up.then(|| at(100)));
    }

    #[test]
    fn note_refreshed_skips_author_without_stored_identity() {
        let by_name = AuthorKey::by_name(PlatformId::Kick, "ann");
        let mut refreshed = HashMap::new();

        note_refreshed(
            vec![StaleViewer {
                key: by_name,
                seen_at: at(100),
            }],
            &[stored_viewer(PlatformId::Kick, "ann", 200)],
            &mut refreshed,
        );

        assert!(refreshed.is_empty());
    }

    #[tokio::test]
    async fn read_viewers_keeps_only_found_rows() {
        let mut repo = MockViewerRepo::new();
        repo.expect_get()
            .returning(|platform, id| Ok((id == "known").then(|| stored_viewer(platform, id, 1))));
        let authors = ["unknown", "known"].map(|id| ChatAuthorKey {
            source: PlatformId::Twitch,
            author_id: id.to_owned(),
        });

        let found = read_viewers(&repo, &authors).await.unwrap();

        assert_eq!(found, vec![stored_viewer(PlatformId::Twitch, "known", 1)]);
    }

    #[tokio::test]
    async fn read_viewers_fails_whole_on_store_error() {
        let mut repo = MockViewerRepo::new();
        repo.expect_get().returning(|_, _| {
            Err(StorageError::Connection {
                reason: "database is locked".to_owned(),
            })
        });
        let author = ChatAuthorKey {
            source: PlatformId::Twitch,
            author_id: "42".to_owned(),
        };

        assert!(read_viewers(&repo, &[author]).await.is_err());
    }

    #[rstest]
    #[case::unseen(&[100], None, Some(100))]
    #[case::refreshed(&[100], Some(100), None)]
    #[case::spoke_again(&[100, 200], Some(100), Some(200))]
    fn author_is_stale_until_refreshed_at_newest_line(
        #[case] lines: &[i64],
        #[case] refreshed_at: Option<i64>,
        #[case] stale_at: Option<i64>,
    ) {
        let mut cx = TestAppContext::single();
        let cx = &mut cx;
        install_presentation(cx);
        let rt = runtime();
        let (feed, view) = mount(cx, &rt);
        let author = AuthorKey::by_viewer_id(PlatformId::Twitch, "42");
        for unix in lines {
            feed.update(cx, |feed, _| feed.push(line_by(&author, *unix)));
        }
        let refreshed: HashMap<AuthorKey, OffsetDateTime> = refreshed_at
            .map(|unix| (author.clone(), at(unix)))
            .into_iter()
            .collect();

        assert_eq!(
            stale_keys(&view, &refreshed, cx),
            stale_at
                .map(|unix| (author.clone(), at(unix)))
                .into_iter()
                .collect::<Vec<_>>()
        );
    }

    #[gpui::test]
    fn name_only_author_is_never_looked_up(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let (feed, view) = mount(cx, &rt);
        let by_name = AuthorKey::by_name(PlatformId::Kick, "ann");
        feed.update(cx, |feed, _| feed.push(line_by(&by_name, 100)));

        assert_eq!(stale_keys(&view, &HashMap::new(), cx), Vec::new());
    }
}

mod context_menu {
    use super::*;

    #[gpui::test]
    fn ban_asks_confirmation_first(cx: &mut TestAppContext) {
        let rt = runtime();
        let (view, vcx) = mount_in_window(cx, &rt, MockVoiceAliasRepo::new());

        request_context_menu_ban(&view, vcx);

        assert!(ban_pending(&view, vcx));
    }

    #[gpui::test]
    fn cancelled_ban_sends_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let (view, vcx) = mount_in_window(cx, &rt, MockVoiceAliasRepo::new());
        request_context_menu_ban(&view, vcx);

        view.update(vcx, |view, cx| {
            view.moderation
                .update(cx, |moderation, cx| moderation.cancel_ban(cx))
        });
        pump(&rt);
        vcx.run_until_parked();

        assert_eq!((ban_pending(&view, vcx), toast_count(vcx)), (false, 0));
    }

    #[gpui::test]
    fn confirmed_ban_goes_out(cx: &mut TestAppContext) {
        let rt = runtime();
        let (view, vcx) = mount_in_window(cx, &rt, MockVoiceAliasRepo::new());
        request_context_menu_ban(&view, vcx);

        view.update(vcx, |view, cx| {
            view.moderation
                .update(cx, |moderation, cx| moderation.confirm_ban(cx))
        });
        pump_until(&rt, || {
            vcx.run_until_parked();
            vcx.update(|_, cx| !cx.global::<Toasts>().items().is_empty())
        });

        assert_eq!((ban_pending(&view, vcx), toast_count(vcx)), (false, 1));
    }
}

mod timeline {
    use super::*;

    #[gpui::test]
    fn unread_keeps_counting_past_feed_cap_while_scrolled_up(cx: &mut TestAppContext) {
        let rt = runtime();
        let (feed, view) = mount(cx, &rt);
        view.update(cx, |view, cx| {
            view.timeline
                .update(cx, |timeline, _| timeline.auto_scroll = false)
        });

        push_each(
            cx,
            &feed,
            (0..CAP + OVERFLOW).map(|ix| message(ix, false)).collect(),
        );

        assert_eq!(
            view.read_with(cx, |view, cx| view.timeline.read(cx).unread),
            CAP + OVERFLOW
        );
    }

    #[gpui::test]
    fn visible_rows_follow_eviction_under_active_filter(cx: &mut TestAppContext) {
        let rt = runtime();
        let (feed, view) = mount(cx, &rt);
        view.update(cx, |view, cx| {
            view.timeline.update(cx, |timeline, cx| {
                timeline.hide_bots = true;
                timeline.reset_chat_list(cx);
            });
        });

        let total = CAP + OVERFLOW;
        push_each(
            cx,
            &feed,
            (0..total).map(|ix| message(ix, ix % 2 == 1)).collect(),
        );

        let start = (total - CAP) as u64;
        let expected: Vec<u64> = (start..total as u64).filter(|seq| seq % 2 == 0).collect();
        let (visible, list_len) = view.read_with(cx, |view, cx| {
            let timeline = view.timeline.read(cx);
            (
                timeline.visible.iter().copied().collect::<Vec<u64>>(),
                timeline.chat_list.item_count(),
            )
        });
        assert_eq!(visible, expected);
        assert_eq!(list_len, expected.len());
    }
}

mod platform_filter {
    use super::*;

    #[gpui::test]
    fn every_filter_offered_without_lifecycle(cx: &mut TestAppContext) {
        let rt = runtime();
        let (_feed, view) = mount(cx, &rt);

        assert_eq!(offered(cx, &view), [true; 4]);
    }

    #[gpui::test]
    fn offered_only_for_platforms_kept_on(cx: &mut TestAppContext) {
        let rt = runtime();
        let lifecycle = cx.new(|_| {
            IntegrationLifecycle::new(chat_states(&[
                (PlatformId::Twitch.integration_id(), LifecycleState::Running),
                (
                    PlatformId::YouTube.integration_id(),
                    LifecycleState::Failed(crate::test_support::start_failure("quota")),
                ),
                (PlatformId::Kick.integration_id(), LifecycleState::Disabled),
            ]))
        });
        let (_feed, view) = mount_gated(cx, &rt, Some(lifecycle), MockChatHistoryRepo::new());

        assert_eq!(offered(cx, &view), [true, true, true, false]);
    }

    #[rstest]
    #[case::filtered_platform_resets_to_all(
        LifecycleState::Running,
        LifecycleState::Stopping,
        PlatformFilter::All
    )]
    #[case::other_platform_keeps_filter(
        LifecycleState::Disabled,
        LifecycleState::Running,
        PlatformFilter::Single(PlatformId::Kick)
    )]
    fn switching_off_platform_decides_active_filter(
        #[case] twitch: LifecycleState,
        #[case] kick: LifecycleState,
        #[case] expected: PlatformFilter,
    ) {
        let mut cx = TestAppContext::single();
        let cx = &mut cx;
        let rt = runtime();
        let (lifecycle, view) = filtering_kick(cx, &rt);

        switch_lifecycle(
            cx,
            &lifecycle,
            chat_states(&[
                (PlatformId::Twitch.integration_id(), twitch),
                (PlatformId::Kick.integration_id(), kick),
            ]),
        );

        assert!(
            view.read_with(cx, |view, cx| view.timeline.read(cx).platform_filter
                == expected)
        );
    }
}

mod username_color {
    use super::*;

    #[rstest]
    #[case::single_letter("a")]
    #[case::two_letters("ab")]
    #[case::reversed_letters("ba")]
    #[case::mixed_case("Alice")]
    #[case::underscores("xX_gamer_Xx")]
    #[case::digits("user42")]
    #[case::cyrillic("\u{41a}\u{456}\u{442}")]
    #[case::long_name("streamer_fan_2026")]
    fn without_platform_color_matches_drawer_avatar(#[case] name: &str) {
        let msg = ChatMessage {
            username: name.into(),
            ..message(0, false)
        };

        assert_eq!(
            ChatTimeline::username_color(&msg, &FORGE_DEFAULT),
            drawer_avatar_color(name)
        );
    }

    #[test]
    fn platform_sent_color_wins_over_hashed_accent() {
        let sent = gpui::rgba(0x12345678);
        let msg = ChatMessage {
            username: "bob".into(),
            author_color: Some(sent),
            ..message(0, false)
        };

        assert_eq!(ChatTimeline::username_color(&msg, &FORGE_DEFAULT), sent);
    }
}

mod drawer_keyboard {
    use super::*;

    #[gpui::test]
    fn arrows_walk_rows_newest_first_without_selecting(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = DrawerRig::mount(cx, &rt);

        rig.press("down down");

        assert_eq!((rig.at(MIDDLE), rig.selected()), (true, None));
    }

    #[gpui::test]
    fn enter_selects_cursor_row(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = DrawerRig::mount(cx, &rt);
        rig.press("down down");

        rig.press("enter");

        assert_eq!(rig.selected(), Some(DrawerRig::key(MIDDLE)));
    }

    #[gpui::test]
    fn search_hiding_cursor_row_leaves_enter_selecting_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = DrawerRig::mount(cx, &rt);
        rig.press("down");

        rig.search(OLDEST);
        rig.press("enter");

        assert_eq!(rig.selected(), None);
    }

    #[gpui::test]
    fn search_hiding_cursor_row_restarts_arrows_at_first_match(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = DrawerRig::mount(cx, &rt);
        rig.press("down");

        rig.search(OLDEST);
        rig.press("down");

        assert!(rig.at(OLDEST));
    }

    #[gpui::test]
    fn arrows_continue_from_clicked_viewer(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = DrawerRig::mount(cx, &rt);
        rig.press("down");

        rig.click_row(1);
        rig.press("down");

        assert!(rig.at(OLDEST));
    }

    #[gpui::test]
    fn enter_after_click_keeps_clicked_viewer(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = DrawerRig::mount(cx, &rt);
        rig.press("down");

        rig.click_row(1);
        rig.press("enter");

        assert_eq!(rig.selected(), Some(DrawerRig::key(MIDDLE)));
    }

    #[rstest]
    #[case::card(ExternalOpen::Card)]
    #[case::whisper(ExternalOpen::Whisper)]
    fn opening_viewer_from_outside_list_moves_cursor_onto_them(#[case] how: ExternalOpen) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let mut rig = DrawerRig::mount(&mut cx, &rt);
        rig.press("down");

        rig.view.update_in(rig.vcx, |view, window, cx| {
            let key = DrawerRig::key(MIDDLE);
            view.drawer.update(cx, |drawer, cx| match how {
                ExternalOpen::Card => drawer.open_viewer(key, cx),
                ExternalOpen::Whisper => drawer.open_whisper(key, window, cx),
            })
        });
        rig.vcx.run_until_parked();

        assert!(rig.at(MIDDLE));
    }

    #[gpui::test]
    fn hidden_cursor_row_hands_arrows_to_visible_selected_viewer(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = DrawerRig::mount(cx, &rt);
        rig.add_viewer("bea", 4);
        rig.click_row(2);
        rig.press("down");

        rig.search("be");
        rig.press("up");

        assert!(rig.at("bea"));
    }
}

mod user_menu {
    use super::*;

    #[gpui::test]
    fn keyboard_opens_on_drawer_cursor(cx: &mut TestAppContext) {
        let rt = runtime();

        let (view, vcx) = keyboard_opened_user_menu(cx, &rt);

        let opened = view.read_with(vcx, |view, _| {
            view.reply_menu
                .user_menu
                .as_ref()
                .map(|menu| (menu.viewer.name.clone(), menu.message_id.clone()))
        });
        assert_eq!(opened, Some(("user1".to_owned(), Some("m1".to_owned()))));
    }

    #[gpui::test]
    fn keyboard_reply_targets_cursor_message(cx: &mut TestAppContext) {
        let rt = runtime();
        let (view, vcx) = keyboard_opened_user_menu(cx, &rt);

        crate::test_support::settle_focus(vcx);
        vcx.simulate_keystrokes("down enter");
        crate::test_support::settle_focus(vcx);

        let reply = view.read_with(vcx, |view, _| {
            view.reply_menu
                .reply_target
                .as_ref()
                .map(|target| target.message_id.clone())
        });
        assert_eq!(reply, Some("m1".to_owned()));
    }
}

mod reply {
    use super::*;

    #[gpui::test]
    fn submit_runs_reply_step_with_typed_text_under_parent(cx: &mut TestAppContext) {
        let rt = runtime();
        let (view, vcx) = mount_in_window(cx, &rt, MockVoiceAliasRepo::new());
        let sent = SentConfigs::default();
        let engine = {
            let _enter = rt.enter();
            reply_recording_engine(Arc::clone(&sent))
        };
        view.update(vcx, |view, cx| {
            view.moderation
                .update(cx, |moderation, _| moderation.action_engine = engine);
            view.open_user_menu(
                gpui::point(gpui::px(0.0), gpui::px(0.0)),
                ViewerTarget {
                    platform: PlatformId::Twitch,
                    name: "chatter".to_owned(),
                    viewer_id: Some("42".to_owned()),
                },
                Some("parent-7".to_owned()),
                cx,
            );
        });
        vcx.update(|window, cx| view.update(cx, |view, cx| view.open_reply(window, cx)));

        view.update(vcx, |view, cx| {
            let input = view.reply_menu.reply_input.clone();
            input.update(cx, |input, cx| input.set_content("  hello there ", cx));
            view.on_reply_event(input, &InputEvent::Submitted("".into()), cx);
        });
        pump_until(&rt, || {
            vcx.run_until_parked();
            vcx.update(|_, cx| !cx.global::<Toasts>().items().is_empty())
        });

        let expected = twitch_reply("parent-7", "hello there").config;
        assert_eq!(
            *sent.lock().expect("the sent list is not poisoned"),
            vec![expected]
        );
    }

    #[gpui::test]
    fn viewer_without_message_on_screen_gets_no_reply_entry(cx: &mut TestAppContext) {
        let rt = runtime();
        let (view, vcx) = mount_in_window(cx, &rt, MockVoiceAliasRepo::new());
        let opened = |vcx: &mut VisualTestContext| {
            view.update(vcx, |view, cx| {
                view.open_user_menu(
                    gpui::point(gpui::px(0.0), gpui::px(0.0)),
                    ViewerTarget {
                        platform: PlatformId::Twitch,
                        name: "quiet".to_owned(),
                        viewer_id: Some("7".to_owned()),
                    },
                    None,
                    cx,
                );
            });
        };

        opened(vcx);
        vcx.update(|window, cx| view.update(cx, |view, cx| view.open_reply(window, cx)));

        assert!(view.read_with(vcx, |view, _| view.reply_menu.reply_target.is_none()));
    }
}

mod feed_keyboard {
    use super::*;

    #[rstest]
    #[case::first_up_lands_on_newest("up", Some(2))]
    #[case::up_walks_older("up up up up", Some(0))]
    #[case::down_walks_newer("up up up up down", Some(1))]
    #[case::down_without_cursor_lands_on_newest("down", Some(2))]
    fn arrows_move_cursor(#[case] keys: &str, #[case] row: Option<usize>) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let mut rig = FeedRig::mount(&mut cx, &rt);

        rig.press(keys);

        assert_eq!(rig.cursor_row(), row);
    }

    #[rstest]
    #[case::opens_cursor_viewer("up up enter", Some(FeedRig::key(FeedRig::SECOND)))]
    #[case::without_cursor_opens_nothing("enter", None)]
    fn enter_opens_cursor_row_viewer(#[case] keys: &str, #[case] expected: Option<AuthorKey>) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let mut rig = FeedRig::mount(&mut cx, &rt);

        rig.press(keys);

        let selected = rig.view.read_with(rig.vcx, |view, cx| {
            view.drawer.read(cx).selected_viewer.clone()
        });
        assert_eq!(selected, expected);
    }

    #[gpui::test]
    fn cursor_stays_on_its_message_while_messages_arrive(cx: &mut TestAppContext) {
        let rt = runtime();

        let mut rig = cursor_on_second_then_two_arrive(cx, &rt);

        assert_eq!(rig.cursor_row(), Some(1));
    }

    #[gpui::test]
    fn cursor_freezes_following_counting_arrivals_unread(cx: &mut TestAppContext) {
        let rt = runtime();

        let rig = cursor_on_second_then_two_arrive(cx, &rt);

        let (following, unread) = rig.view.read_with(rig.vcx, |view, cx| {
            let timeline = view.timeline.read(cx);
            (timeline.auto_scroll, timeline.unread)
        });
        assert_eq!((following, unread), (false, 2));
    }

    #[gpui::test]
    fn jump_to_latest_drops_cursor(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = FeedRig::mount(cx, &rt);
        rig.press("up");

        rig.view.update(rig.vcx, |view, cx| {
            view.timeline
                .update(cx, |timeline, cx| timeline.jump_to_latest(cx))
        });

        assert_eq!(rig.cursor_row(), None);
    }

    #[gpui::test]
    fn filtered_out_cursor_row_activates_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let mut rig = FeedRig::mount(cx, &rt);
        rig.press("up");

        rig.view.update(rig.vcx, |view, cx| {
            view.timeline.update(cx, |timeline, cx| {
                timeline.set_platform_filter(PlatformFilter::Single(PlatformId::Kick), cx)
            })
        });
        rig.press("enter");

        let selected = rig.view.read_with(rig.vcx, |view, cx| {
            view.drawer.read(cx).selected_viewer.clone()
        });
        assert_eq!(selected, None);
    }
}

mod whisper {
    use super::*;

    #[rstest]
    #[case::other_viewer_drops_draft("2", (false, String::new()))]
    #[case::same_viewer_keeps_draft("1", (true, "see you".to_owned()))]
    fn reselecting_viewer_decides_draft(#[case] next: &str, #[case] expected: (bool, String)) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let (view, vcx) = mount_in_window(&mut cx, &rt, MockVoiceAliasRepo::new());
        whisper_draft_for(
            &view,
            AuthorKey::by_viewer_id(PlatformId::Twitch, "1"),
            "see you",
            vcx,
        );

        view.update(vcx, |view, cx| {
            view.drawer.update(cx, |drawer, cx| {
                drawer.open_viewer(AuthorKey::by_viewer_id(PlatformId::Twitch, next), cx)
            })
        });
        vcx.run_until_parked();

        assert_eq!(whisper_state(&view, vcx), expected);
    }

    #[rstest]
    #[case::same_viewer("1")]
    #[case::other_viewer("2")]
    fn opening_starts_open_with_empty_draft(#[case] next: &str) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let (view, vcx) = mount_in_window(&mut cx, &rt, MockVoiceAliasRepo::new());
        whisper_draft_for(
            &view,
            AuthorKey::by_viewer_id(PlatformId::Twitch, "1"),
            "see you",
            vcx,
        );

        view.update_in(vcx, |view, window, cx| {
            view.drawer.update(cx, |drawer, cx| {
                drawer.open_whisper(
                    AuthorKey::by_viewer_id(PlatformId::Twitch, next),
                    window,
                    cx,
                )
            })
        });
        vcx.run_until_parked();

        assert_eq!(whisper_state(&view, vcx), (true, String::new()));
    }
}
