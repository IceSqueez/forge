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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use forge_components::FORGE_DEFAULT;
    use forge_storage::Language;
    use gpui::{
        Context, Modifiers, ParentElement, Render, Styled, TestAppContext, VisualTestContext, div,
        point, px, size,
    };

    use super::*;
    use crate::app::i18n::install_language;
    use crate::test_support::install_presentation;

    const DIALOG_WINDOW_W: f32 = 480.0;
    const DIALOG_WINDOW_H: f32 = 360.0;
    const SCAN_STEP: f32 = 6.0;

    type Heard = Rc<RefCell<Vec<&'static str>>>;

    struct DialogHost {
        heard: Heard,
    }

    fn hear(
        heard: &Heard,
        answer: &'static str,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let heard = Rc::clone(heard);
        move |_, _, _| heard.borrow_mut().push(answer)
    }

    impl Render for DialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let dismissed = Rc::clone(&self.heard);
            div().size_full().child(leave_dialog(
                Some("greet.rhai".into()),
                &FORGE_DEFAULT,
                LeaveDialogHandlers {
                    cancel: hear(&self.heard, "keep editing"),
                    save: hear(&self.heard, "save"),
                    discard: hear(&self.heard, "discard"),
                    dismiss: move |_: &mut Window, _: &mut App| {
                        dismissed.borrow_mut().push("dismiss");
                    },
                },
            ))
        }
    }

    fn open_dialog(cx: &mut TestAppContext) -> (Heard, &mut VisualTestContext) {
        install_language(Language::En);
        install_presentation(cx);
        let heard = Heard::default();
        let host_heard = Rc::clone(&heard);
        let (_host, vcx) = cx.add_window_view(|_, _| DialogHost { heard: host_heard });
        vcx.simulate_resize(size(px(DIALOG_WINDOW_W), px(DIALOG_WINDOW_H)));
        vcx.run_until_parked();
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
        (heard, vcx)
    }

    #[gpui::test]
    fn escape_only_dismisses_the_dialog(cx: &mut TestAppContext) {
        let (heard, vcx) = open_dialog(cx);

        vcx.simulate_keystrokes("escape");

        assert_eq!(*heard.borrow(), ["dismiss"]);
    }

    #[gpui::test]
    fn a_click_outside_the_card_only_dismisses_the_dialog(cx: &mut TestAppContext) {
        let (heard, vcx) = open_dialog(cx);

        vcx.simulate_click(point(px(1.0), px(1.0)), Modifiers::none());

        assert_eq!(*heard.borrow(), ["dismiss"]);
    }

    #[gpui::test]
    fn the_dialog_offers_keep_editing_save_and_discard(cx: &mut TestAppContext) {
        let (heard, vcx) = open_dialog(cx);

        let mut y = 0.0;
        while y < DIALOG_WINDOW_H {
            let mut x = 0.0;
            while x < DIALOG_WINDOW_W {
                vcx.simulate_click(point(px(x), px(y)), Modifiers::none());
                x += SCAN_STEP;
            }
            y += SCAN_STEP;
        }

        let mut first_seen: Vec<&str> = Vec::new();
        for answer in heard.borrow().iter() {
            if *answer != "dismiss" && !first_seen.contains(answer) {
                first_seen.push(answer);
            }
        }
        assert_eq!(first_seen, ["keep editing", "save", "discard"]);
    }
}
