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
