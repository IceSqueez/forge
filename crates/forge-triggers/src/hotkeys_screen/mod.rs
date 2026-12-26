use forge_components::FONT_LABEL;
use forge_components::design_rems;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::EventBus;
use forge_components::RevealsFocusIn;
use forge_components::{
    ActivePresentation, BreadcrumbCrumb, Icon, ToastKind, icon, page_frame, scaled, tr,
};
use forge_events::{Event, EventSource, TypedEvent};
use forge_hotkey::HotkeyClient;
use forge_hotkey::vocabulary::{HotkeyEnableFailed, HotkeyPressed, event_kinds as hotkey_kinds};
use forge_storage::{DataProvider, SettingsRepo, StorageError};
use forge_types::TriggerInstanceId;
use gpui::{
    Context, EventEmitter, Pixels, Point, Rems, ScrollHandle, Task, Window, div, prelude::*, px,
};
use time::OffsetDateTime;

use crate::hotkey_failure::hotkey_failure;
use forge_binding_capture::ComboCapture;
use forge_binding_capture::{ClipKey, clip_keys, combo_holder};
use forge_binding_capture::{ShortcutOverrides, load_overrides, save_overrides};
use forge_components::PushToast;
use forge_host::integrations::BuiltinObject;
use forge_hotkey::HotkeyReconciler;
use forge_hotkey::{BindingRow, HotkeyEdge, conflict_count, load_bindings, registered_combos};
use forge_integration_lifecycle::IntegrationSlot;
use forge_integration_presence::hub_crumb;
use forge_ui_base::ListCursor;
use forge_ui_base::NavRequested;
use forge_ui_base::RepoFailure;
use forge_ui_base::SHORTCUTS;
use forge_ui_base::{BridgeFlow, Loadable, SnapshotWriter, WriteOutcome, drain_events};

mod action_modal;
mod app_row;
mod app_shortcuts;
mod binding_row;
mod binding_writes;
mod capture;
mod conflict;
mod delete;
mod footer;
mod hero;
mod list;
mod row_style;
mod stats;

use action_modal::OpenModal;
use app_shortcuts::OpenAppModal;
use capture::Capture;
use conflict::ConflictPrompt;
use delete::DeletePrompt;
use list::RowKey;

const RELATIVE_TIME_TICK: Duration = Duration::from_secs(30);
const SCROLL_PAD_X: Pixels = px(22.0);
const SCROLL_PAD_Y: Pixels = px(18.0);

const LABEL_FS: Rems = FONT_LABEL;

const HEADER_GAP: Pixels = px(5.0);
const HEADER_GLYPH: Rems = design_rems(13.0);

struct LastFired {
    combo: String,
    at: OffsetDateTime,
}

pub struct HotkeysScreenView {
    client: Arc<HotkeyClient>,
    reconciler: Arc<HotkeyReconciler>,
    engine: Option<IntegrationSlot<BuiltinObject>>,
    backend: Arc<dyn DataProvider>,
    settings_repo: Arc<dyn SettingsRepo>,
    rt_handle: tokio::runtime::Handle,
    enabled: bool,
    bindings: Vec<BindingRow>,
    clip_keys: Vec<ClipKey>,
    shortcuts: Loadable<ShortcutOverrides>,
    shortcut_writer: SnapshotWriter,
    conflicts: usize,
    last_fired: Option<LastFired>,
    last_synthesized: Option<OffsetDateTime>,
    capture: Capture,
    key_capture: ComboCapture,
    conflict: Option<ConflictPrompt>,
    delete_prompt: Option<DeletePrompt>,
    modal: Option<OpenModal>,
    app_modal: Option<OpenAppModal>,
    menu_open: Option<RowKey>,
    menu_click_pos: Option<Point<Pixels>>,
    row_keys: ListCursor<RowKey>,
    scroll: ScrollHandle,
    _bus_bridge: Task<()>,
    _relative_time_tick: Task<()>,
}

