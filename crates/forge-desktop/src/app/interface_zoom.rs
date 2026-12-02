use forge_components::{
    DEFAULT_ZOOM_PERCENT, InterfaceZoom, MAX_ZOOM_PERCENT, MIN_ZOOM_PERCENT, apply_interface_zoom,
};
use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{Count, Setting};
use gpui::{App, Window};

pub(crate) const INTERFACE_ZOOM: Setting<Count> = Setting::new(
    "app.interface_zoom",
    Count {
        default: DEFAULT_ZOOM_PERCENT as u32,
        min: MIN_ZOOM_PERCENT as u32,
        max: MAX_ZOOM_PERCENT as u32,
        unclamped: None,
    },
    MachineLocal,
    Verbatim,
);

pub(crate) fn follow_interface_zoom(window: &mut Window, cx: &mut App) {
    apply_interface_zoom(window, cx);
    cx.observe_global::<InterfaceZoom>(App::refresh_windows)
        .detach();
}
