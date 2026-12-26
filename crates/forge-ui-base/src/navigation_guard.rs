use gpui::{AnyWindowHandle, App, SharedString};

use crate::{Screen, ToggleReturn, UnsavedWorkHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaveTarget {
    Screen(Screen),
    ToggledScreen(ToggleReturn),
    CloseWindow,
}

enum PendingLeave {
    Asking(LeaveTarget),
    Saving(LeaveTarget),
}

pub struct NavigationGuard {
    window: AnyWindowHandle,
    work: Option<UnsavedWorkHandle>,
    pending: Option<PendingLeave>,
}

impl NavigationGuard {
    pub fn new(window: AnyWindowHandle) -> Self {
        Self {
            window,
            work: None,
            pending: None,
        }
    }

    pub fn watch(&mut self, work: Option<UnsavedWorkHandle>) {
        self.work = work;
        self.pending = None;
    }

    pub fn blocks(&self, cx: &App) -> bool {
        self.work
            .as_ref()
            .is_some_and(|work| work.has_unsaved_work(cx))
    }

    pub fn ask(&mut self, target: LeaveTarget) {
        self.pending = Some(PendingLeave::Asking(target));
    }

    pub fn is_asking(&self) -> bool {
        matches!(self.pending, Some(PendingLeave::Asking(_)))
    }

    pub fn work_name(&self, cx: &App) -> Option<SharedString> {
        self.work.as_ref().and_then(|work| work.name(cx))
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    fn take_asked(&mut self) -> Option<LeaveTarget> {
        match self.pending.take() {
            Some(PendingLeave::Asking(target)) => Some(target),
            other => {
                self.pending = other;
                None
            }
        }
    }

    pub fn discard(&mut self, cx: &mut App) -> Option<LeaveTarget> {
        let target = self.take_asked()?;
        if let Some(work) = self.work.clone() {
            work.discard(cx);
        }
        Some(target)
    }

    pub fn save(&mut self, cx: &mut App) -> Option<LeaveTarget> {
        let target = self.take_asked()?;
        let Some(work) = self.work.clone() else {
            return Some(target);
        };
        if work.start_saving(cx) {
            self.pending = Some(PendingLeave::Saving(target));
            return None;
        }
        (!work.has_unsaved_work(cx)).then_some(target)
    }

    pub fn settle(&mut self, cx: &App) -> Option<LeaveTarget> {
        let work = self.work.as_ref()?;
        if !matches!(self.pending, Some(PendingLeave::Saving(_))) || work.is_saving(cx) {
            return None;
        }
        let saved = !work.has_unsaved_work(cx);
        match self.pending.take() {
            Some(PendingLeave::Saving(target)) if saved => Some(target),
            _ => None,
        }
    }

    pub fn close_window(&self, cx: &mut App) {
        let window = self.window;
        cx.defer(move |cx| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    }
}
