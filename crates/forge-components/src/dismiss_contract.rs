use std::cell::Cell;
use std::rc::Rc;

use rstest::rstest;

use gpui::{
    Context, FocusHandle, InteractiveElement, IntoElement, Modifiers, MouseButton, ParentElement,
    Pixels, Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};

use crate::Icon;
use crate::dropdown::{dropdown, dropdown_surface};
use crate::menu::{context_menu, menu_button};
use crate::overlay::{anchored_popover, overlay};
use crate::palette::FORGE_DEFAULT;
use crate::test_support::{in_test_app, install_presentation};

const OPENED_NEAR_THE_CORNER: Pixels = px(10.0);
const OUTSIDE_X: Pixels = px(400.0);
const OUTSIDE_Y: Pixels = px(300.0);

#[derive(Clone, Copy, Debug)]
enum Surface {
    Modal,
    Popover,
    Dropdown,
    MenuButton,
    ContextMenu,
}

struct Host {
    surface: Surface,
    focus: FocusHandle,
    dismissals: Rc<Cell<usize>>,
    host_modal_dismissals: Option<Rc<Cell<usize>>>,
}

impl Render for Host {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let dismissals = self.dismissals.clone();
        let dismiss = move |_: &mut Window, _: &mut gpui::App| dismissals.set(dismissals.get() + 1);
        let corner = point(OPENED_NEAR_THE_CORNER, OPENED_NEAR_THE_CORNER);
        let surface = match self.surface {
            Surface::Modal => overlay(div().track_focus(&self.focus), &FORGE_DEFAULT)
                .on_dismiss("contract-modal", dismiss)
                .into_any_element(),
            Surface::Popover => anchored_popover(corner, div())
                .on_dismiss(dismiss)
                .dismiss_on_escape(&self.focus)
                .into_any_element(),
            Surface::Dropdown => div()
                .relative()
                .child(
                    dropdown(dropdown_surface(&FORGE_DEFAULT))
                        .on_dismiss(dismiss)
                        .dismiss_on_escape(&self.focus),
                )
                .into_any_element(),
            Surface::MenuButton => menu_button(Icon::Check, true, &FORGE_DEFAULT)
                .on_dismiss(dismiss)
                .into_any_element(),
            Surface::ContextMenu => context_menu(corner, &FORGE_DEFAULT)
                .on_dismiss(dismiss)
                .dismiss_on_escape(&self.focus)
                .into_any_element(),
        };
        let root = div().size_full();
        match self.host_modal_dismissals.clone() {
            Some(modal_dismissals) => root.child(
                overlay(div().relative().child(surface), &FORGE_DEFAULT)
                    .on_dismiss("contract-host-modal", move |_, _| {
                        modal_dismissals.set(modal_dismissals.get() + 1)
                    }),
            ),
            None => root.child(surface),
        }
    }
}

struct Opened<'a> {
    dismissals: Rc<Cell<usize>>,
    vcx: &'a mut VisualTestContext,
}

fn open(cx: &mut TestAppContext, surface: Surface) -> Opened<'_> {
    open_hosted(cx, surface, None)
}

fn open_hosted(
    cx: &mut TestAppContext,
    surface: Surface,
    host_modal_dismissals: Option<Rc<Cell<usize>>>,
) -> Opened<'_> {
    install_presentation(cx);
    let dismissals = Rc::new(Cell::new(0));
    let seen = dismissals.clone();
    let (host, vcx) = cx.add_window_view(move |_window, cx| Host {
        surface,
        focus: cx.focus_handle(),
        dismissals: seen,
        host_modal_dismissals,
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.focus(&host.read(cx).focus.clone(), cx));
    vcx.run_until_parked();
    Opened { dismissals, vcx }
}

mod outside_click {
    use super::*;

    #[rstest]
    #[case::modal(Surface::Modal)]
    #[case::popover(Surface::Popover)]
    #[case::dropdown(Surface::Dropdown)]
    #[case::menu_button(Surface::MenuButton)]
    #[case::context_menu(Surface::ContextMenu)]
    fn dismisses_surface_once(#[case] surface: Surface) {
        in_test_app(move |cx| {
            let opened = open(cx, surface);

            opened
                .vcx
                .simulate_click(point(OUTSIDE_X, OUTSIDE_Y), Modifiers::none());

            assert_eq!(opened.dismissals.get(), 1);
        });
    }
}

mod escape {
    use super::*;