impl HotkeysScreenView {
    pub fn new(
        reconciler: Arc<HotkeyReconciler>,
        engine: Option<IntegrationSlot<BuiltinObject>>,
        backend: Arc<dyn DataProvider>,
        settings_repo: Arc<dyn SettingsRepo>,
        bus: Arc<EventBus>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let bus_bridge = Self::spawn_bus_bridge(bus, cx);
        let client = Arc::clone(reconciler.client());
        let mut view = Self {
            enabled: client.is_enabled(),
            conflicts: conflict_count(&client),
            client,
            reconciler,
            engine,
            backend,
            settings_repo,
            shortcut_writer: SnapshotWriter::new(&rt_handle),
            rt_handle,
            bindings: Vec::new(),
            clip_keys: Vec::new(),
            shortcuts: Loadable::Loading,
            last_fired: None,
            last_synthesized: None,
            capture: Capture::Off,
            key_capture: ComboCapture::default(),
            conflict: None,
            delete_prompt: None,
            modal: None,
            app_modal: None,
            menu_open: None,
            menu_click_pos: None,
            row_keys: ListCursor::new(cx),
            scroll: ScrollHandle::new(),
            _bus_bridge: bus_bridge,
            _relative_time_tick: Self::spawn_relative_time_tick(cx),
        };
        view.load(cx);
        view.load_shortcuts(cx);
        view
    }

    fn spawn_relative_time_tick(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RELATIVE_TIME_TICK).await;
                let repainted = this.update(cx, |this, cx| {
                    if this.last_fired.is_some() {
                        cx.notify();
                    }
                });
                if repainted.is_err() {
                    break;
                }
            }
        })
    }

    fn spawn_bus_bridge(bus: Arc<EventBus>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            drain_events(&bus, cx, move |batch, cx| {
                if !batch
                    .iter()
                    .any(|event| event.kind.starts_with(hotkey_kinds::PREFIX))
                {
                    return BridgeFlow::Continue;
                }
                match this.update(cx, |this, cx| this.on_hotkey_events(batch, cx)) {
                    Ok(()) => BridgeFlow::Continue,
                    Err(_) => BridgeFlow::Stop,
                }
            })
            .await;
        })
    }

    fn on_hotkey_events(&mut self, batch: &[Event], cx: &mut Context<Self>) {
        for event in batch
            .iter()
            .filter(|event| event.source == EventSource::Hotkey)
        {
            if let Some(pressed) = HotkeyPressed::from_event(event) {
                self.last_fired = Some(LastFired {
                    combo: pressed.combo,
                    at: event.timestamp,
                });
            } else if let Some(failed) = HotkeyEnableFailed::from_event(event)
                && !failed.combos.is_empty()
            {
                cx.push_toast(
                    ToastKind::Warn,
                    tr!(
                        "hotkeys_toast_enable_partial",
                        count = i64::try_from(failed.combos.len()).unwrap_or(i64::MAX)
                    ),
                );
            }
        }
        self.refresh_from_client(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let registered = registered_combos(&self.client);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let clips = backend
                    .soundboard_clips_repo()
                    .list()
                    .await
                    .map_err(RepoFailure::from)?;
                let rows = load_bindings(backend, registered)
                    .await
                    .map_err(|error| hotkey_failure(&error))?;
                Ok((rows, clip_keys(&clips)))
            },
            |this, result, cx| this.apply_bindings(result, cx),
            cx,
        );
    }

    fn apply_bindings(
        &mut self,
        result: Result<(Vec<BindingRow>, Vec<ClipKey>), RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok((rows, clips)) => {
                self.bindings = rows;
                self.clip_keys = clips;
                self.refresh_from_client(cx);
            }
            Err(failure) => self.on_repo_error(&failure, cx),
        }
    }

    fn load_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcuts = Loadable::Loading;
        let repo = Arc::clone(&self.settings_repo);
        forge_ui_base::run_async(
            &self.rt_handle,
            load_overrides(repo),
            |this, result, cx| this.apply_shortcuts(result, cx),
            cx,
        );
        cx.notify();
    }

    fn rollback_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcuts = Loadable::Loading;
        let repo = Arc::clone(&self.settings_repo);
        forge_ui_base::run_async(
            &self.rt_handle,
            load_overrides(repo),
            |this, result, cx| {
                this.apply_shortcuts(result, cx);
                if let Some(shortcuts) = this.shortcuts.loaded() {
                    shortcuts.apply(cx);
                }
            },
            cx,
        );
        cx.notify();
    }

    fn apply_shortcuts(
        &mut self,
        result: Result<ShortcutOverrides, StorageError>,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = &result {
            tracing::warn!(error = %e, "failed to load keyboard shortcuts");
        }
        self.shortcuts = Loadable::settled(result);
        cx.notify();
    }

    fn persist_shortcuts(&mut self, cx: &mut Context<Self>) {
        let Some(shortcuts) = self.shortcuts.loaded() else {
            return;
        };
        shortcuts.apply(cx);
        let repo = Arc::clone(&self.settings_repo);
        let map = shortcuts.snapshot();
        self.shortcut_writer
            .write(save_overrides(repo, map), Self::on_shortcuts_written, cx);
        cx.notify();
    }

    fn on_shortcuts_written(&mut self, outcome: WriteOutcome, cx: &mut Context<Self>) {
        if let WriteOutcome::Failed(reason) = outcome {
            self.on_repo_error(&reason, cx);
            self.rollback_shortcuts(cx);
        }
    }

    fn refresh_from_client(&mut self, cx: &mut Context<Self>) {
        let registered = registered_combos(&self.client);
        for row in &mut self.bindings {
            row.registered = registered.iter().any(|(_, combo)| combo == &row.combo);
        }
        self.conflicts = conflict_count(&self.client);
        self.enabled = self.client.is_enabled();
        self.last_synthesized = self.client.last_synthesized_release();
        cx.notify();
    }

    fn on_repo_error(&mut self, failure: &RepoFailure, cx: &mut Context<Self>) {
        tracing::warn!(error = %failure, "hotkey binding operation failed");
        let message = failure.text();
        cx.push_toast(
            ToastKind::Error,
            tr!("hotkeys_toast_error", message = message.as_str()),
        );
        cx.notify();
    }

    fn enabled_count(&self) -> usize {
        self.bindings.iter().filter(|row| row.enabled()).count()
    }

    fn row_by_key(&self, key: TriggerInstanceId) -> Option<&BindingRow> {
        self.bindings.iter().find(|row| row.key == key)
    }

    fn row_of_instance(&self, instance_id: TriggerInstanceId) -> Option<&BindingRow> {
        self.bindings.iter().find(|row| {
            row.halves()
                .any(|(_, half)| half.instance_id == instance_id)
        })
    }

    fn locked_edge_for(&self, combo: &str) -> Option<HotkeyEdge> {
        combo_holder(&self.bindings, combo, None)
            .and_then(|row| row.free_edge())
            .map(HotkeyEdge::opposite)
    }

    fn global_count(&self) -> usize {
        self.bindings.iter().filter(|row| row.registered).count()
    }

    fn total_count(&self) -> usize {
        self.bindings.len() + SHORTCUTS.len()
    }

    fn active_count(&self) -> usize {
        self.enabled_count()
            + self
                .shortcuts
                .loaded()
                .map_or(0, ShortcutOverrides::bound_count)
    }
}

