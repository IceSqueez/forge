use super::*;
use forge_components::{
    ForgePalette, Icon, MenuPlacement, PushToast, Spacing, menu_button, menu_divider, menu_item,
    spacing, tr,
};
use gpui::{AnyElement, App, ClickEvent, Context, SharedString, div};

struct RemovedStep {
    action: ActionId,
    path: Vec<nav::NavFrame>,
    owners: Vec<String>,
    index: usize,
    item: nav::ChainItem,
}

pub(super) fn moved_within(chain: &mut Vec<nav::ChainItem>, from: usize, to: usize) {
    if from < chain.len() && to < chain.len() {
        let step = chain.remove(from);
        chain.insert(to, step);
    }
}

impl ActionEditor {
    fn relocate_step(
        &mut self,
        from: usize,
        destination: impl FnOnce(usize) -> usize,
        cx: &mut Context<Self>,
    ) {
        self.step_open = None;
        self.persist_chain_mutation(
            move |chain| {
                let to = destination(chain.len());
                moved_within(chain, from, to);
            },
            cx,
        );
        cx.notify();
    }

    fn move_step_up(&mut self, i: usize, cx: &mut Context<Self>) {
        self.relocate_step(i, |_| i.saturating_sub(1), cx);
    }

    fn move_step_down(&mut self, i: usize, cx: &mut Context<Self>) {
        self.relocate_step(i, |_| i + 1, cx);
    }

    fn move_step_top(&mut self, i: usize, cx: &mut Context<Self>) {
        self.relocate_step(i, |_| 0, cx);
    }

    fn move_step_bottom(&mut self, i: usize, cx: &mut Context<Self>) {
        self.relocate_step(i, |len| len.saturating_sub(1), cx);
    }

    fn duplicate_step(&mut self, i: usize, cx: &mut Context<Self>) {
        self.step_open = None;
        self.persist_chain_mutation(
            move |chain| {
                if i < chain.len() {
                    let clone = chain[i].clone();
                    chain.insert(i + 1, clone);
                }
            },
            cx,
        );
        cx.notify();
    }

    fn remove_step(&mut self, i: usize, cx: &mut Context<Self>) {
        self.step_open = None;
        let removed = self.detail.as_ref().and_then(|detail| {
            let chain = nav::resolve_chain(&detail.action.sub_actions, &self.nav_path);
            Some(RemovedStep {
                action: detail.action.id,
                path: self.nav_path.clone(),
                owners: nav::owner_kinds(&detail.action.sub_actions, &self.nav_path)?,
                index: i,
                item: chain.get(i)?.clone(),
            })
        });
        self.persist_chain_mutation(
            move |chain| {
                if i < chain.len() {
                    chain.remove(i);
                }
            },
            cx,
        );
        if let Some(removed) = removed {
            self.raise_step_undo_toast(removed, cx);
        }
        cx.notify();
    }

    fn raise_step_undo_toast(&self, removed: RemovedStep, cx: &mut Context<Self>) {
        let view = cx.entity();
        let removed = std::cell::Cell::new(Some(removed));
        cx.push_undo_toast(
            tr!("actions_step_removed_toast"),
            move |_window, app: &mut App| {
                if let Some(removed) = removed.take() {
                    view.update(app, |this, cx| this.restore_step(removed, cx));
                }
            },
        );
    }

    fn restore_step(&mut self, removed: RemovedStep, cx: &mut Context<Self>) {
        let RemovedStep {
            action,
            path,
            owners,
            index,
            item,
        } = removed;
        self.write_action(
            action,
            action_writes::ActionWrite::InsertStep {
                path,
                owners,
                index,
                item,
            },
            cx,
        );
        cx.notify();
    }

    fn toggle_step_menu(&mut self, i: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.step_open == Some(i) {
            self.step_open = None;
        } else {
            self.step_open = Some(i);
            self.step_menu_pos = Some(position);
        }
        cx.notify();
    }

    fn close_step_menu(&mut self, cx: &mut Context<Self>) {
        self.step_open = None;
        cx.notify();
    }

