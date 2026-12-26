use forge_components::{ConfirmTone, ForgePalette, confirm_modal, overlay, tr};
use gpui::{AnyElement, App, ClickEvent, IntoElement, SharedString, Window};

pub(crate) struct LeaveDialogHandlers<C, S, D, X> {
    pub(crate) cancel: C,
    pub(crate) save: S,
    pub(crate) discard: D,
    pub(crate) dismiss: X,
}

pub(crate) fn leave_dialog<C, S, D, X>(
    name: Option<SharedString>,
    palette: &ForgePalette,
    handlers: LeaveDialogHandlers<C, S, D, X>,
) -> AnyElement
where
    C: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    S: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    D: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    X: Fn(&mut Window, &mut App) + 'static,
{
    let mut card = confirm_modal(
        tr!("shell_unsaved_leave_title"),
        tr!("shell_unsaved_leave_body"),
        ConfirmTone::Warning,
        palette,
    )
    .esc_hint(tr!("widget_confirm_esc_to_cancel"))
    .on_cancel(
        "shell-unsaved-leave-cancel",
        tr!("shell_unsaved_leave_cancel"),
        handlers.cancel,
    )
    .on_alternate(
        "shell-unsaved-leave-save",
        tr!("shell_unsaved_leave_save"),
        handlers.save,
    )
    .on_confirm(
        "shell-unsaved-leave-discard",
        tr!("shell_unsaved_leave_discard"),
        handlers.discard,
    );
    if let Some(name) = name {
        card = card.item_name(name);
    }

    overlay(card, palette)
        .on_dismiss("shell-unsaved-leave-dismiss", handlers.dismiss)
        .into_any_element()
}
