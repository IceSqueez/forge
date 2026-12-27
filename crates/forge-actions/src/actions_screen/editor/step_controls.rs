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

#[cfg(test)]
mod tests {
    use forge_components::{ToastAction, ToastKind, Toasts};
    use gpui::TestAppContext;

    use super::*;
    use crate::actions_screen::editor::action_writes::tests::{
        FIRST, SECOND, Screen, THIRD, kinds,
    };
    use crate::test_support::{blank_window, press_undo, toggled_step};
    use forge_registry::{UndecodableReason, UndecodableStep};
    use forge_types::Variant;
    use forge_ui_base::RepoFailure;

    const INNER_KEY: &str = "then";
    const UNREADABLE_RAW: i64 = 7;

    fn stored(screen: &Screen, id: ActionId) -> Vec<String> {
        kinds(&screen.store.stored(id).sub_actions)
    }

    fn remove(screen: &Screen, cx: &mut TestAppContext, index: usize) {
        screen
            .view
            .update(cx, |view, cx| view.remove_step(index, cx));
        screen.settle(cx);
    }

    fn undo(screen: &Screen, cx: &mut TestAppContext) {
        press_undo(cx);
        screen.settle(cx);
    }

    fn undo_toasts(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == ToastKind::Undo)
                .count()
        })
    }

    fn take_undo(cx: &mut TestAppContext) -> ToastAction {
        cx.update(|cx| {
            let toasts = cx.global_mut::<Toasts>();
            let id = toasts.items().first().expect("an undo toast").id;
            toasts
                .take(id)
                .and_then(|toast| toast.action)
                .expect("an undo action")
        })
    }

    fn frame(step_index: usize) -> nav::NavFrame {
        nav::NavFrame {
            step_index,
            chain_key: INNER_KEY.to_owned(),
            case_index: None,
        }
    }

    fn fresh_steps(kinds: &[&str]) -> Vec<nav::ChainItem> {
        kinds
            .iter()
            .map(|kind| nav::ChainItem::fresh(toggled_step(kind, true)))
            .collect()
    }

    fn unreadable() -> nav::ChainItem {
        nav::ChainItem::Unreadable(UndecodableStep {
            position: 0,
            reason: UndecodableReason::NotAnObject,
            raw: Variant::Int(UNREADABLE_RAW),
        })
    }

    fn set_chain(
        screen: &Screen,
        cx: &mut TestAppContext,
        path: &[nav::NavFrame],
        chain: Vec<nav::ChainItem>,
    ) {
        screen.write(
            cx,
            screen.alpha,
            action_writes::ActionWrite::SetChain {
                path: path.to_vec(),
                chain,
            },
        );
        screen.settle(cx);
    }

    fn remove_at_path(screen: &Screen, cx: &mut TestAppContext, path: &[nav::NavFrame]) {
        let removing_from = path.to_vec();
        screen
            .view
            .update(cx, |view, _| view.nav_path = removing_from);
        remove(screen, cx, 0);
        screen.view.update(cx, |view, _| view.nav_path = Vec::new());
    }

    fn remove_nested_step(screen: &Screen, cx: &mut TestAppContext) -> Vec<nav::NavFrame> {
        let path = vec![frame(0)];
        set_chain(screen, cx, &path, fresh_steps(&[SECOND, THIRD]));
        remove_at_path(screen, cx, &path);
        path
    }

    fn move_to_bravo(screen: &Screen, cx: &mut TestAppContext) {
        let bravo = screen.bravo;
        screen.tree.update(cx, |view, cx| view.select(bravo, cx));
        screen.settle(cx);
    }

    fn error_messages(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == ToastKind::Error)
                .map(|toast| toast.message.to_string())
                .collect()
        })
    }

    fn steps_gone() -> Vec<String> {
        let message = RepoFailure::steps_gone().text();
        vec![tr!("actions_toast_error", message = message.as_str())]
    }

    fn undo_left_the_stored_action_alone(screen: &Screen, cx: &mut TestAppContext) -> bool {
        let before = screen.store.stored(screen.alpha);
        undo(screen, cx);
        screen.store.stored(screen.alpha) == before
    }

    fn expected(steps: &[&str]) -> Vec<String> {
        steps.iter().map(|kind| (*kind).to_owned()).collect()
    }

    mod undo_remove {
        use super::*;

        #[gpui::test]
        fn restores_step_at_its_position(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove(&screen, cx, 1);
            assert_eq!(stored(&screen, screen.alpha), expected(&[FIRST, THIRD]));

            undo(&screen, cx);

            assert_eq!(
                stored(&screen, screen.alpha),
                expected(&[FIRST, SECOND, THIRD])
            );
        }

        #[gpui::test]
        fn restores_once_when_run_twice(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            remove(&screen, cx, 0);
            let undo = take_undo(cx);
            let vcx = cx.add_empty_window();

            for _ in 0..2 {
                vcx.update(|window, cx| (undo.on_action)(window, cx));
                screen.settle(vcx);
            }

            assert_eq!(
                stored(&screen, screen.alpha),
                expected(&[FIRST, SECOND, THIRD])
            );
        }

        #[gpui::test]
        fn inserts_into_chain_changed_after_removal(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove(&screen, cx, 1);
            screen.reorder_shown(cx);
            screen.settle(cx);

            undo(&screen, cx);

            assert_eq!(
                stored(&screen, screen.alpha),
                expected(&[THIRD, SECOND, FIRST])
            );
        }

        #[gpui::test]
        fn appends_when_chain_shorter_than_old_position(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            remove(&screen, cx, 2);
            let older_undo = take_undo(cx);
            remove(&screen, cx, 0);
            remove(&screen, cx, 0);

            let vcx = cx.add_empty_window();
            vcx.update(|window, cx| (older_undo.on_action)(window, cx));
            screen.settle(vcx);

            assert_eq!(stored(&screen, screen.alpha), expected(&[THIRD]));
        }

        fn undo_after_switching_to_bravo(cx: &mut TestAppContext) -> Screen {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove(&screen, cx, 1);
            move_to_bravo(&screen, cx);

            undo(&screen, cx);
            screen
        }

        #[gpui::test]
        fn restores_original_action_after_switching(cx: &mut TestAppContext) {
            let screen = undo_after_switching_to_bravo(cx);

            assert_eq!(
                stored(&screen, screen.alpha),
                expected(&[FIRST, SECOND, THIRD])
            );
        }

        #[gpui::test]
        fn keeps_other_action_shown_untouched_after_switching(cx: &mut TestAppContext) {
            let screen = undo_after_switching_to_bravo(cx);

            assert_eq!(
                (stored(&screen, screen.bravo), screen.shown(cx).id),
                (expected(&[FIRST, SECOND, THIRD]), screen.bravo)
            );
        }

        #[gpui::test]
        fn keeps_later_edits_after_switching(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove(&screen, cx, 1);
            screen.reorder_shown(cx);
            screen.settle(cx);
            let bravo = screen.bravo;
            screen.tree.update(cx, |view, cx| view.select(bravo, cx));
            screen.settle(cx);

            undo(&screen, cx);

            assert_eq!(
                stored(&screen, screen.alpha),
                expected(&[THIRD, SECOND, FIRST])
            );
        }

        #[gpui::test]
        fn restores_nested_step_from_root(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            let path = remove_nested_step(&screen, cx);

            undo(&screen, cx);

            let chain = nav::resolve_chain(&screen.store.stored(screen.alpha).sub_actions, &path);
            let restored: Vec<&str> = chain
                .iter()
                .filter_map(nav::ChainItem::step)
                .map(|step| step.kind_id.as_str())
                .collect();
            assert_eq!(restored, [SECOND, THIRD]);
        }

        #[gpui::test]
        fn keeps_unreadable_neighbour_in_nested_chain(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            let path = vec![frame(0)];
            let mut chain = fresh_steps(&[SECOND]);
            chain.push(unreadable());
            set_chain(&screen, cx, &path, chain);
            remove_at_path(&screen, cx, &path);

            undo(&screen, cx);

            let restored =
                nav::resolve_chain(&screen.store.stored(screen.alpha).sub_actions, &path);
            assert_eq!(
                (
                    restored
                        .first()
                        .and_then(nav::ChainItem::step)
                        .map(|step| step.kind_id.as_str()),
                    matches!(restored.get(1), Some(nav::ChainItem::Unreadable(_))),
                    error_messages(cx).len(),
                ),
                (Some(SECOND), true, 0)
            );
        }

        #[gpui::test]
        fn restores_hidden_action_with_pending_write(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            let release_write = screen.hold_next_list();
            remove(&screen, cx, 1);
            move_to_bravo(&screen, cx);
            let alpha = screen.alpha;
            let pending = screen
                .view
                .read_with(cx, |view, _| view.has_pending_action_writes(alpha));

            undo(&screen, cx);
            release_write.send(()).unwrap();
            screen.settle(cx);

            assert_eq!(
                (pending, stored(&screen, alpha), screen.shown(cx).id),
                (true, expected(&[FIRST, SECOND, THIRD]), screen.bravo)
            );
        }
    }

    mod undo_refused_when_owner {
        use super::*;

        #[gpui::test]
        fn vanished(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove_nested_step(&screen, cx);
            set_chain(&screen, cx, &[], Vec::new());

            let untouched = undo_left_the_stored_action_alone(&screen, cx);

            assert_eq!((error_messages(cx), untouched), (steps_gone(), true));
        }

        #[gpui::test]
        fn changed_type(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove_nested_step(&screen, cx);
            set_chain(&screen, cx, &[], fresh_steps(&[THIRD, SECOND]));

            let untouched = undo_left_the_stored_action_alone(&screen, cx);

            assert_eq!((error_messages(cx), untouched), (steps_gone(), true));
        }

        #[gpui::test]
        fn was_replaced_by_unreadable_item(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            let outer = vec![frame(0)];
            let inner = vec![frame(0), frame(0)];
            set_chain(&screen, cx, &outer, fresh_steps(&[SECOND]));
            set_chain(&screen, cx, &inner, fresh_steps(&[THIRD, FIRST]));
            remove_at_path(&screen, cx, &inner);
            set_chain(&screen, cx, &outer, vec![unreadable()]);

            let untouched = undo_left_the_stored_action_alone(&screen, cx);

            assert_eq!((error_messages(cx), untouched), (steps_gone(), true));
        }
    }

    #[gpui::test]
    fn insert_step_refuses_unreadable_item_at_root(cx: &mut TestAppContext) {
        let screen = Screen::open(cx);

        screen.write(
            cx,
            screen.alpha,
            action_writes::ActionWrite::InsertStep {
                path: Vec::new(),
                owners: Vec::new(),
                index: 0,
                item: unreadable(),
            },
        );
        screen.settle(cx);

        assert_eq!(
            (error_messages(cx), stored(&screen, screen.alpha)),
            (steps_gone(), expected(&[FIRST, SECOND, THIRD]))
        );
    }

    #[gpui::test]
    fn remove_past_chain_end_offers_no_undo(cx: &mut TestAppContext) {
        let screen = Screen::open(cx);

        remove(&screen, cx, 3);

        assert_eq!(
            (undo_toasts(cx), stored(&screen, screen.alpha)),
            (0, expected(&[FIRST, SECOND, THIRD]))
        );
    }

    mod undo_refused {
        use super::*;

        #[gpui::test]
        fn keeps_other_action_shown(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove_nested_step(&screen, cx);
            set_chain(&screen, cx, &[], Vec::new());
            move_to_bravo(&screen, cx);

            let untouched = undo_left_the_stored_action_alone(&screen, cx);

            assert_eq!(
                (error_messages(cx), untouched, screen.shown(cx).id),
                (steps_gone(), true, screen.bravo)
            );
        }

        #[gpui::test]
        fn immediately_against_pending_chain_of_hidden_action(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            remove_nested_step(&screen, cx);
            let release_write = screen.hold_next_list();
            set_chain(&screen, cx, &[], Vec::new());
            move_to_bravo(&screen, cx);

            undo(&screen, cx);
            let refused_before_the_queue_drained = error_messages(cx);
            release_write.send(()).unwrap();
            screen.settle(cx);

            assert_eq!(
                (
                    refused_before_the_queue_drained,
                    error_messages(cx).len(),
                    stored(&screen, screen.alpha)
                ),
                (steps_gone(), 1, Vec::<String>::new())
            );
        }
    }
}
