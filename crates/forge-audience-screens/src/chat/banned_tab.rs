use std::sync::Arc;

use forge_bus::EventBus;
use forge_components::{ForgePalette, Icon, segment, segmented, tr};
use gpui::{AnyElement, App, AppContext, ClickEvent, Context, Entity, IntoElement, Subscription};

use super::ChatView;
use super::banned_panel::{BannedPanel, BannedPanelEvent};
use super::restrictions::{IssuedRestriction, RestrictionLift, ViewerRestrictions};
use super::viewer_actions::ViewerTarget;
use crate::event_categories::EventCategories;
use forge_host::BuiltinRegistry;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum ChatTab {
    #[default]
    Feed,
    Banned,
}

pub(crate) struct BannedHost {
    tab: ChatTab,
    builtins: BuiltinRegistry,
    bus: Option<Arc<EventBus>>,
    catalog: EventCategories,
    panel: Option<Entity<BannedPanel>>,
    restrictions: Entity<ViewerRestrictions>,
    _panel_events: Option<Subscription>,
}

impl BannedHost {
    pub(crate) fn new(restrictions: Entity<ViewerRestrictions>) -> Self {
        Self {
            tab: ChatTab::default(),
            builtins: BuiltinRegistry::default(),
            bus: None,
            catalog: EventCategories::default(),
            panel: None,
            restrictions,
            _panel_events: None,
        }
    }

    pub(crate) fn panel(&self) -> Option<&Entity<BannedPanel>> {
        self.panel.as_ref().filter(|_| self.tab == ChatTab::Banned)
    }
}

impl ChatView {
    #[must_use]
    pub fn with_ban_list(
        mut self,
        builtins: BuiltinRegistry,
        bus: Arc<EventBus>,
        catalog: EventCategories,
        cx: &mut Context<Self>,
    ) -> Self {
        self.banned.builtins = builtins;
        self.banned.bus = Some(bus);
        self.banned.catalog = catalog;
        self.connect_restrictions(cx);
        self
    }

    pub(crate) fn connect_restrictions(&mut self, cx: &mut Context<Self>) {
        let (Some(bus), Some(lifecycle)) = (self.banned.bus.clone(), self.lifecycle.clone()) else {
            return;
        };
        let builtins = self.banned.builtins.clone();
        let catalog = self.banned.catalog.clone();
        self.banned.restrictions.update(cx, |restrictions, cx| {
            restrictions.connect(builtins, &bus, catalog, Some(lifecycle), cx)
        });
    }

    pub(crate) fn note_moderated(
        &mut self,
        target: &ViewerTarget,
        issued: IssuedRestriction,
        cx: &mut Context<Self>,
    ) {
        self.banned.restrictions.update(cx, |restrictions, cx| {
            restrictions.record_issued(target, issued, cx)
        });
    }

    pub(crate) fn note_lifted(&mut self, target: &ViewerTarget, cx: &mut Context<Self>) {
        let Some(viewer_id) = target.viewer_id.clone() else {
            return;
        };
        let platform = target.platform;
        self.banned.restrictions.update(cx, |restrictions, cx| {
            restrictions.apply_unbanned(platform, &viewer_id, cx)
        });
        if let Some(panel) = &self.banned.panel {
            panel.update(cx, |panel, cx| {
                panel.apply_unban(platform, &viewer_id, Ok(()), cx)
            });
        }
    }

    pub(crate) fn lift_of(&self, target: &ViewerTarget, cx: &App) -> Option<RestrictionLift> {
        self.banned.restrictions.read(cx).lift_of(target)
    }

    fn on_banned_panel_event(
        &mut self,
        _panel: Entity<BannedPanel>,
        event: &BannedPanelEvent,
        cx: &mut Context<Self>,
    ) {
        self.banned
            .restrictions
            .update(cx, |restrictions, cx| match event {
                BannedPanelEvent::Listed {
                    platform,
                    since,
                    restricted,
                    complete,
                } => restrictions.apply_listing(*platform, *since, restricted, *complete, cx),
                BannedPanelEvent::Unbanned {
                    platform,
                    viewer_id,
                } => restrictions.apply_unbanned(*platform, viewer_id, cx),
            });
    }

