use super::duration_choice::offers_duration_choice;
use super::restrictions::RestrictionLift;
use super::viewer_actions::{ViewerAction, ViewerTarget};
use super::{ChatView, UserMenuTarget};
use forge_components::{
    ForgePalette, Icon, MenuEntry, MenuItem, context_menu, menu_divider, menu_header, menu_item, tr,
};
use forge_host::integration_catalog::chat_limits;
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Pixels, Point, SharedString, Window,
    prelude::*,
};

impl ChatView {
    pub(super) fn open_user_menu(
        &mut self,
        position: Point<Pixels>,
        viewer: ViewerTarget,
        message_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.reply_menu.user_menu = Some(UserMenuTarget {
            position,
            viewer,
            message_id,
        });
        cx.notify();
    }

    fn close_user_menu(&mut self, cx: &mut Context<Self>) {
        if self.reply_menu.user_menu.is_some() {
            self.reply_menu.user_menu = None;
            cx.notify();
        }
    }

    pub(super) fn ctx_choose_duration(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.reply_menu.user_menu.take() else {
            cx.notify();
            return;
        };
        self.moderation.update(cx, |moderation, cx| {
            moderation.request_duration(target.viewer, target.position, cx);
        });
        cx.notify();
    }

    fn ctx_lift(&mut self, lift: RestrictionLift, cx: &mut Context<Self>) {
        let Some(target) = self.reply_menu.user_menu.take() else {
            cx.notify();
            return;
        };
        self.moderation.update(cx, |moderation, cx| {
            moderation.lift_viewer(&target.viewer, lift, cx);
        });
        cx.notify();
    }

    pub(super) fn render_user_menu(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let target = self.reply_menu.user_menu.as_ref()?;
        let position = target.position;
        let viewer = &target.viewer;
        let can_reply =
            chat_limits(viewer.platform).replies_to_messages && target.message_id.is_some();
        let view = cx.entity();

        let mut items = vec![menu_header(SharedString::from(viewer.name.clone()))];
        if can_reply {
            items.push(
                menu_item(
                    "chat-ctx-reply",
                    tr!("chat_reply"),
                    cx.listener(|this, _: &ClickEvent, window, cx| this.open_reply(window, cx)),
                )
                .icon(Icon::MessageCircle)
                .into(),
            );
        }
        let mut moderation_items: Vec<MenuItem> = Vec::new();
        if offers_duration_choice(viewer) {
            moderation_items.push(
                menu_item(
                    "chat-ctx-duration",
                    tr!("chat_timeout_or_ban"),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.ctx_choose_duration(cx)),
                )
                .icon(Icon::Clock)
                .color(palette.warning)
                .into(),
            );
        }
        if let Some(lift) = self.lift_of(viewer, cx) {
            moderation_items.push(
                lift_menu_entry(
                    "chat-ctx-lift",
                    lift,
                    viewer,
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.ctx_lift(lift, cx)),
                )
                .into(),
            );
        }
        if can_reply && !moderation_items.is_empty() {
            items.push(menu_divider());
        }
        items.extend(moderation_items);

        Some(
            context_menu(position, palette)
                .items(items)
                .dismiss_on_escape(&self.reply_menu.menu_focus)
                .on_dismiss(move |_window, cx| {
                    view.update(cx, |this, cx| this.close_user_menu(cx));
                })
                .into_any_element(),
        )
    }
}

pub(super) fn lift_menu_entry(
    id: impl Into<ElementId>,
    lift: RestrictionLift,
    target: &ViewerTarget,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> MenuEntry {
    let entry = menu_item(id, lift.label(), on_click)
        .icon(lift.icon())
        .disabled(lift.refusal.is_some() || !target.supports(&ViewerAction::Unban));
    match lift.refusal_note() {
        Some(note) => entry.note(note),
        None => entry,
    }
}
