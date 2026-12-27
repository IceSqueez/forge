use std::cell::Cell;
use std::rc::Rc;

use forge_components::{BORDER_THIN, ForgePalette, Radius, offset_revealing, radius};
use gpui::{
    App, Bounds, Context, FocusHandle, Global, InteractiveElement, IntoElement, Pixels, Rems,
    ScrollHandle, Styled, Subscription, WeakFocusHandle, Window, canvas, div,
};

use crate::actions::{
    LIST_CONTEXT, ListActivate, ListCancel, ListOpenMenu, ListSelectNext, ListSelectPrev,
};

const CURSOR_RING_RADIUS: Rems = radius(Radius::Md);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListStep {
    Prev,
    Next,
}

pub fn stepped_index(current: Option<usize>, len: usize, step: ListStep) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match (current, step) {
        (None, ListStep::Next) => 0,
        (None, ListStep::Prev) => last,
        (Some(index), ListStep::Prev) => index.min(last).saturating_sub(1),
        (Some(index), ListStep::Next) => (index + 1).min(last),
    })
}

pub trait NavigableList: Sized + 'static {
    fn step_list(&mut self, step: ListStep, cx: &mut Context<Self>);
    fn activate_list(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn open_list_menu(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
    fn cancel_list(&mut self, cx: &mut Context<Self>) {
        cx.propagate();
    }
}

pub fn cursor_ring(palette: &ForgePalette) -> impl IntoElement + use<> {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(CURSOR_RING_RADIUS)
        .border(BORDER_THIN)
        .border_color(palette.brand)
}

#[derive(Default)]
struct RestingList(Option<WeakFocusHandle>);

impl Global for RestingList {}

pub fn forward_root_focus_to_list<V: 'static>(
    root: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Subscription {
    let forwarded_from = root.clone();
    cx.on_focus(root, window, move |_, window, cx| {
        let list = cx
            .default_global::<RestingList>()
            .0
            .as_ref()
            .and_then(WeakFocusHandle::upgrade);
        if let Some(list) = list.filter(|list| forwarded_from.contains(list, window)) {
            window.focus(&list, cx);
        }
    })
}

pub fn navigable_list<V: NavigableList, E: InteractiveElement>(
    list: E,
    focus: &FocusHandle,
    cx: &mut Context<V>,
) -> E {
    cx.default_global::<RestingList>().0 = Some(focus.downgrade());
    list_keys(list.track_focus(focus), cx)
}

pub fn list_keys<V: NavigableList, E: InteractiveElement>(list: E, cx: &mut Context<V>) -> E {
    list.key_context(LIST_CONTEXT)
        .on_action(
            cx.listener(|this: &mut V, _: &ListSelectPrev, _, cx| {
                this.step_list(ListStep::Prev, cx)
            }),
        )
        .on_action(
            cx.listener(|this: &mut V, _: &ListSelectNext, _, cx| {
                this.step_list(ListStep::Next, cx)
            }),
        )
        .on_action(
            cx.listener(|this: &mut V, _: &ListActivate, window, cx| {
                this.activate_list(window, cx)
            }),
        )
        .on_action(
            cx.listener(|this: &mut V, _: &ListOpenMenu, window, cx| {
                this.open_list_menu(window, cx)
            }),
        )
        .on_action(cx.listener(|this: &mut V, _: &ListCancel, _, cx| this.cancel_list(cx)))
}

pub struct ListCursor<Id> {
    focus: FocusHandle,
    cursor: Option<Id>,
    focus_claimed: bool,
    row_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    reveal_pending: Rc<Cell<bool>>,
}

impl<Id: Clone + PartialEq> ListCursor<Id> {
    pub fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle(),
            cursor: None,
            focus_claimed: false,
            row_bounds: Rc::default(),
            reveal_pending: Rc::default(),
        }
    }

    pub fn reachable_by_tab(cx: &mut App) -> Self {
        let cursor = Self::new(cx);
        Self {
            focus: cursor.focus.clone().tab_stop(true),
            ..cursor
        }
    }

    pub fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn claim_focus_once(&mut self, window: &mut Window, cx: &mut App) {
        if !self.focus_claimed {
            self.focus_claimed = true;
            window.focus(&self.focus, cx);
        }
    }

    pub fn reclaim_focus(&mut self) {
        self.focus_claimed = false;
    }

    pub fn row_bounds(&self) -> Option<Bounds<Pixels>> {
        self.row_bounds.get()
    }

    pub fn row_anchor(&self, scroll: Option<&ScrollHandle>) -> impl IntoElement + use<Id> {
        let row_bounds = Rc::clone(&self.row_bounds);
        let reveal_pending = Rc::clone(&self.reveal_pending);
        let scroll = scroll.cloned();
        canvas(
            move |bounds, window, _| {
                row_bounds.set(Some(bounds));
                if let Some(scroll) = scroll
                    && reveal_pending.replace(false)
                {
                    let revealed = offset_revealing(scroll.offset(), scroll.bounds(), bounds);
                    if revealed != scroll.offset() {
                        scroll.set_offset(revealed);
                        window.request_animation_frame();
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub fn is_at(&self, id: &Id) -> bool {
        self.cursor.as_ref() == Some(id)
    }

    pub fn move_to(&mut self, id: Id) {
        self.cursor = Some(id);
    }

    pub fn current(&self) -> Option<&Id> {
        self.cursor.as_ref()
    }

    pub fn clear(&mut self) {
        self.cursor = None;
    }

    pub fn step(&mut self, rows: &[Id], selected: Option<&Id>, step: ListStep) -> Option<usize> {
        let row_of = |id: &Id| rows.iter().position(|row| row == id);
        let current = self
            .cursor
            .as_ref()
            .and_then(row_of)
            .or_else(|| selected.and_then(row_of));
        let next = stepped_index(current, rows.len(), step)?;
        self.cursor = rows.get(next).cloned();
        self.reveal_pending.set(true);
        Some(next)
    }

    pub fn activation_target(&self, rows: &[Id]) -> Option<Id> {
        self.cursor.clone().filter(|id| rows.contains(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::install_presentation;
    use forge_components::{FORGE_DEFAULT, TextInput, focus_inside_modal, overlay};
    use gpui::{
        AppContext, Entity, Modifiers, ParentElement, Render, StatefulInteractiveElement,
        TestAppContext, VisualTestContext, div, point, px,
    };

    struct KeyedList {
        focus: FocusHandle,
        steps: Vec<ListStep>,
        activations: usize,
        menus: usize,
        cancels: usize,
    }

    impl NavigableList for KeyedList {
        fn step_list(&mut self, step: ListStep, _cx: &mut Context<Self>) {
            self.steps.push(step);
        }

        fn activate_list(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
            self.activations += 1;
        }

        fn open_list_menu(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
            self.menus += 1;
        }

        fn cancel_list(&mut self, _cx: &mut Context<Self>) {
            self.cancels += 1;
        }
    }

    impl Render for KeyedList {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let focus = self.focus.clone();
            navigable_list(div(), &focus, cx).size_full().child("row")
        }
    }

    const TOOLBAR_HEIGHT: f32 = 40.0;
    const FOCUS_HOPS_AFTER_A_CLOSE: usize = 3;

    struct ToolbarScreen {
        root: FocusHandle,
        list: Entity<KeyedList>,
        field: Entity<TextInput>,
        modal_open: bool,
        _forward: Subscription,
    }

    impl ToolbarScreen {
        fn open_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let field = self.field.clone();
            focus_inside_modal(window, cx, |window, cx| {
                field.update(cx, |field, cx| field.focus(window, cx))
            });
            self.modal_open = true;
            cx.notify();
        }
    }

    impl Render for ToolbarScreen {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = cx.entity();
            let toolbar = div()
                .id("toolbar-button")
                .h(px(TOOLBAR_HEIGHT))
                .w_full()
                .on_click(cx.listener(|this, _, window, cx| this.open_modal(window, cx)));
            div()
                .track_focus(&self.root)
                .size_full()
                .child(toolbar)
                .child(self.list.clone())
                .children(self.modal_open.then(|| {
                    overlay(div().child(self.field.clone()), &FORGE_DEFAULT).on_dismiss(
                        "toolbar-modal",
                        move |_, cx| {
                            view.update(cx, |this, cx| {
                                this.modal_open = false;
                                cx.notify();
                            })
                        },
                    )
                }))
        }
    }

    fn settle(vcx: &mut VisualTestContext) {
        for _ in 0..FOCUS_HOPS_AFTER_A_CLOSE {
            vcx.run_until_parked();
            vcx.update(|_, _| {});
        }
        vcx.run_until_parked();
    }

    #[gpui::test]
    fn arrows_reach_list_after_modal_opened_by_click_outside_closes(cx: &mut TestAppContext) {
        cx.update(crate::actions::register_key_bindings);
        cx.update(forge_components::bind_text_input_keys);
        install_presentation(cx);
        let (screen, vcx) = cx.add_window_view(|window, cx| {
            let root = cx.focus_handle();
            let forward = forward_root_focus_to_list(&root, window, cx);
            ToolbarScreen {
                root,
                list: cx.new(|cx| KeyedList {
                    focus: cx.focus_handle(),
                    steps: Vec::new(),
                    activations: 0,
                    menus: 0,
                    cancels: 0,
                }),
                field: cx.new(|cx| TextInput::new("name", cx)),
                modal_open: false,
                _forward: forward,
            }
        });
        vcx.update(|window, _| window.activate_window());
        settle(vcx);
        let list = screen.read_with(vcx, |screen, _| screen.list.clone());
        let focus = list.read_with(vcx, |list, _| list.focus.clone());
        vcx.update(|window, cx| window.focus(&focus, cx));
        settle(vcx);

        vcx.simulate_click(
            point(px(TOOLBAR_HEIGHT), px(TOOLBAR_HEIGHT / 2.0)),
            Modifiers::none(),
        );
        settle(vcx);
        assert!(screen.read_with(vcx, |screen, _| screen.modal_open));
        vcx.simulate_keystrokes("escape");
        settle(vcx);
        assert!(!screen.read_with(vcx, |screen, _| screen.modal_open));

        vcx.simulate_keystrokes("down");

        list.read_with(vcx, |list, _| assert_eq!(list.steps, [ListStep::Next]));
    }

    mod focused_list_keys {
        use super::*;

        struct Received {
            steps: Vec<ListStep>,
            activations: usize,
            menus: usize,
            cancels: usize,
        }

        fn press(cx: &mut TestAppContext, keys: &str) -> Received {
            cx.update(crate::actions::register_key_bindings);
            let (list, vcx) = cx.add_window_view(|_window, cx| KeyedList {
                focus: cx.focus_handle(),
                steps: Vec::new(),
                activations: 0,
                menus: 0,
                cancels: 0,
            });
            vcx.run_until_parked();
            let focus = list.read_with(vcx, |list, _| list.focus.clone());
            vcx.update(|window, cx| window.focus(&focus, cx));
            vcx.run_until_parked();

            vcx.simulate_keystrokes(keys);

            list.read_with(vcx, |list, _| Received {
                steps: list.steps.clone(),
                activations: list.activations,
                menus: list.menus,
                cancels: list.cancels,
            })
        }

        #[gpui::test]
        fn down_steps_next(cx: &mut TestAppContext) {
            assert_eq!(press(cx, "down").steps, [ListStep::Next]);
        }

        #[gpui::test]
        fn up_steps_prev(cx: &mut TestAppContext) {
            assert_eq!(press(cx, "up").steps, [ListStep::Prev]);
        }

        #[gpui::test]
        fn enter_activates(cx: &mut TestAppContext) {
            assert_eq!(press(cx, "enter").activations, 1);
        }

        #[gpui::test]
        fn shift_f10_opens_menu(cx: &mut TestAppContext) {
            assert_eq!(press(cx, "shift-f10").menus, 1);
        }

        #[gpui::test]
        fn menu_key_opens_menu(cx: &mut TestAppContext) {
            assert_eq!(press(cx, "menu").menus, 1);
        }

        #[gpui::test]
        fn escape_cancels(cx: &mut TestAppContext) {
            assert_eq!(press(cx, "escape").cancels, 1);
        }
    }

    #[rstest::rstest]
    #[case::empty_list_without_cursor(None, 0, ListStep::Next, None)]
    #[case::empty_list_with_cursor(Some(2), 0, ListStep::Prev, None)]
    #[case::next_without_cursor_picks_first(None, 3, ListStep::Next, Some(0))]
    #[case::prev_without_cursor_picks_last(None, 3, ListStep::Prev, Some(2))]
    #[case::prev_stops_at_first(Some(0), 3, ListStep::Prev, Some(0))]
    #[case::next_stops_at_last(Some(2), 3, ListStep::Next, Some(2))]
    #[case::next_moves_down(Some(1), 3, ListStep::Next, Some(2))]
    #[case::prev_moves_up(Some(1), 3, ListStep::Prev, Some(0))]
    #[case::prev_past_end_clamps(Some(9), 3, ListStep::Prev, Some(1))]
    #[case::next_past_end_clamps(Some(9), 3, ListStep::Next, Some(2))]
    fn stepped_index_stays_inside_list(
        #[case] current: Option<usize>,
        #[case] len: usize,
        #[case] step: ListStep,
        #[case] expected: Option<usize>,
    ) {
        assert_eq!(stepped_index(current, len, step), expected);
    }

    mod cursor {
        use super::*;

        fn cursor_at(cx: &mut TestAppContext, at: u32) -> ListCursor<u32> {
            let mut cursor = cx.update(ListCursor::<u32>::new);
            cursor.move_to(at);
            cursor
        }

        #[gpui::test]
        fn first_step_starts_at_selection(cx: &mut TestAppContext) {
            let mut cursor = cx.update(ListCursor::<u32>::new);

            assert_eq!(cursor.step(&[1, 2, 3], Some(&2), ListStep::Next), Some(2));
        }

        #[gpui::test]
        fn falls_back_to_first_row_when_its_row_gone(cx: &mut TestAppContext) {
            let mut cursor = cursor_at(cx, 3);

            assert_eq!(cursor.step(&[1, 2], None, ListStep::Next), Some(0));
        }

        #[gpui::test]
        fn activation_targets_listed_cursor_row(cx: &mut TestAppContext) {
            let cursor = cursor_at(cx, 7);

            assert_eq!(cursor.activation_target(&[7, 8]), Some(7));
        }

        #[gpui::test]
        fn activation_ignores_cursor_row_filtered_out(cx: &mut TestAppContext) {
            let cursor = cursor_at(cx, 7);

            assert_eq!(cursor.activation_target(&[8]), None);
        }

        fn stepped_from(
            cx: &mut TestAppContext,
            at: u32,
            selected: Option<u32>,
            step: ListStep,
        ) -> ListCursor<u32> {
            let mut cursor = cursor_at(cx, at);
            cursor.step(&[1, 2, 3], selected.as_ref(), step);
            cursor
        }

        #[gpui::test]
        fn off_list_steps_next_from_selection(cx: &mut TestAppContext) {
            assert!(stepped_from(cx, 9, Some(2), ListStep::Next).is_at(&3));
        }

        #[gpui::test]
        fn off_list_steps_prev_from_selection(cx: &mut TestAppContext) {
            assert!(stepped_from(cx, 9, Some(2), ListStep::Prev).is_at(&1));
        }

        #[gpui::test]
        fn off_list_steps_next_to_first_when_selection_off_list(cx: &mut TestAppContext) {
            assert!(stepped_from(cx, 9, Some(8), ListStep::Next).is_at(&1));
        }

        #[gpui::test]
        fn off_list_steps_prev_to_last_when_selection_off_list(cx: &mut TestAppContext) {
            assert!(stepped_from(cx, 9, Some(8), ListStep::Prev).is_at(&3));
        }

        #[gpui::test]
        fn off_list_steps_prev_to_last_without_selection(cx: &mut TestAppContext) {
            assert!(stepped_from(cx, 9, None, ListStep::Prev).is_at(&3));
        }

        #[gpui::test]
        fn listed_cursor_outranks_selection(cx: &mut TestAppContext) {
            assert!(stepped_from(cx, 1, Some(3), ListStep::Next).is_at(&2));
        }

        #[gpui::test]
        fn empty_list_keeps_cursor_for_when_its_row_returns(cx: &mut TestAppContext) {
            let mut cursor = cursor_at(cx, 2);

            assert_eq!(cursor.step(&[], None, ListStep::Next), None);
            assert_eq!(cursor.step(&[1, 2, 3], None, ListStep::Next), Some(2));
        }
    }
}
