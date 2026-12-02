use super::moderation::ChatModeration;
use super::viewer_actions::{ViewerAction, ViewerTarget};
use crate::integrations::integration_catalog::platform_display_name;
use forge_components::{
    DurationPick, ForgePalette, anchored_popover, duration_picker, fmt_duration, tr,
};
use forge_host::integration_catalog::timeout_range;
use forge_types::PlatformId;
use gpui::{AnyElement, App, Context, FocusHandle, Pixels, Point, Window, prelude::*};

pub(super) struct DurationRequest {
    pub(super) target: ViewerTarget,
    pub(super) position: Point<Pixels>,
}

pub(super) struct DurationChoice {
    pub(super) request: Option<DurationRequest>,
    focus: FocusHandle,
    focus_restore: Option<FocusHandle>,
}

impl DurationChoice {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            request: None,
            focus: cx.focus_handle(),
            focus_restore: None,
        }
    }

    fn drive_focus(&mut self, window: &mut Window, cx: &mut App) {
        if self.request.is_some() {
            if !self.focus.contains_focused(window, cx) {
                if self.focus_restore.is_none() {
                    self.focus_restore = window.focused(cx);
                }
                window.focus(&self.focus, cx);
            }
        } else if let Some(prev) = self.focus_restore.take()
            && (self.focus.contains_focused(window, cx) || window.focused(cx).is_none())
        {
            window.focus(&prev, cx);
        }
    }
}

pub(super) fn offers_duration_choice(target: &ViewerTarget) -> bool {
    timeout_ceiling(target).is_some() || target.supports(&ViewerAction::Ban)
}

fn timeout_ceiling(target: &ViewerTarget) -> Option<i64> {
    let max_seconds = timeout_range(target.platform).max_seconds();
    target
        .supports(&ViewerAction::Timeout {
            seconds: max_seconds,
        })
        .then_some(max_seconds)
}

pub(super) fn timeout_limit_hint(platform: PlatformId) -> String {
    let limit = fmt_duration(timeout_range(platform).max_seconds());
    match platform {
        PlatformId::YouTube => tr!("chat_timeout_limit_forge", limit = limit),
        PlatformId::Twitch | PlatformId::Kick => tr!(
            "chat_timeout_limit_platform",
            platform = platform_display_name(platform),
            limit = limit
        ),
    }
}

impl ChatModeration {
    pub(super) fn request_duration(
        &mut self,
        target: ViewerTarget,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.duration.request = Some(DurationRequest { target, position });
        cx.notify();
    }

    pub(super) fn close_duration(&mut self, cx: &mut Context<Self>) {
        if self.duration.request.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn pick_duration(&mut self, pick: DurationPick, cx: &mut Context<Self>) {
        let Some(request) = self.duration.request.take() else {
            return;
        };
        match pick {
            DurationPick::Seconds(seconds) => {
                let seconds = timeout_range(request.target.platform).clamp(seconds);
                self.timeout_viewer(&request.target, seconds, cx);
            }
            DurationPick::Permanent => self.request_ban(request.target, cx),
        }
        cx.notify();
    }

    pub(super) fn render_duration_picker(
        &mut self,
        palette: &ForgePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.duration.drive_focus(window, cx);
        let request = self.duration.request.as_ref()?;
        let target = &request.target;
        let view = cx.entity();
        let pick_view = view.clone();
        let picker = duration_picker("chat-duration-picker", palette)
            .title(target.name.clone())
            .timeouts_up_to(timeout_ceiling(target), timeout_limit_hint(target.platform))
            .permanent(target.supports(&ViewerAction::Ban))
            .on_pick(move |pick, _window, cx| {
                pick_view.update(cx, |this, cx| this.pick_duration(pick, cx));
            });
        Some(
            anchored_popover(request.position, picker)
                .dismiss_on_escape(&self.duration.focus)
                .on_dismiss(move |_window, cx| {
                    view.update(cx, |this, cx| this.close_duration(cx));
                })
                .into_any_element(),
        )
    }
}