    #[rstest]
    #[case::modal(Surface::Modal)]
    #[case::popover(Surface::Popover)]
    #[case::dropdown(Surface::Dropdown)]
    #[case::menu_button(Surface::MenuButton)]
    #[case::context_menu(Surface::ContextMenu)]
    fn dismisses_surface_once(#[case] surface: Surface) {
        in_test_app(move |cx| {
            let opened = open(cx, surface);

            opened.vcx.simulate_keystrokes("escape");

            assert_eq!(opened.dismissals.get(), 1);
        });
    }

    #[rstest]
    #[case::popover(Surface::Popover)]
    #[case::dropdown(Surface::Dropdown)]
    #[case::menu_button(Surface::MenuButton)]
    #[case::context_menu(Surface::ContextMenu)]
    fn closes_surface_opened_from_modal_keeping_modal_open(#[case] surface: Surface) {
        in_test_app(move |cx| {
            let modal_dismissals = Rc::new(Cell::new(0));
            let opened = open_hosted(cx, surface, Some(modal_dismissals.clone()));

            opened.vcx.simulate_keystrokes("escape");

            assert_eq!((opened.dismissals.get(), modal_dismissals.get()), (1, 0));
        });
    }

    #[rstest]
    #[case::row_kept(false)]
    #[case::row_removed(true)]
    fn returns_focus_from_closed_menu_button(#[case] dismiss_removes_the_button: bool) {
        in_test_app(move |cx| {
            install_presentation(cx);
            let (host, vcx) = cx.add_window_view(move |_window, cx| MenuHost {
                earlier_focus: cx.focus_handle(),
                dismiss_removes_the_button,
                menu_open: false,
                button_shown: true,
            });
            vcx.run_until_parked();
            let earlier_focus = host.read_with(vcx, |host, _| host.earlier_focus.clone());
            vcx.update(|window, cx| window.focus(&earlier_focus, cx));
            host.update(vcx, |host, cx| {
                host.menu_open = true;
                cx.notify();
            });
            vcx.run_until_parked();
            vcx.update(|window, _| assert!(!earlier_focus.is_focused(window)));

            vcx.simulate_keystrokes("escape");

            assert!(!host.read_with(vcx, |host, _| host.menu_open));
            vcx.update(|window, _| assert!(earlier_focus.is_focused(window)));
        });
    }
}

mod other_keys {
    use super::*;

    #[rstest]
    #[case::modal(Surface::Modal)]
    #[case::popover(Surface::Popover)]
    #[case::dropdown(Surface::Dropdown)]
    #[case::menu_button(Surface::MenuButton)]
    #[case::context_menu(Surface::ContextMenu)]
    fn leave_surface_open(#[case] surface: Surface) {
        in_test_app(move |cx| {
            let opened = open(cx, surface);

            opened.vcx.simulate_keystrokes("a enter down");

            assert_eq!(opened.dismissals.get(), 0);
        });
    }
}

mod right_click_outside {
    use super::*;

    fn right_click_outside(cx: &mut TestAppContext, surface: Surface) -> usize {
        let opened = open(cx, surface);
        let outside = point(OUTSIDE_X, OUTSIDE_Y);

        opened
            .vcx
            .simulate_mouse_down(outside, MouseButton::Right, Modifiers::none());
        opened
            .vcx
            .simulate_mouse_up(outside, MouseButton::Right, Modifiers::none());
        opened.vcx.run_until_parked();
        opened.dismissals.get()
    }

    #[gpui::test]
    fn dismisses_context_menu(cx: &mut TestAppContext) {
        assert_eq!(right_click_outside(cx, Surface::ContextMenu), 1);
    }

    #[rstest]
    #[case::popover(Surface::Popover)]
    #[case::dropdown(Surface::Dropdown)]
    #[case::menu_button(Surface::MenuButton)]
    fn keeps_other_surface_open(#[case] surface: Surface) {
        in_test_app(move |cx| assert_eq!(right_click_outside(cx, surface), 0));
    }
}

struct MenuHost {
    earlier_focus: FocusHandle,
    dismiss_removes_the_button: bool,
    menu_open: bool,
    button_shown: bool,
}

impl Render for MenuHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let removes_the_button = self.dismiss_removes_the_button;
        let button = self.button_shown.then(|| {
            menu_button(Icon::Check, self.menu_open, &FORGE_DEFAULT).on_dismiss(move |_, cx| {
                view.update(cx, |host, cx| {
                    host.menu_open = false;
                    host.button_shown = !removes_the_button;
                    cx.notify();
                });
            })
        });
        div()
            .size_full()
            .track_focus(&self.earlier_focus)
            .children(button)
    }
}
