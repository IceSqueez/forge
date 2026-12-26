use std::sync::Arc;

use forge_bus::EventBus;
use forge_components::{ForgePalette, Icon, segment, segmented, tr};
use gpui::{AnyElement, App, AppContext, ClickEvent, Context, Entity, IntoElement, Subscription};

use super::ChatView;
use super::banned_panel::{BannedPanel, BannedPanelEvent};
use super::restrictions::{IssuedRestriction, RestrictionLift, ViewerRestrictions};
use super::viewer_actions::ViewerTarget;
use crate::event_categories::EventCategories;
use forge_host::integrations::BuiltinRegistry;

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
