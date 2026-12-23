use std::cell::Cell;
use std::rc::Rc;

use forge_components::{BORDER_THIN, ForgePalette, Radius, offset_revealing, radius};
use gpui::{
    App, Bounds, Context, FocusHandle, Global, InteractiveElement, IntoElement, Pixels, Rems,
    ScrollHandle, Styled, Subscription, WeakFocusHandle, Window, canvas, div,
};

use crate::ui_base::actions::{
    LIST_CONTEXT, ListActivate, ListCancel, ListOpenMenu, ListSelectNext, ListSelectPrev,
};

const CURSOR_RING_RADIUS: Rems = radius(Radius::Md);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ListStep {
    Prev,
    Next,
}

pub(crate) fn stepped_index(current: Option<usize>, len: usize, step: ListStep) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match (current, step) {
        (None, ListStep::Next) => 0,
        (None, ListStep::Prev) => last,
        (Some(index), ListStep::Prev) => index.min(last).saturating_sub(1),
        (Some(index), ListStep::Next) => (index + 1).min(last),
    })
}

pub(crate) trait NavigableList: Sized + 'static {
    fn step_list(&mut self, step: ListStep, cx: &mut Context<Self>);
    fn activate_list(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn open_list_menu(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
    fn cancel_list(&mut self, cx: &mut Context<Self>) {
        cx.propagate();
    }
}

pub(crate) fn cursor_ring(palette: &ForgePalette) -> impl IntoElement + use<> {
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

pub(crate) fn forward_root_focus_to_list<V: 'static>(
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

pub(crate) fn navigable_list<V: NavigableList, E: InteractiveElement>(
    list: E,
    focus: &FocusHandle,
    cx: &mut Context<V>,
) -> E {
    cx.default_global::<RestingList>().0 = Some(focus.downgrade());
    list_keys(list.track_focus(focus), cx)
}

pub(crate) fn list_keys<V: NavigableList, E: InteractiveElement>(
    list: E,
    cx: &mut Context<V>,
) -> E {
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

pub(crate) struct ListCursor<Id> {
    focus: FocusHandle,
    cursor: Option<Id>,
    focus_claimed: bool,
    row_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    reveal_pending: Rc<Cell<bool>>,
}

impl<Id: Clone + PartialEq> ListCursor<Id> {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle(),
            cursor: None,
            focus_claimed: false,
            row_bounds: Rc::default(),
            reveal_pending: Rc::default(),
        }
    }

    pub(crate) fn reachable_by_tab(cx: &mut App) -> Self {
        let cursor = Self::new(cx);
        Self {
            focus: cursor.focus.clone().tab_stop(true),
            ..cursor
        }
    }

    pub(crate) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    pub(crate) fn claim_focus_once(&mut self, window: &mut Window, cx: &mut App) {
        if !self.focus_claimed {
            self.focus_claimed = true;
            window.focus(&self.focus, cx);
        }
    }

    pub(crate) fn reclaim_focus(&mut self) {
        self.focus_claimed = false;
    }

    pub(crate) fn row_bounds(&self) -> Option<Bounds<Pixels>> {
        self.row_bounds.get()
    }

    pub(crate) fn row_anchor(&self, scroll: Option<&ScrollHandle>) -> impl IntoElement + use<Id> {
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

    pub(crate) fn is_at(&self, id: &Id) -> bool {
        self.cursor.as_ref() == Some(id)
    }

    pub(crate) fn move_to(&mut self, id: Id) {
        self.cursor = Some(id);
    }

    pub(crate) fn current(&self) -> Option<&Id> {
        self.cursor.as_ref()
    }

    pub(crate) fn clear(&mut self) {
        self.cursor = None;
    }

    pub(crate) fn step(
        &mut self,
        rows: &[Id],
        selected: Option<&Id>,
        step: ListStep,
    ) -> Option<usize> {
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

    pub(crate) fn activation_target(&self, rows: &[Id]) -> Option<Id> {
        self.cursor.clone().filter(|id| rows.contains(id))
    }
}
