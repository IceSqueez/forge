const OUTSIDE_TOOLBAR_HEIGHT: f32 = 40.0;
const FOCUS_HOPS_AFTER_A_CLICK: usize = 3;

struct ScreenUnderRoot<V> {
    root: gpui::FocusHandle,
    screen: gpui::Entity<V>,
    _forward: gpui::Subscription,
}

impl<V: gpui::Render> gpui::Render for ScreenUnderRoot<V> {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        _cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{InteractiveElement, ParentElement, Styled, div, px};
        div()
            .track_focus(&self.root)
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().w_full().h(px(OUTSIDE_TOOLBAR_HEIGHT)))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .child(self.screen.clone()),
            )
    }
}

pub fn open_under_root<V: gpui::Render>(
    cx: &mut gpui::TestAppContext,
    screen: impl FnOnce(&mut gpui::App) -> gpui::Entity<V>,
) -> (gpui::Entity<V>, &mut gpui::VisualTestContext) {
    cx.update(crate::register_key_bindings);
    let (root, vcx) = cx.add_window_view(|window, cx| {
        let root = cx.focus_handle();
        let forward = crate::forward_root_focus_to_list(&root, window, cx);
        ScreenUnderRoot {
            root,
            screen: screen(cx),
            _forward: forward,
        }
    });
    vcx.update(|window, _| window.activate_window());
    settle_focus(vcx);
    let screen = root.read_with(vcx, |root, _| root.screen.clone());
    (screen, vcx)
}

pub fn settle_focus(vcx: &mut gpui::VisualTestContext) {
    for _ in 0..FOCUS_HOPS_AFTER_A_CLICK {
        vcx.run_until_parked();
        vcx.update(|_, _| {});
    }
    vcx.run_until_parked();
}

pub fn click_outside_the_list(vcx: &mut gpui::VisualTestContext) {
    vcx.simulate_click(
        gpui::point(gpui::px(1.0), gpui::px(OUTSIDE_TOOLBAR_HEIGHT / 2.0)),
        gpui::Modifiers::none(),
    );
    settle_focus(vcx);
}