impl EventEmitter<NavRequested> for HotkeysScreenView {}

impl Render for HotkeysScreenView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.row_keys.claim_focus_once(window, cx);
        let palette = cx.palette();
        let density = cx.density();

        let header_right = div()
            .flex()
            .items_center()
            .gap(scaled(HEADER_GAP, density))
            .child(icon(Icon::Keyboard, HEADER_GLYPH, palette.success))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(LABEL_FS)
                    .text_color(palette.text_muted)
                    .child(tr!(
                        "hotkeys_header_summary",
                        count = i64::try_from(self.active_count()).unwrap_or(i64::MAX)
                    )),
            );

        let body = div()
            .id("hotkeys-scroll")
            .track_scroll(&self.scroll)
            .reveals_focus_in(&self.scroll)
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .bg(palette.base)
            .child(
                div()
                    .w_full()
                    .py(scaled(SCROLL_PAD_Y, density))
                    .px(scaled(SCROLL_PAD_X, density))
                    .flex()
                    .flex_col()
                    .child(self.render_hero(&palette, cx))
                    .child(self.render_stats(&palette, density, cx))
                    .child(self.render_bindings(&palette, cx))
                    .child(self.render_footer(&palette, density, cx)),
            );

        let frame = page_frame(
            vec![
                hub_crumb(Some(forge_hotkey::HOTKEY_INTEGRATION.category), cx),
                BreadcrumbCrumb::leaf(tr!("hotkeys_hero_title")),
            ],
            &palette,
        )
        .header_right(header_right)
        .density(density)
        .body(body);

        let prompt = if let Some(conflict) = &self.conflict {
            Some(self.render_conflict(conflict, &palette, cx))
        } else {
            self.delete_prompt
                .as_ref()
                .map(|prompt| self.render_delete_confirm(prompt, &palette, cx))
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.base)
            .child(frame)
            .children(self.modal.as_ref().map(|open| open.view.clone()))
            .children(self.app_modal.as_ref().map(|open| open.view.clone()))
            .children(prompt)
    }
}
