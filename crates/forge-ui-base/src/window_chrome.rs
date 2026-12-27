use forge_components::{at_window_rem, design_px, design_rems};
use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{Flag, Setting};
use gpui::{App, Decorations, Global, Pixels, Rems, Window, WindowDecorations};

pub const TITLEBAR_HEIGHT: Rems = design_rems(32.0);
const TRAFFIC_LIGHT_CLEARANCE: Pixels = design_px(TITLEBAR_HEIGHT);

pub const INTEGRATED_BY_DEFAULT: bool = true;

pub const APPLIES_LIVE: bool = cfg!(target_os = "linux");

pub const INTEGRATED_TITLEBAR: Setting<Flag> = Setting::new(
    "app.integrated_titlebar",
    Flag {
        default: INTEGRATED_BY_DEFAULT,
    },
    MachineLocal,
    Verbatim,
);

#[derive(Clone, Copy, Debug)]
pub struct TitlebarChoice {
    chosen_integrated: bool,
    launched_integrated: bool,
}

impl Global for TitlebarChoice {}

impl TitlebarChoice {
    pub fn launched(integrated: bool) -> Self {
        Self {
            chosen_integrated: integrated,
            launched_integrated: integrated,
        }
    }

    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>()
            .copied()
            .unwrap_or_else(|| Self::launched(INTEGRATED_BY_DEFAULT))
    }

    pub fn integrated(self) -> bool {
        self.chosen_integrated
    }

    pub fn choose(self, integrated: bool) -> Self {
        Self {
            chosen_integrated: integrated,
            ..self
        }
    }

    pub fn restart_pending(self) -> bool {
        !APPLIES_LIVE && self.chosen_integrated != self.launched_integrated
    }

    fn launched_integrated(self) -> bool {
        self.launched_integrated
    }
}

pub fn requested_decorations(integrated: bool) -> WindowDecorations {
    if integrated {
        WindowDecorations::Client
    } else {
        WindowDecorations::Server
    }
}

pub fn apply_titlebar_choice(integrated: bool, window: &mut Window) {
    if APPLIES_LIVE {
        window.request_decorations(requested_decorations(integrated));
    }
}

pub fn forge_titlebar_shown(window: &Window, cx: &App) -> bool {
    if APPLIES_LIVE {
        client_decorated(window) || TitlebarChoice::current(cx).integrated()
    } else {
        TitlebarChoice::current(cx).launched_integrated()
    }
}

pub fn forge_window_controls_shown(window: &Window, cx: &App) -> bool {
    if APPLIES_LIVE {
        client_decorated(window)
    } else {
        !cfg!(target_os = "macos") && forge_titlebar_shown(window, cx)
    }
}

fn client_decorated(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

pub fn repaint_on_decoration_change(window: &Window) {
    window
        .observe_window_appearance(|window, _| window.refresh())
        .detach();
}

pub fn titlebar_height(window: &Window) -> Pixels {
    at_window_rem(TITLEBAR_HEIGHT, window).max(TRAFFIC_LIGHT_CLEARANCE)
}

pub(crate) fn titlebar_extent(window: &Window, cx: &App) -> Pixels {
    if forge_titlebar_shown(window, cx) {
        titlebar_height(window)
    } else {
        Pixels::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::{APPLIES_LIVE, TitlebarChoice, forge_titlebar_shown};

    mod restart_pending {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::launched_integrated(true)]
        #[case::launched_native(false)]
        fn set_only_where_switch_cannot_apply_live(#[case] launched: bool) {
            let switched = TitlebarChoice::launched(launched).choose(!launched);

            assert_eq!(switched.restart_pending(), !APPLIES_LIVE);
        }

        #[rstest]
        #[case::launched_integrated(true)]
        #[case::launched_native(false)]
        fn cleared_when_launched_mode_chosen_again(#[case] launched: bool) {
            let returned = TitlebarChoice::launched(launched)
                .choose(!launched)
                .choose(launched);

            assert!(!returned.restart_pending());
        }
    }

    fn titlebar_shown_after(choice: TitlebarChoice, cx: &mut gpui::TestAppContext) -> bool {
        cx.update(|cx| cx.set_global(choice));
        cx.add_empty_window()
            .update(|window, cx| forge_titlebar_shown(window, cx))
    }

    mod server_decorated_window {
        use super::*;

        #[cfg(target_os = "linux")]
        #[gpui::test]
        fn forge_titlebar_follows_live_choice(cx: &mut gpui::TestAppContext) {
            let shown = (
                titlebar_shown_after(TitlebarChoice::launched(true).choose(false), cx),
                titlebar_shown_after(TitlebarChoice::launched(false).choose(true), cx),
            );

            assert_eq!(shown, (false, true));
        }

        #[cfg(target_os = "linux")]
        #[gpui::test]
        fn never_draws_forge_window_controls(cx: &mut gpui::TestAppContext) {
            cx.update(|cx| cx.set_global(TitlebarChoice::launched(true)));

            let controls = cx
                .add_empty_window()
                .update(|window, cx| super::super::forge_window_controls_shown(window, cx));

            assert!(!controls);
        }
    }

    #[cfg(not(target_os = "linux"))]
    #[gpui::test]
    fn forge_titlebar_keeps_launched_mode_until_restart(cx: &mut gpui::TestAppContext) {
        let shown = (
            titlebar_shown_after(TitlebarChoice::launched(true).choose(false), cx),
            titlebar_shown_after(TitlebarChoice::launched(false).choose(true), cx),
        );

        assert_eq!(shown, (true, false));
    }
}