    fn set_tab(&mut self, tab: ChatTab, cx: &mut Context<Self>) {
        self.banned.tab = tab;
        if let Some(panel) = &self.banned.panel {
            panel.update(cx, |panel, cx| {
                panel.set_visible(tab == ChatTab::Banned, cx)
            });
        } else if tab == ChatTab::Banned {
            let builtins = self.banned.builtins.clone();
            let lifecycle = self.lifecycle.clone();
            let bus = self.banned.bus.clone();
            let catalog = self.banned.catalog.clone();
            let rt_handle = self.services.rt_handle.clone();
            let action_engine = self.services.action_engine.clone();
            let restrictions = self.banned.restrictions.clone();
            let panel = cx.new(|cx| {
                BannedPanel::new(
                    builtins,
                    lifecycle,
                    bus,
                    catalog,
                    rt_handle,
                    action_engine,
                    cx,
                )
                .with_restrictions(restrictions, cx)
            });
            self.banned._panel_events = Some(cx.subscribe(&panel, Self::on_banned_panel_event));
            self.banned.panel = Some(panel);
        }
        cx.notify();
    }

    pub(super) fn render_tabs(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let active = self.banned.tab;
        segmented(
            vec![
                segment(
                    "chat-tab-feed",
                    tr!("chat_tab_feed"),
                    active == ChatTab::Feed,
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.set_tab(ChatTab::Feed, cx);
                        let focus = this.drawer.read(cx).list_focus();
                        window.focus(&focus, cx);
                    }),
                )
                .icon(Icon::MessageCircle),
                segment(
                    "chat-tab-banned",
                    tr!("chat_tab_banned"),
                    active == ChatTab::Banned,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.set_tab(ChatTab::Banned, cx)),
                )
                .icon(Icon::Ban),
            ],
            palette,
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use forge_bus::EventBus;
    use forge_events::{Event, EventSource};
    use forge_registry::SubActionRegistry;
    use forge_storage::MockChatHistoryRepo;

    use forge_types::PlatformId;
    use forge_types::SubActionOutcome;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use rstest::rstest;

    use super::ChatTab;
    use crate::chat::ChatView;
    use crate::chat::banned_panel::tests::{
        FakeBans, ModerationRunner, engine_with, outcome, registry_with, settle, viewer_at_cursor,
    };
    use crate::chat::tests::{mount_gated, mount_under_root};
    use crate::chat::viewer_actions::ViewerTarget;
    use crate::test_support::{ClickArea, NullEventLogRepo, click_until, runtime};
    use forge_components::{DurationPick, Toasts};
    use forge_platform_core::{BanDuration, UnbanAbility, ViewerRestriction};

    const PAST_ANY_RELIST_DEBOUNCE: Duration = Duration::from_secs(10);

    fn mount_with_bans(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        source: &Arc<FakeBans>,
    ) -> Entity<ChatView> {
        mount_with_bans_on(
            cx,
            rt,
            source,
            EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
        )
    }

    fn mount_with_bans_on(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        source: &Arc<FakeBans>,
        bus: Arc<EventBus>,
    ) -> Entity<ChatView> {
        let (_feed, view) = mount_gated(cx, rt, None, MockChatHistoryRepo::new());
        let builtins = registry_with(&[(
            PlatformId::Twitch.integration_id(),
            Some(Arc::clone(source)),
        )]);
        view.update(cx, |view, _| {
            view.banned.builtins = builtins;
            view.banned.bus = Some(bus);
            view.banned.catalog = crate::test_support::platform_event_catalog();
        });
        view
    }

    fn show(cx: &mut TestAppContext, view: &Entity<ChatView>, tab: ChatTab) {
        view.update(cx, |view, cx| view.set_tab(tab, cx));
    }

    fn panel_shown(cx: &mut TestAppContext, view: &Entity<ChatView>) -> bool {
        view.read_with(cx, |view, _| view.banned.panel().is_some())
    }

    const TWITCH_BAN: &str = "twitch.moderation.ban_user";
    const YOUTUBE_BAN: &str = "youtube.moderation.ban_user";
    const KICK_BAN: &str = "kick.moderation.ban";
    const KICK_TIMEOUT: &str = "kick.moderation.timeout";

    struct Moderated {
        view: Entity<ChatView>,
        twitch: Arc<FakeBans>,
        youtube: Arc<FakeBans>,
        kick: Arc<FakeBans>,
    }

    fn moderated_view(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        outcome: SubActionOutcome,
    ) -> Moderated {
        let _enter = rt.enter();
        cx.update(|cx| cx.set_global(Toasts::new()));
        let twitch = FakeBans::answering(Vec::new());
        let youtube = FakeBans::answering(Vec::new());
        let kick = FakeBans::answering(Vec::new());
        let (_feed, view) = mount_gated(cx, rt, None, MockChatHistoryRepo::new());
        let mut registry = SubActionRegistry::new();
        for kind in [TWITCH_BAN, YOUTUBE_BAN, KICK_BAN, KICK_TIMEOUT] {
            registry
                .register(Box::new(ModerationRunner {
                    kind,
                    seen: Arc::default(),
                    outcome: outcome.clone(),
                }))
                .expect("distinct kinds");
        }
        let engine = engine_with(registry);
        let builtins = registry_with(&[
            (
                PlatformId::Twitch.integration_id(),
                Some(Arc::clone(&twitch)),
            ),
            (
                PlatformId::YouTube.integration_id(),
                Some(Arc::clone(&youtube)),
            ),
            (PlatformId::Kick.integration_id(), Some(Arc::clone(&kick))),
        ]);
        view.update(cx, |view, cx| {
            view.banned.builtins = builtins;
            view.banned.bus = Some(EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ));
            view.services.action_engine = engine.clone();
            view.moderation
                .update(cx, |moderation, _| moderation.action_engine = engine);
        });
        Moderated {
            view,
            twitch,
            youtube,
            kick,
        }
    }

    fn target(platform: PlatformId) -> ViewerTarget {
        ViewerTarget {
            platform,
            name: "viewer".to_owned(),
            viewer_id: Some("42".to_owned()),
        }
    }

    fn ban(cx: &mut TestAppContext, view: &Entity<ChatView>, platform: PlatformId) {
        view.update(cx, |view, cx| {
            view.moderation.update(cx, |moderation, cx| {
                moderation.ban_viewer(&target(platform), cx)
            })
        });
    }

    fn settle_past_debounce(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        settle(cx, rt);
        cx.executor().advance_clock(PAST_ANY_RELIST_DEBOUNCE);
        settle(cx, rt);
    }

    #[derive(Clone, Copy, Debug)]
    enum CardModeration {
        Ban(PlatformId),
        KickTimeout,
    }

    fn click_tab(vcx: &mut VisualTestContext, view: &Entity<ChatView>, tab: ChatTab) {
        let area = ClickArea {
            x: 40.0..500.0,
            y: 40.0..160.0,
            step_x: 12.0,
            step_y: 8.0,
        };
        assert!(click_until(vcx, &area, |vcx| {
            view.read_with(vcx, |view, _| view.banned.tab == tab)
        }));
    }

    fn stepped_viewer(vcx: &mut VisualTestContext, view: &Entity<ChatView>) -> Option<String> {
        vcx.simulate_keystrokes("down");
        let panel = view.read_with(vcx, |view, _| view.banned.panel().cloned());
        let panel = panel.expect("the banned tab is shown");
        viewer_at_cursor(vcx, &panel)
    }

    mod ban_list_fetch {
        use super::*;

        #[gpui::test]
        fn skipped_while_feed_tab_shown(cx: &mut TestAppContext) {
            let rt = runtime();
            let source = FakeBans::answering(Vec::new());
            let view = mount_with_bans(cx, &rt, &source);

            show(cx, &view, ChatTab::Feed);
            settle(cx, &rt);

            assert_eq!(source.calls(), 0);
            assert!(!panel_shown(cx, &view));
        }

        #[gpui::test]
        fn repeated_on_reopening_banned_tab(cx: &mut TestAppContext) {
            let rt = runtime();
            let source = FakeBans::answering(Vec::new());
            let view = mount_with_bans(cx, &rt, &source);

            show(cx, &view, ChatTab::Banned);
            settle(cx, &rt);
            assert_eq!(source.calls(), 1);

            show(cx, &view, ChatTab::Feed);
            assert!(!panel_shown(cx, &view));
            show(cx, &view, ChatTab::Banned);
            settle(cx, &rt);

            assert!(panel_shown(cx, &view));
            assert_eq!(source.calls(), 2);
        }

        #[gpui::test]
        fn skipped_for_ban_change_on_feed_tab(cx: &mut TestAppContext) {
            let rt = runtime();
            let source = FakeBans::answering(Vec::new());
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let view = mount_with_bans_on(cx, &rt, &source, Arc::clone(&bus));
            show(cx, &view, ChatTab::Banned);
            settle(cx, &rt);
            show(cx, &view, ChatTab::Feed);

            bus.publish(Event::new(
                EventSource::Twitch,
                "twitch.channel.ban",
                serde_json::Value::Null,
            ));
            settle(cx, &rt);
            cx.executor().advance_clock(PAST_ANY_RELIST_DEBOUNCE);
            settle(cx, &rt);

            assert_eq!(source.calls(), 1);
        }

        #[gpui::test]
        fn skipped_for_card_ban_before_tab_opened(cx: &mut TestAppContext) {
            let rt = runtime();
            let m = moderated_view(cx, &rt, SubActionOutcome::Success);

            ban(cx, &m.view, PlatformId::YouTube);
            ban(cx, &m.view, PlatformId::Kick);
            settle_past_debounce(cx, &rt);

            assert_eq!((m.youtube.calls(), m.kick.calls()), (0, 0));
            assert!(!panel_shown(cx, &m.view));
        }
    }

    mod card_moderation {
        use super::*;

        #[rstest]
        #[case::youtube_ban(CardModeration::Ban(PlatformId::YouTube))]
        #[case::twitch_ban(CardModeration::Ban(PlatformId::Twitch))]
        #[case::kick_timeout(CardModeration::KickTimeout)]
        fn never_relists_open_list_on_success(#[case] moderation: CardModeration) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let rt = runtime();
            let m = moderated_view(cx, &rt, SubActionOutcome::Success);
            show(cx, &m.view, ChatTab::Banned);
            settle(cx, &rt);

            match moderation {
                CardModeration::Ban(platform) => ban(cx, &m.view, platform),
                CardModeration::KickTimeout => m.view.update(cx, |view, cx| {
                    view.drawer.update(cx, |drawer, cx| {
                        drawer.choose_duration(target(PlatformId::Kick), gpui::Point::default(), cx)
                    });
                    view.moderation.update(cx, |moderation, cx| {
                        moderation.pick_duration(DurationPick::Seconds(600), cx)
                    });
                }),
            }
            settle_past_debounce(cx, &rt);

            assert_eq!(
                (m.twitch.calls(), m.youtube.calls(), m.kick.calls()),
                (1, 1, 1)
            );
        }

        #[rstest]
        #[case::success(SubActionOutcome::Success, true)]
        #[case::failure(
            SubActionOutcome::Failed(forge_types::VerbatimText::new("denied").into()),
            false
        )]
        fn marks_viewer_banned_only_on_success(
            #[case] outcome: SubActionOutcome,
            #[case] marked: bool,
        ) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let rt = runtime();
            let m = moderated_view(cx, &rt, outcome);
            let viewer = target(PlatformId::YouTube);

            ban(cx, &m.view, PlatformId::YouTube);
            settle(cx, &rt);

            assert_eq!(
                m.view
                    .read_with(cx, |view, cx| view.lift_of(&viewer, cx).is_some()),
                marked
            );
        }
    }

    mod keyboard {
        use super::*;

        #[gpui::test]
        fn arrows_reach_ban_list_each_time_tab_is_clicked_open(cx: &mut TestAppContext) {
            let rt = runtime();
            let source = FakeBans::answering(vec![outcome(&["1", "2"], None); 2]);
            let builtins = registry_with(&[(
                PlatformId::Twitch.integration_id(),
                Some(Arc::clone(&source)),
            )]);
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (view, vcx) = mount_under_root(cx, &rt, |view, cx| {
                view.with_ban_list(
                    builtins,
                    bus,
                    crate::test_support::platform_event_catalog(),
                    cx,
                )
            });

            click_tab(vcx, &view, ChatTab::Banned);
            settle(vcx, &rt);
            assert_eq!(stepped_viewer(vcx, &view).as_deref(), Some("1"));

            click_tab(vcx, &view, ChatTab::Feed);
            settle(vcx, &rt);
            click_tab(vcx, &view, ChatTab::Banned);
            settle(vcx, &rt);

            assert_eq!(stepped_viewer(vcx, &view).as_deref(), Some("2"));
        }
    }

    mod note_lifted {
        use super::*;

        #[gpui::test]
        fn clears_viewer_restriction(cx: &mut TestAppContext) {
            let rt = runtime();
            let (_feed, view) = mount_gated(cx, &rt, None, MockChatHistoryRepo::new());
            let viewer = target(PlatformId::Twitch);
            view.update(cx, |view, cx| {
                view.banned.restrictions.update(cx, |restrictions, cx| {
                    let ticket = restrictions.listing_ticket(PlatformId::Twitch);
                    restrictions.apply_listing(
                        PlatformId::Twitch,
                        ticket,
                        &[ViewerRestriction {
                            viewer_id: "42".to_owned(),
                            duration: BanDuration::Permanent,
                            unban: UnbanAbility::Allowed,
                        }],
                        false,
                        cx,
                    );
                })
            });
            let before = view.read_with(cx, |view, cx| view.lift_of(&viewer, cx).is_some());

            view.update(cx, |view, cx| view.note_lifted(&viewer, cx));

            assert_eq!(
                (
                    before,
                    view.read_with(cx, |view, cx| view.lift_of(&viewer, cx).is_some())
                ),
                (true, false)
            );
        }
    }
}