    fn set_step_enabled(&mut self, i: usize, enabled: bool, cx: &mut Context<Self>) {
        self.step_open = None;
        self.persist_chain_mutation(
            move |chain| {
                if let Some(step) = chain.get_mut(i).and_then(nav::ChainItem::step_mut) {
                    step.enabled = enabled;
                }
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn render_step_controls(
        &self,
        i: usize,
        total: usize,
        enabled: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let menu_open = self.step_open == Some(i);
        let menu_pos = if menu_open { self.step_menu_pos } else { None };
        let view = cx.entity();

        let move_up = step_icon_btn(
            SharedString::from(format!("actions-step-up-{i}")),
            Icon::ArrowUp,
            i == 0,
            palette,
            cx.listener(move |this, _: &ClickEvent, _, cx| this.move_step_up(i, cx)),
        );
        let move_down = step_icon_btn(
            SharedString::from(format!("actions-step-down-{i}")),
            Icon::ArrowDown,
            i + 1 >= total,
            palette,
            cx.listener(move |this, _: &ClickEvent, _, cx| this.move_step_down(i, cx)),
        );

        let menu = menu_button(Icon::DotsVertical, menu_open, palette)
            .placement(MenuPlacement::BottomRight)
            .open_at(menu_pos)
            .items(self.step_menu_items(i, total, enabled, palette, cx))
            .on_toggle(
                SharedString::from(format!("actions-step-menu-{i}")),
                cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    this.toggle_step_menu(i, ev.position(), cx)
                }),
            )
            .on_dismiss(move |_window, cx| {
                view.update(cx, |this, cx| this.close_step_menu(cx));
            });

        div()
            .id(SharedString::from(format!("actions-step-controls-{i}")))
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(move_up)
            .child(move_down)
            .child(menu)
            .into_any_element()
    }

    fn step_menu_items(
        &self,
        i: usize,
        total: usize,
        enabled: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Vec<forge_components::MenuItem> {
        vec![
            menu_item(
                SharedString::from(format!("actions-step-edit-{i}")),
                tr!("action_editor_step_menu_edit"),
                cx.listener(move |this, _: &ClickEvent, _, cx| this.open_edit_sub_action(i, cx)),
            )
            .icon(Icon::InfoCircle)
            .into(),
            menu_item(
                SharedString::from(format!("actions-step-dup-{i}")),
                tr!("action_editor_step_menu_duplicate"),
                cx.listener(move |this, _: &ClickEvent, _, cx| this.duplicate_step(i, cx)),
            )
            .icon(Icon::Copy)
            .into(),
            menu_divider(),
            menu_item(
                SharedString::from(format!("actions-step-top-{i}")),
                tr!("action_editor_step_menu_move_top"),
                cx.listener(move |this, _: &ClickEvent, _, cx| this.move_step_top(i, cx)),
            )
            .icon(Icon::ArrowBarUp)
            .disabled(i == 0)
            .into(),
            menu_item(
                SharedString::from(format!("actions-step-bottom-{i}")),
                tr!("action_editor_step_menu_move_bottom"),
                cx.listener(move |this, _: &ClickEvent, _, cx| this.move_step_bottom(i, cx)),
            )
            .icon(Icon::ArrowBarDown)
            .disabled(i + 1 >= total)
            .into(),
            menu_divider(),
            menu_item(
                SharedString::from(format!("actions-step-enabled-{i}")),
                if enabled {
                    tr!("actions_step_disable")
                } else {
                    tr!("actions_step_enable")
                },
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_step_enabled(i, !enabled, cx)
                }),
            )
            .icon(if enabled { Icon::EyeOff } else { Icon::Eye })
            .into(),
            menu_item(
                SharedString::from(format!("actions-step-del-{i}")),
                tr!("action_editor_step_menu_delete"),
                cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_step(i, cx)),
            )
            .icon(Icon::Eraser)
            .color(palette.danger)
            .into(),
        ]
    }
}
