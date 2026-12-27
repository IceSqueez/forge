use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use forge_storage::SettingDisclosure::Kind;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{JsonDocument, Setting, SettingsRepo, write_setting};
use gpui::{
    App, AppContext, Bounds, Context, DisplayId, Entity, Global, Pixels, PlatformDisplay,
    Subscription, Task, Window, WindowBounds, point, px, size,
};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

const SAVE_DEBOUNCE: Duration = Duration::from_millis(250);
pub(crate) const WINDOW_PLACEMENT: Setting<JsonDocument<Option<WindowPlacement>>> = Setting::new(
    "app.window_placement",
    JsonDocument::new(),
    MachineLocal,
    Kind,
);

const WAYLAND_COMPOSITOR: &str = "Wayland";
const FIRST_LAUNCH_SIZE: gpui::Size<Pixels> = size(px(1080.0), px(720.0));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WindowMode {
    Windowed,
    Maximized,
    Fullscreen,
}

impl WindowMode {
    fn with_restore_bounds(self, bounds: Bounds<Pixels>) -> WindowBounds {
        match self {
            Self::Windowed => WindowBounds::Windowed(bounds),
            Self::Maximized => WindowBounds::Maximized(bounds),
            Self::Fullscreen => WindowBounds::Fullscreen(bounds),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct WindowPlacement {
    mode: WindowMode,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    display_uuid: Option<String>,
}

impl WindowPlacement {
    fn capture(bounds: WindowBounds, display_uuid: Option<String>) -> Self {
        let (mode, rect) = match bounds {
            WindowBounds::Windowed(rect) => (WindowMode::Windowed, rect),
            WindowBounds::Maximized(rect) => (WindowMode::Maximized, rect),
            WindowBounds::Fullscreen(rect) => (WindowMode::Fullscreen, rect),
        };
        Self {
            mode,
            x: rect.origin.x.as_f32(),
            y: rect.origin.y.as_f32(),
            width: rect.size.width.as_f32(),
            height: rect.size.height.as_f32(),
            display_uuid,
        }
    }

    fn restore_rect(&self) -> Option<Bounds<Pixels>> {
        let finite = [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite());
        (finite && self.width > 0.0 && self.height > 0.0).then(|| {
            Bounds::new(
                point(px(self.x), px(self.y)),
                size(px(self.width), px(self.height)),
            )
        })
    }
}

struct DisplayArea {
    id: DisplayId,
    uuid: Option<String>,
    bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
}

impl DisplayArea {
    fn of(display: &dyn PlatformDisplay) -> Self {
        Self {
            id: display.id(),
            uuid: display_uuid(display),
            bounds: display.bounds(),
            visible: display.visible_bounds(),
        }
    }
}

#[derive(Debug, PartialEq)]
struct RestoredPlacement {
    bounds: WindowBounds,
    display_id: Option<DisplayId>,
}

fn restore_placement(
    saved: &WindowPlacement,
    displays: &[DisplayArea],
    origin_honored: bool,
) -> Option<RestoredPlacement> {
    let rect = saved.restore_rect()?;
    let saved_display = saved.display_uuid.as_deref().and_then(|uuid| {
        displays
            .iter()
            .find(|display| display.uuid.as_deref() == Some(uuid))
    });
    if origin_honored {
        let display = saved_display?;
        if !rect.intersects(&display.bounds) {
            return None;
        }
        return Some(RestoredPlacement {
            bounds: saved
                .mode
                .with_restore_bounds(clamp_into(rect, display.visible)),
            display_id: Some(display.id),
        });
    }
    let size_limit = saved_display
        .or_else(|| displays.first())
        .map(|display| display.visible.size);
    let restored_size = size_limit.map_or(rect.size, |limit| rect.size.min(&limit));
    Some(RestoredPlacement {
        bounds: saved
            .mode
            .with_restore_bounds(Bounds::new(point(px(0.0), px(0.0)), restored_size)),
        display_id: None,
    })
}

fn clamp_into(rect: Bounds<Pixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
    let fitted = rect.size.min(&area.size);
    let furthest_x = area.origin.x + area.size.width - fitted.width;
    let furthest_y = area.origin.y + area.size.height - fitted.height;
    Bounds::new(
        point(
            rect.origin.x.min(furthest_x).max(area.origin.x),
            rect.origin.y.min(furthest_y).max(area.origin.y),
        ),
        fitted,
    )
}

fn display_uuid(display: &dyn PlatformDisplay) -> Option<String> {
    display.uuid().ok().map(|uuid| uuid.to_string())
}

fn compositor_is_wayland(cx: &App) -> bool {
    cx.compositor_name() == WAYLAND_COMPOSITOR
}

pub(crate) fn initial_window_bounds(
    saved: Option<&WindowPlacement>,
    cx: &App,
) -> (WindowBounds, Option<DisplayId>) {
    let displays: Vec<DisplayArea> = cx
        .displays()
        .iter()
        .map(|display| DisplayArea::of(display.as_ref()))
        .collect();
    let origin_honored = !compositor_is_wayland(cx);
    match saved.and_then(|saved| restore_placement(saved, &displays, origin_honored)) {
        Some(restored) => (restored.bounds, restored.display_id),
        None => (
            WindowBounds::Windowed(Bounds::centered(None, FIRST_LAUNCH_SIZE, cx)),
            None,
        ),
    }
}

struct WindowPlacementTracking {
    _recorder: Entity<WindowPlacementRecorder>,
}

impl Global for WindowPlacementTracking {}

pub(crate) fn track_window_placement(
    window: &mut Window,
    settings: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    persisted: Option<WindowPlacement>,
    cx: &mut App,
) {
    let recorder =
        cx.new(|cx| WindowPlacementRecorder::new(window, settings, rt_handle, persisted, cx));
    cx.set_global(WindowPlacementTracking {
        _recorder: recorder,
    });
}

struct WindowPlacementRecorder {
    settings: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    latest: Option<WindowPlacement>,
    persisted: Option<WindowPlacement>,
    pending_save: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl WindowPlacementRecorder {
    fn new(
        window: &mut Window,
        settings: Arc<dyn SettingsRepo>,
        rt_handle: Handle,
        persisted: Option<WindowPlacement>,
        cx: &mut Context<Self>,
    ) -> Self {
        let bounds_changed =
            cx.observe_window_bounds(window, |this, window, cx| this.record(window, cx));
        let quitting = cx.on_app_quit(|this, _cx| this.flush());
        Self {
            settings,
            rt_handle,
            latest: None,
            persisted,
            pending_save: None,
            _subscriptions: [bounds_changed, quitting],
        }
    }

    fn record(&mut self, window: &Window, cx: &mut Context<Self>) {
        let display_uuid = window
            .display(cx)
            .and_then(|display| display_uuid(display.as_ref()));
        self.latest = Some(WindowPlacement::capture(
            window.inner_window_bounds(),
            display_uuid,
        ));
        if self.pending_save.is_some() {
            return;
        }
        self.pending_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            this.update(cx, |this, _cx| {
                this.pending_save = None;
                this.persist_latest();
            })
            .ok();
        }));
    }

    fn persist_latest(&mut self) -> Option<JoinHandle<()>> {
        let latest = self.latest.clone()?;
        if self.persisted.as_ref() == Some(&latest) {
            return None;
        }
        self.persisted = Some(latest.clone());
        let settings = Arc::clone(&self.settings);
        Some(self.rt_handle.spawn(async move {
            if let Err(err) =
                write_setting(settings.as_ref(), &WINDOW_PLACEMENT, &Some(latest)).await
            {
                tracing::warn!(error = %err, "failed to persist window placement");
            }
        }))
    }

    fn flush(&mut self) -> impl Future<Output = ()> + use<> {
        self.pending_save = None;
        let write = self.persist_latest();
        async move {
            if let Some(write) = write
                && let Err(error) = write.await
            {
                tracing::warn!(%error, "window placement save task failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const PRIMARY_ID: u64 = 1;
    const SECONDARY_ID: u64 = 2;
    const PRIMARY_UUID: &str = "primary-display";
    const SECONDARY_UUID: &str = "secondary-display";
    const UNKNOWN_UUID: &str = "unplugged-display";
    const PRIMARY_WIDTH: f32 = 1920.0;
    const PRIMARY_HEIGHT: f32 = 1080.0;
    const PRIMARY_TOP_BAR: f32 = 32.0;
    const SECONDARY_WIDTH: f32 = 2560.0;
    const SECONDARY_HEIGHT: f32 = 1440.0;
    const WINDOW_WIDTH: f32 = 800.0;
    const WINDOW_HEIGHT: f32 = 600.0;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn primary() -> DisplayArea {
        DisplayArea {
            id: DisplayId::new(PRIMARY_ID),
            uuid: Some(PRIMARY_UUID.to_string()),
            bounds: rect(0.0, 0.0, PRIMARY_WIDTH, PRIMARY_HEIGHT),
            visible: rect(
                0.0,
                PRIMARY_TOP_BAR,
                PRIMARY_WIDTH,
                PRIMARY_HEIGHT - PRIMARY_TOP_BAR,
            ),
        }
    }

    fn secondary() -> DisplayArea {
        let area = rect(PRIMARY_WIDTH, 0.0, SECONDARY_WIDTH, SECONDARY_HEIGHT);
        DisplayArea {
            id: DisplayId::new(SECONDARY_ID),
            uuid: Some(SECONDARY_UUID.to_string()),
            bounds: area,
            visible: area,
        }
    }

    fn two_displays() -> Vec<DisplayArea> {
        vec![primary(), secondary()]
    }

    fn placement(
        mode: WindowMode,
        bounds: Bounds<Pixels>,
        display_uuid: Option<&str>,
    ) -> WindowPlacement {
        WindowPlacement {
            mode,
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
            display_uuid: display_uuid.map(str::to_string),
        }
    }

    fn windowed(bounds: Bounds<Pixels>, display_uuid: Option<&str>) -> WindowPlacement {
        placement(WindowMode::Windowed, bounds, display_uuid)
    }

    fn restored_windowed(bounds: Bounds<Pixels>, display_id: u64) -> Option<RestoredPlacement> {
        Some(RestoredPlacement {
            bounds: WindowBounds::Windowed(bounds),
            display_id: Some(DisplayId::new(display_id)),
        })
    }

    fn window_at(x: f32, y: f32) -> Bounds<Pixels> {
        rect(x, y, WINDOW_WIDTH, WINDOW_HEIGHT)
    }

    mod restore_with_honored_origin {
        use super::*;

        #[rstest]
        #[case::inside_secondary_display_keeps_exact_bounds(
            windowed(window_at(2000.0, 100.0), Some(SECONDARY_UUID)),
            restored_windowed(window_at(2000.0, 100.0), SECONDARY_ID)
        )]
        #[case::partly_off_right_edge_is_pulled_back(
            windowed(window_at(PRIMARY_WIDTH - WINDOW_WIDTH / 2.0, 100.0), Some(PRIMARY_UUID)),
            restored_windowed(window_at(PRIMARY_WIDTH - WINDOW_WIDTH, 100.0), PRIMARY_ID)
        )]
        #[case::one_pixel_overlap_restores_on_display(
            windowed(window_at(PRIMARY_WIDTH - 1.0, 100.0), Some(PRIMARY_UUID)),
            restored_windowed(window_at(PRIMARY_WIDTH - WINDOW_WIDTH, 100.0), PRIMARY_ID)
        )]
        #[case::under_top_bar_is_pushed_into_visible_area(
            windowed(window_at(100.0, 0.0), Some(PRIMARY_UUID)),
            restored_windowed(window_at(100.0, PRIMARY_TOP_BAR), PRIMARY_ID)
        )]
        #[case::partly_off_top_left_corner_is_pulled_back(
            windowed(window_at(-100.0, -100.0), Some(PRIMARY_UUID)),
            restored_windowed(window_at(0.0, PRIMARY_TOP_BAR), PRIMARY_ID)
        )]
        #[case::larger_than_visible_area_is_fitted(
            windowed(
                rect(
                    PRIMARY_WIDTH,
                    0.0,
                    SECONDARY_WIDTH + WINDOW_WIDTH,
                    SECONDARY_HEIGHT + WINDOW_HEIGHT
                ),
                Some(SECONDARY_UUID)
            ),
            restored_windowed(
                rect(PRIMARY_WIDTH, 0.0, SECONDARY_WIDTH, SECONDARY_HEIGHT),
                SECONDARY_ID
            )
        )]
        fn places_window_on_its_saved_display(
            #[case] saved: WindowPlacement,
            #[case] expected: Option<RestoredPlacement>,
        ) {
            assert_eq!(restore_placement(&saved, &two_displays(), true), expected);
        }

        #[rstest]
        #[case::rect_on_other_display(windowed(window_at(2000.0, 100.0), Some(PRIMARY_UUID)))]
        #[case::rect_only_touches_saved_display_edge(windowed(
            window_at(PRIMARY_WIDTH, 100.0),
            Some(PRIMARY_UUID)
        ))]
        #[case::saved_display_disconnected(windowed(window_at(100.0, 100.0), Some(UNKNOWN_UUID)))]
        #[case::no_saved_display(windowed(window_at(100.0, 100.0), None))]
        fn rejects_unplaceable_saved_display(#[case] saved: WindowPlacement) {
            assert_eq!(restore_placement(&saved, &two_displays(), true), None);
        }
    }

    mod restore_without_honored_origin {
        use super::*;

        const WIDER_THAN_PRIMARY: f32 = PRIMARY_WIDTH + WINDOW_WIDTH / 2.0;
        const TALLER_THAN_PRIMARY: f32 = PRIMARY_HEIGHT;
        const PRIMARY_VISIBLE_HEIGHT: f32 = PRIMARY_HEIGHT - PRIMARY_TOP_BAR;

        fn oversized_at(x: f32, display_uuid: Option<&str>) -> WindowPlacement {
            windowed(
                rect(x, 300.0, WIDER_THAN_PRIMARY, TALLER_THAN_PRIMARY),
                display_uuid,
            )
        }

        #[rstest]
        #[case::saved_display_bounds_size(
            oversized_at(2000.0, Some(SECONDARY_UUID)),
            two_displays(),
            rect(0.0, 0.0, WIDER_THAN_PRIMARY, TALLER_THAN_PRIMARY)
        )]
        #[case::unknown_saved_display_falls_back_to_first_display(
            oversized_at(500.0, Some(UNKNOWN_UUID)),
            two_displays(),
            rect(0.0, 0.0, PRIMARY_WIDTH, PRIMARY_VISIBLE_HEIGHT)
        )]
        #[case::no_saved_display_falls_back_to_first_display(
            oversized_at(500.0, None),
            two_displays(),
            rect(0.0, 0.0, PRIMARY_WIDTH, PRIMARY_VISIBLE_HEIGHT)
        )]
        #[case::fitting_size_is_kept(
            windowed(window_at(500.0, 300.0), Some(PRIMARY_UUID)),
            two_displays(),
            rect(0.0, 0.0, WINDOW_WIDTH, WINDOW_HEIGHT)
        )]
        #[case::no_displays_keeps_saved_size(
            oversized_at(500.0, Some(PRIMARY_UUID)),
            Vec::new(),
            rect(0.0, 0.0, WIDER_THAN_PRIMARY, TALLER_THAN_PRIMARY)
        )]
        fn zeroes_origin_fitting_size(
            #[case] saved: WindowPlacement,
            #[case] displays: Vec<DisplayArea>,
            #[case] expected: Bounds<Pixels>,
        ) {
            assert_eq!(
                restore_placement(&saved, &displays, false),
                Some(RestoredPlacement {
                    bounds: WindowBounds::Windowed(expected),
                    display_id: None,
                })
            );
        }
    }

    mod restore_placement {
        use super::*;

        fn valid() -> WindowPlacement {
            windowed(window_at(100.0, 100.0), Some(PRIMARY_UUID))
        }

        #[rstest]
        fn rejects_non_finite_or_non_positive_geometry(
            #[values(
                WindowPlacement { x: f32::NAN, ..valid() },
                WindowPlacement { y: f32::INFINITY, ..valid() },
                WindowPlacement { width: f32::NAN, ..valid() },
                WindowPlacement { height: f32::INFINITY, ..valid() },
                WindowPlacement { width: f32::NEG_INFINITY, ..valid() },
                WindowPlacement { width: 0.0, ..valid() },
                WindowPlacement { height: 0.0, ..valid() },
                WindowPlacement { width: -1.0, ..valid() },
                WindowPlacement { height: -1.0, ..valid() }
            )]
            saved: WindowPlacement,
            #[values(true, false)] origin_honored: bool,
        ) {
            assert_eq!(
                super::super::restore_placement(&saved, &two_displays(), origin_honored),
                None
            );
        }

        #[rstest]
        #[case::windowed(WindowMode::Windowed, WindowBounds::Windowed)]
        #[case::maximized(WindowMode::Maximized, WindowBounds::Maximized)]
        #[case::fullscreen(WindowMode::Fullscreen, WindowBounds::Fullscreen)]
        fn maps_mode_to_its_window_bounds_variant(
            #[case] mode: WindowMode,
            #[case] variant: fn(Bounds<Pixels>) -> WindowBounds,
        ) {
            let bounds = window_at(100.0, 100.0);
            let saved = placement(mode, bounds, Some(PRIMARY_UUID));

            let restored = super::super::restore_placement(&saved, &two_displays(), true)
                .map(|restored| restored.bounds);

            assert_eq!(restored, Some(variant(bounds)));
        }

        #[rstest]
        #[case::windowed(WindowBounds::Windowed)]
        #[case::maximized(WindowBounds::Maximized)]
        #[case::fullscreen(WindowBounds::Fullscreen)]
        fn round_trips_captured_window_bounds(#[case] variant: fn(Bounds<Pixels>) -> WindowBounds) {
            let original = variant(window_at(2000.0, 100.0));

            let captured = WindowPlacement::capture(original, Some(SECONDARY_UUID.to_string()));

            assert_eq!(
                super::super::restore_placement(&captured, &two_displays(), true),
                Some(RestoredPlacement {
                    bounds: original,
                    display_id: Some(DisplayId::new(SECONDARY_ID)),
                })
            );
        }
    }

    mod placement_json {
        use super::*;

        fn saved(mode: WindowMode, display_uuid: Option<&str>) -> WindowPlacement {
            placement(
                mode,
                rect(-1280.0, 50.5, WINDOW_WIDTH, WINDOW_HEIGHT),
                display_uuid,
            )
        }

        #[rstest]
        #[case::windowed(WindowMode::Windowed, "windowed")]
        #[case::maximized(WindowMode::Maximized, "maximized")]
        #[case::fullscreen(WindowMode::Fullscreen, "fullscreen")]
        fn writes_snake_case_mode(#[case] mode: WindowMode, #[case] wire_name: &str) {
            let json = serde_json::to_value(saved(mode, None)).expect("placement serializes");

            assert_eq!(json["mode"], wire_name);
        }

        #[rstest]
        #[case::windowed_on_primary(WindowMode::Windowed, Some(PRIMARY_UUID))]
        #[case::maximized_without_display(WindowMode::Maximized, None)]
        #[case::fullscreen_on_secondary(WindowMode::Fullscreen, Some(SECONDARY_UUID))]
        fn round_trips(#[case] mode: WindowMode, #[case] display_uuid: Option<&str>) {
            let original = saved(mode, display_uuid);
            let json = serde_json::to_value(&original).expect("placement serializes");

            let back: WindowPlacement =
                serde_json::from_value(json).expect("placement deserializes");

            assert_eq!(back, original);
        }
    }
}
