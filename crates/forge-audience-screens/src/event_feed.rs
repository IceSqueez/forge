use forge_components::FONT_BADGE;
use forge_components::FONT_META;
use forge_components::FONT_MICRO;
use forge_components::ROW_HOVER_WASH_ALPHA;
use forge_components::SEARCH_FIELD_WIDTH;
use forge_components::design_rems;
use forge_components::{design_px, rems_from_design_px};
use forge_integration_presence::platform_color;
use forge_ui_base::DesktopError;
use forge_ui_base::RepoFailure;
use std::collections::{HashSet, VecDeque};

use forge_components::{
    ActivePresentation, BORDER_THIN, BreadcrumbCrumb, Density, FONT_XS, ForgePalette, Icon,
    InputEvent, KeyActivated, Radius, SearchState, Spacing, TextInput, ToastKind, badge, chip,
    empty_state, header_status, icon, page_frame, radius, scaled, spacing, status_dot, tr,
    with_alpha,
};
use std::sync::Arc;

use forge_bus::{BusError, EventBus};
use forge_events::{ActingSender, EventSeverity, EventSource, FailedDelivery};
use forge_registry::TriggerCategory;
use forge_types::{EventId, PlatformId};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Pixels, Rems, Rgba,
    ScrollEvent, ScrollStrategy, Stateful, Subscription, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};

use crate::event_log::{EventCausation, EventFilter, EventItem, EventLog};
use crate::feed_kind::FeedKind;
use forge_components::PushToast;
use forge_components::{ClockStyle, DateShape, active_display_formats, fmt_display};
use forge_ui_base::{ListStep, NavigableList, navigable_list, stepped_index};

mod inspector;

const INSPECTOR_INITIAL: f32 = 300.0;
const INSPECTOR_MIN: f32 = 220.0;
const INSPECTOR_MAX: f32 = 540.0;

const TS_COL_W: Rems = design_rems(88.0);
const TS_COL_W_TWELVE_HOUR: Rems = design_rems(112.0);
const KIND_COL_MIN_W: Pixels = px(104.0);
const KIND_COL_MAX_W: Pixels = px(280.0);
const KIND_COL_SLACK: Pixels = px(2.0);
const ROW_FS: Rems = FONT_META;
const BADGE_FS: Rems = FONT_BADGE;
const SUFFIX_FS: Rems = FONT_MICRO;
const STATUS_DOT: Rems = design_rems(6.0);
const ROW_RAIL_W: Rems = design_rems(2.0);
const ROW_PAD_V: Pixels = px(5.0);
const ROW_PAD_H: Pixels = px(14.0);
const ACTION_ICON: Rems = design_rems(14.0);
const RUN_ACTION_ICON: Rems = design_rems(12.0);
const ACTION_PAD: Rems = design_rems(5.0);
const ERROR_ROW_ALPHA: f32 = 0.06;

const FILTER_TABS: [(&str, EventFilter); 7] = [
    ("event-tab-all", EventFilter::All),
    ("event-tab-chat", EventFilter::Chat),
    ("event-tab-subs", EventFilter::Subs),
    ("event-tab-bits", EventFilter::Bits),
    ("event-tab-timers", EventFilter::Timers),
    ("event-tab-obs", EventFilter::Obs),
    ("event-tab-errors", EventFilter::Errors),
];

fn filter_tab_key(filter: EventFilter) -> &'static str {
    match filter {
        EventFilter::All => "event_feed_filter_all",
        EventFilter::Chat => "event_feed_filter_chat",
        EventFilter::Subs => "event_feed_filter_subs",
        EventFilter::Bits => "event_feed_filter_bits",
        EventFilter::Timers => "event_feed_filter_timers",
        EventFilter::Obs => "event_feed_filter_obs",
        EventFilter::Errors => "event_feed_filter_errors",
    }
}

pub struct EventFeedView {
    log: Entity<EventLog>,
    active_filter: EventFilter,
    search: SearchState,
    selected: Option<gpui::SharedString>,
    visible: VecDeque<ListedEvent>,
    synced_end: u64,
    measured_kinds: HashSet<gpui::SharedString>,
    kind_col_w: Pixels,
    auto_scroll: bool,
    inspector_width: f32,
    list_scroll: UniformListScrollHandle,
    list_focus: FocusHandle,
    focused_once: bool,
    rt_handle: tokio::runtime::Handle,
    bus: Arc<EventBus>,
    replaying: bool,
    _log_obs: Subscription,
    _search_sub: Subscription,
}

struct ListedEvent {
    seq: u64,
    item: Arc<EventItem>,
}

fn parse_event_id(raw: &str) -> Option<EventId> {
    serde_json::from_value(serde_json::Value::String(raw.to_owned())).ok()
}

fn replay_failure_message(error: &BusError) -> String {
    match error {
        BusError::EventNotFound(_) => tr!("event_feed_replay_not_found"),
        BusError::Storage(e) => tr!(
            "event_feed_replay_failed",
            error = RepoFailure::from_storage_ref(e).text()
        ),
    }
}

fn timestamp_column_width() -> Rems {
    match active_display_formats().clock {
        ClockStyle::TwentyFourHour => TS_COL_W,
        ClockStyle::TwelveHour => TS_COL_W_TWELVE_HOUR,
    }
}

fn matches_query(item: &EventItem, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    item.kind.to_lowercase().contains(query)
        || item.source.as_str().contains(query)
        || item.summary.to_lowercase().contains(query)
}

fn extend_projection(
    visible: &mut VecDeque<ListedEvent>,
    synced_end: u64,
    log: &EventLog,
    filter: EventFilter,
    query: &str,
) -> u64 {
    let first = log.first_seq();
    while visible.front().is_some_and(|listed| listed.seq < first) {
        visible.pop_front();
    }
    let unsynced = usize::try_from(synced_end.saturating_sub(first)).unwrap_or(usize::MAX);
    let additions = log
        .items()
        .iter()
        .zip(first..)
        .skip(unsynced)
        .filter(|(item, _)| item.matches(filter) && matches_query(item, query))
        .map(|(item, seq)| ListedEvent {
            seq,
            item: Arc::clone(item),
        });
    visible.extend(additions);
    log.end_seq()
}

impl NavigableList for EventFeedView {
    fn step_list(&mut self, step: ListStep, cx: &mut Context<Self>) {
        if let Some(next) = stepped_index(self.selected_or_newest(), self.visible.len(), step) {
            self.select_index(next, cx);
        }
    }

    fn activate_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(current) = self.selected_or_newest() {
            self.select_index(current, cx);
        }
    }
}

impl EventFeedView {
    pub fn new(
        log: Entity<EventLog>,
        rt_handle: tokio::runtime::Handle,
        bus: Arc<EventBus>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = SearchState::new(cx, tr!("event_feed_search_placeholder"));
        let search_sub = cx.subscribe(search.field(), Self::on_search_event);
        let log_obs = cx.observe(&log, Self::on_log_changed);
        let list_scroll = UniformListScrollHandle::new();
        list_scroll.scroll_to_bottom();
        let mut view = Self {
            log,
            active_filter: EventFilter::default(),
            search,
            selected: None,
            visible: VecDeque::new(),
            synced_end: 0,
            measured_kinds: HashSet::new(),
            kind_col_w: KIND_COL_MIN_W,
            auto_scroll: true,
            inspector_width: INSPECTOR_INITIAL,
            list_scroll,
            list_focus: cx.focus_handle(),
            focused_once: false,
            rt_handle,
            bus,
            replaying: false,
            _log_obs: log_obs,
            _search_sub: search_sub,
        };
        view.widen_kind_column(cx);
        view.sync_projection(cx);
        view
    }

    fn widen_kind_column(&mut self, cx: &mut Context<Self>) {
        let text_system = cx.text_system().clone();
        let font_id = text_system.resolve_font(&gpui::font(cx.mono_family()));
        let mut widest = self.kind_col_w;
        let log = self.log.read(cx);
        let unsynced =
            usize::try_from(self.synced_end.saturating_sub(log.first_seq())).unwrap_or(usize::MAX);
        for item in log.items().iter().skip(unsynced) {
            if !self.measured_kinds.insert(item.kind.clone()) {
                continue;
            }
            let width = item
                .kind
                .chars()
                .filter_map(|ch| text_system.advance(font_id, design_px(ROW_FS), ch).ok())
                .fold(px(0.0), |acc, size| acc + size.width)
                + KIND_COL_SLACK;
            widest = widest.max(width.min(KIND_COL_MAX_W));
        }
        self.kind_col_w = widest;
    }

    fn selected_or_newest(&self) -> Option<usize> {
        self.selected
            .as_ref()
            .and_then(|id| self.visible.iter().position(|e| &e.item.id == id))
            .or_else(|| self.visible.len().checked_sub(1))
    }

    fn select_index(&mut self, next: usize, cx: &mut Context<Self>) {
        self.selected = self.visible.get(next).map(|e| e.item.id.clone());
        self.auto_scroll = false;
        self.list_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_log_changed(&mut self, _log: Entity<EventLog>, cx: &mut Context<Self>) {
        self.widen_kind_column(cx);
        self.sync_projection(cx);
        if self.auto_scroll {
            self.list_scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn set_filter(&mut self, filter: EventFilter, cx: &mut Context<Self>) {
        self.active_filter = filter;
        self.rebuild_projection(cx);
        cx.notify();
    }

    fn on_search_event(
        &mut self,
        _field: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        if self.search.on_changed(event) {
            self.rebuild_projection(cx);
            cx.notify();
        }
    }

    fn sync_projection(&mut self, cx: &mut Context<Self>) {
        self.synced_end = extend_projection(
            &mut self.visible,
            self.synced_end,
            self.log.read(cx),
            self.active_filter,
            self.search.query(),
        );
    }

    fn rebuild_projection(&mut self, cx: &mut Context<Self>) {
        self.visible.clear();
        self.synced_end = 0;
        self.sync_projection(cx);
    }

    fn select(&mut self, id: gpui::SharedString, cx: &mut Context<Self>) {
        self.selected = Some(id);
        cx.notify();
    }

    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        self.log.update(cx, |log, cx| {
            log.toggle_paused();
            cx.notify();
        });
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.log.update(cx, |log, cx| {
            log.clear();
            cx.notify();
        });
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let events: Vec<EventItem> = self
            .log
            .read(cx)
            .items()
            .iter()
            .map(|item| EventItem::clone(item))
            .collect();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let filter = forge_ui_base::DialogFilter {
                    name: "JSON".to_owned(),
                    extensions: vec!["json"],
                };
                let Some(path) =
                    forge_ui_base::save_file(Some(filter), Some("forge-events.json".to_owned()))
                        .await
                else {
                    return Ok(None);
                };
                let json = serde_json::to_string_pretty(&events)?;
                tokio::fs::write(&path, json).await?;
                Ok::<_, DesktopError>(Some(path))
            },
            |_this, result, cx| match result {
                Ok(None) => {}
                Ok(Some(path)) => {
                    let path_str = path.display().to_string();
                    cx.push_toast(
                        ToastKind::Success,
                        tr!("event_feed_export_success", path = path_str.as_str()),
                    );
                }
                Err(error) => {
                    tracing::warn!(error = %error, "event export failed");
                    let shown = error.user_message();
                    cx.push_toast(
                        ToastKind::Error,
                        tr!("event_feed_export_failed", error = shown.as_str()),
                    );
                }
            },
            cx,
        );
    }

    fn replay(&mut self, cx: &mut Context<Self>) {
        if self.replaying {
            return;
        }
        let Some(item) = self.resolved_selection(cx) else {
            return;
        };
        let Some(event_id) = parse_event_id(&item.id) else {
            cx.push_toast(ToastKind::Error, tr!("event_feed_replay_not_found"));
            return;
        };
        self.replaying = true;
        cx.notify();
        let bus = Arc::clone(&self.bus);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { bus.replay_and_publish(event_id).await },
            |this, result, cx| {
                this.replaying = false;
                match result {
                    Ok(()) => cx.push_toast(ToastKind::Success, tr!("event_feed_replay_success")),
                    Err(e) => cx.push_toast(ToastKind::Error, replay_failure_message(&e)),
                }
                cx.notify();
            },
            cx,
        );
    }

    fn toggle_auto_scroll(&mut self, cx: &mut Context<Self>) {
        self.auto_scroll = !self.auto_scroll;
        if self.auto_scroll {
            self.list_scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn set_inspector_width(&mut self, width: &Pixels, cx: &mut Context<Self>) {
        self.inspector_width = f32::from(*width).clamp(INSPECTOR_MIN, INSPECTOR_MAX);
        cx.notify();
    }

    fn on_wheel(&mut self, _event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.auto_scroll = self.list_scroll.is_scrolled_to_end().unwrap_or(true);
        cx.notify();
    }

    fn render_header_right(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let paused = self.log.read(cx).is_paused();
        let (live_color, live_label) = if paused {
            (palette.warning, tr!("event_feed_status_paused"))
        } else {
            (palette.success, tr!("event_feed_status_live"))
        };
        let count = self.log.read(cx).items().len();
        let count_readout = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(format!("{count}")),
            )
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(tr!("event_feed_events_live_stream")),
            );

        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .child(header_status(live_color, live_label, density))
            .child(count_readout)
            .into_any_element()
    }

    fn render_filter_left(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let counts = self.filter_counts(cx);

        let mut chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(spacing(Spacing::Xxs, density));
        for (id, filter) in FILTER_TABS {
            let glyph = Self::tab_glyph(filter, palette);
            let label = tr!(filter_tab_key(filter), n = i64::from(counts.get(filter)));
            let active = self.active_filter == filter;
            chips = chips.child(chip(label, glyph, active, palette).on_click(
                id,
                cx.listener(move |this, _: &ClickEvent, _, cx| this.set_filter(filter, cx)),
            ));
        }

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .child(
                div()
                    .w(SEARCH_FIELD_WIDTH)
                    .child(self.search.field().clone()),
            )
            .child(chips)
            .into_any_element()
    }

    fn render_filter_right(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let paused = self.log.read(cx).is_paused();

        let (pause_icon, pause_ink) = if paused {
            (Icon::PlayerPlay, palette.success)
        } else {
            (Icon::PlayerPause, palette.warning)
        };
        let pause = Self::action_shell("event-action-pause", palette)
            .child(icon(pause_icon, ACTION_ICON, pause_ink))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_pause(cx)));

        let clear = Self::action_shell("event-action-clear", palette)
            .child(icon(Icon::Eraser, ACTION_ICON, palette.danger))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear(cx)));

        let export = Self::action_shell("event-action-export", palette)
            .child(icon(Icon::Download, ACTION_ICON, palette.success))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.export(cx)));

        let (scroll_ink, scroll_label) = if self.auto_scroll {
            (palette.success, tr!("event_feed_auto_scroll_on"))
        } else {
            (palette.disabled, tr!("event_feed_auto_scroll_off"))
        };
        let auto_scroll = Self::action_shell("event-action-autoscroll", palette)
            .child(status_dot(scroll_ink, STATUS_DOT))
            .child(Self::action_label(scroll_label, palette, cx))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_auto_scroll(cx)));

        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(pause)
            .child(clear)
            .child(export)
            .child(auto_scroll)
            .into_any_element()
    }

    fn outcome_tag(item: &EventItem, causation: &EventCausation) -> Option<gpui::SharedString> {
        let acted = causation.downstream_of(&item.id);
        let actions_tag =
            |n: u32| -> gpui::SharedString { tr!("event_feed_outcome_actions", count = n).into() };
        match &item.feed_kind {
            Some(FeedKind::ChatSent(sent)) => Some(sent_tag(sent.sent_as.as_ref())),
            Some(FeedKind::WhisperSent(sent)) => Some(sent_tag(sent.sent_as.as_ref())),
            Some(FeedKind::ChatSendFailed(failed)) => Some(send_failed_tag(failed.delivery)),
            Some(FeedKind::CommandMatched) => Some(tr!("event_feed_outcome_trigger").into()),
            Some(FeedKind::ActionStarted(_)) => item
                .sub_action_count
                .map(|n| tr!("event_feed_step_count", count = n).into()),
            Some(FeedKind::ActionDone(_)) => item
                .total_ms
                .map(|ms| tr!("event_feed_duration_ms", ms = format!("{ms:.2}")).into()),
            Some(FeedKind::ChatMessage) => {
                if acted > 0 {
                    Some(actions_tag(acted))
                } else if causation.is_matched(&item.id) {
                    Some(tr!("event_feed_outcome_trigger").into())
                } else {
                    Some(tr!("event_feed_outcome_no_match").into())
                }
            }
            _ => (acted > 0).then(|| actions_tag(acted)),
        }
    }

    fn render_row(
        &self,
        item: &EventItem,
        selected: bool,
        tag: Option<gpui::SharedString>,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = RowColors::of(item, selected, palette);
        let rail_strip = div().flex_none().w(ROW_RAIL_W).bg(colors.rail);
        let content = self.row_content(item, tag, &colors, palette, cx);

        let mut row = div()
            .id((gpui::ElementId::from("event-row"), item.id.clone()))
            .w_full()
            .flex()
            .border_b(BORDER_THIN)
            .border_color(palette.elevated)
            .cursor_pointer()
            .on_click(cx.listener({
                let id = item.id.clone();
                move |this, _: &ClickEvent, _, cx| this.select(id.clone(), cx)
            }))
            .child(rail_strip)
            .child(content);
        if let Some(bg) = colors.row_bg {
            row = row.bg(bg);
        }
        if !selected {
            let hover_bg = with_alpha(palette.text_primary, ROW_HOVER_WASH_ALPHA);
            row = row.hover(move |s| s.bg(hover_bg));
        }
        row
    }

    fn row_content(
        &self,
        item: &EventItem,
        tag: Option<gpui::SharedString>,
        colors: &RowColors,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let density = cx.density();
        let tag_color = colors.tag;
        let source_badge = badge(
            palette.surface_overlay,
            source_color(item.source, palette),
            source_label(item.source),
            true,
            BADGE_FS,
        );
        let type_cell = div()
            .flex_none()
            .w(rems_from_design_px(self.kind_col_w))
            .truncate()
            .font_family(cx.mono_family())
            .text_size(ROW_FS)
            .text_color(colors.kind)
            .child(item.kind.clone());

        let summary = div().flex_1().overflow_hidden().child(
            div()
                .truncate()
                .font_family(cx.mono_family())
                .text_size(ROW_FS)
                .text_color(palette.text_primary)
                .child(item.summary.clone()),
        );

        div()
            .flex_1()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .py(scaled(ROW_PAD_V, density))
            .px(scaled(ROW_PAD_H, density))
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .w(timestamp_column_width())
                    .whitespace_nowrap()
                    .font_family(cx.mono_family())
                    .text_size(ROW_FS)
                    .text_color(palette.text_faint)
                    .child(fmt_display(DateShape::TimeWithMillis, item.timestamp)),
            )
            .child(source_badge)
            .children(item.replay.then(|| replay_badge(palette, BADGE_FS)))
            .child(type_cell)
            .child(summary)
            .children(tag.map(|tag| {
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .font_family(cx.mono_family())
                    .text_size(SUFFIX_FS)
                    .text_color(tag_color)
                    .child(tag)
            }))
    }

    fn render_list(
        &self,
        palette: &ForgePalette,
        density: Density,
        selected_id: Option<&gpui::SharedString>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let filter = self.active_filter;
        let count = self.visible.len();

        let body: AnyElement = if count == 0 {
            let label = if matches!(filter, EventFilter::All) {
                tr!("event_feed_no_events")
            } else {
                tr!("event_feed_no_filter_match")
            };
            div()
                .w_full()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(empty_state(label, palette).density(density))
                .into_any_element()
        } else {
            let selected = selected_id.cloned();
            let pal = *palette;
            uniform_list(
                "event-feed-list",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for ix in range {
                        let Some(item) = this.visible.get(ix).map(|e| Arc::clone(&e.item)) else {
                            continue;
                        };
                        let is_sel = selected.as_ref() == Some(&item.id);
                        let tag = Self::outcome_tag(&item, this.log.read(cx).causation());
                        rows.push(
                            this.render_row(&item, is_sel, tag, &pal, cx)
                                .into_any_element(),
                        );
                    }
                    rows
                }),
            )
            .track_scroll(&self.list_scroll)
            .flex_1()
            .min_h(px(0.0))
            .on_scroll(cx.listener(Self::on_wheel))
            .into_any_element()
        };

        let focus = self.list_focus.clone();
        navigable_list(div().id("event-feed-scroll"), &focus, cx)
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .bg(palette.base)
            .pt(spacing(Spacing::Sm, density))
            .child(body)
    }

    fn resolved_selection(&self, cx: &Context<Self>) -> Option<Arc<EventItem>> {
        let log = self.log.read(cx);
        if let Some(id) = &self.selected
            && let Some(found) = log.items().iter().find(|i| &i.id == id)
        {
            return Some(Arc::clone(found));
        }
        log.items().back().cloned()
    }

    fn filter_counts(&self, cx: &Context<Self>) -> FilterCounts {
        let mut counts = FilterCounts::default();
        for item in self.log.read(cx).items() {
            counts.all += 1;
            if item.matches(EventFilter::Chat) {
                counts.chat += 1;
            }
            if item.matches(EventFilter::Subs) {
                counts.subs += 1;
            }
            if item.matches(EventFilter::Bits) {
                counts.bits += 1;
            }
            if item.matches(EventFilter::Timers) {
                counts.timers += 1;
            }
            if item.matches(EventFilter::Obs) {
                counts.obs += 1;
            }
            if item.matches(EventFilter::Errors) {
                counts.errors += 1;
            }
        }
        counts
    }

    fn tab_glyph(filter: EventFilter, palette: &ForgePalette) -> forge_components::ChipGlyph {
        use forge_components::ChipGlyph;
        match filter {
            EventFilter::All => ChipGlyph::Dot(palette.brand),
            EventFilter::Chat => ChipGlyph::DotIcon(palette.info, Icon::MessageCircle),
            EventFilter::Subs => ChipGlyph::DotIcon(palette.theme_brand, Icon::Star),
            EventFilter::Bits => ChipGlyph::DotIcon(palette.warning, Icon::Coin),
            EventFilter::Timers => ChipGlyph::DotIcon(palette.warning, Icon::Clock),
            EventFilter::Obs => ChipGlyph::DotIcon(palette.success, Icon::Broadcast),
            EventFilter::Errors => ChipGlyph::DotIcon(palette.danger, Icon::AlertTriangle),
        }
    }

    fn action_shell(id: &'static str, palette: &ForgePalette) -> Stateful<Div> {
        let hover = palette.surface_overlay;
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .gap(ACTION_PAD)
            .p(ACTION_PAD)
            .rounded(radius(Radius::Sm))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
    }

    fn action_label(text: String, palette: &ForgePalette, cx: &App) -> impl IntoElement + use<> {
        div()
            .font_family(cx.body_family())
            .text_size(FONT_XS)
            .text_color(palette.text_secondary)
            .child(text)
    }
}

impl Render for EventFeedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();

        if !self.focused_once {
            self.focused_once = true;
            window.focus(&self.list_focus, cx);
        }

        let selection = self.resolved_selection(cx);
        let selected_id = selection.as_ref().map(|i| i.id.clone());

        let header_right = self.render_header_right(&palette, cx);
        let filter_left = self.render_filter_left(&palette, density, cx);
        let filter_right = self.render_filter_right(&palette, density, cx);
        let list = self.render_list(&palette, density, selected_id.as_ref(), cx);
        let inspector = selection
            .as_ref()
            .map(|item| self.render_inspector(item, &palette, cx));

        let body = div()
            .flex_1()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(list)
            .children(inspector);

        page_frame(
            vec![
                BreadcrumbCrumb::leaf(tr!("event_feed_breadcrumb_automation")),
                BreadcrumbCrumb::leaf(tr!("nav_event_feed")),
            ],
            &palette,
        )
        .header_right(header_right)
        .subheader_left(filter_left)
        .subheader_right(filter_right)
        .density(density)
        .body(body)
    }
}

struct RowColors {
    row_bg: Option<Rgba>,
    kind: Rgba,
    tag: Rgba,
    rail: Rgba,
}

impl RowColors {
    fn of(item: &EventItem, selected: bool, palette: &ForgePalette) -> Self {
        let warning = item.is_warning();
        let row_bg = if selected {
            Some(palette.elevated)
        } else if item.is_error {
            Some(with_alpha(palette.danger, ERROR_ROW_ALPHA))
        } else if warning {
            Some(with_alpha(palette.warning, ERROR_ROW_ALPHA))
        } else {
            None
        };
        let kind = if warning {
            palette.warning
        } else {
            type_color(item, palette)
        };
        let tag = if warning {
            palette.warning
        } else {
            result_color(item, palette)
        };
        let rail = if selected {
            palette.brand
        } else {
            with_alpha(palette.brand, 0.0)
        };
        Self {
            row_bg,
            kind,
            tag,
            rail,
        }
    }
}

#[derive(Default)]
struct FilterCounts {
    all: u32,
    chat: u32,
    subs: u32,
    bits: u32,
    timers: u32,
    obs: u32,
    errors: u32,
}

impl FilterCounts {
    fn get(&self, filter: EventFilter) -> u32 {
        match filter {
            EventFilter::All => self.all,
            EventFilter::Chat => self.chat,
            EventFilter::Subs => self.subs,
            EventFilter::Bits => self.bits,
            EventFilter::Timers => self.timers,
            EventFilter::Obs => self.obs,
            EventFilter::Errors => self.errors,
        }
    }
}

fn replay_badge(palette: &ForgePalette, size: Rems) -> impl IntoElement + use<> {
    badge(
        palette.surface_overlay,
        palette.brand,
        tr!("event_feed_replay_badge"),
        true,
        size,
    )
}

fn source_label(source: EventSource) -> String {
    source.as_str().to_ascii_uppercase()
}

fn source_color(source: EventSource, palette: &ForgePalette) -> Rgba {
    match source {
        EventSource::Twitch => platform_color(PlatformId::Twitch, palette),
        EventSource::YouTube => platform_color(PlatformId::YouTube, palette),
        EventSource::Kick => platform_color(PlatformId::Kick, palette),
        EventSource::Obs => palette.success,
        EventSource::VTube => palette.warning,
        EventSource::Timer => palette.warning,
        EventSource::Rhai | EventSource::Core => palette.text_secondary,
        EventSource::Http => palette.info,
        EventSource::Discord => palette.info,
        EventSource::Midi | EventSource::Hotkey => palette.info,
        EventSource::Server => palette.success,
        EventSource::Audio => palette.warning,
        EventSource::Donation => palette.success,
    }
}

fn type_color(item: &EventItem, palette: &ForgePalette) -> Rgba {
    if item.is_error {
        return palette.danger;
    }
    if item.severity == EventSeverity::Positive {
        return palette.success;
    }
    match &item.feed_kind {
        Some(FeedKind::ChatMessage | FeedKind::ChatSent(_)) => palette.info,
        Some(FeedKind::CommandMatched) => palette.theme_brand,
        Some(FeedKind::ActionDone(_)) => palette.success,
        Some(
            FeedKind::ActionStarted(_)
            | FeedKind::ScriptStarted
            | FeedKind::TimerTick(_)
            | FeedKind::SubActionRun
            | FeedKind::GlobalChanged,
        ) => palette.warning,
        _ if item.has_category(TriggerCategory::Bits) => palette.warning,
        _ if item.has_category(TriggerCategory::Raids) => palette.danger,
        _ if item.has_category(TriggerCategory::Subscriptions) => palette.theme_brand,
        _ => palette.text_secondary,
    }
}

fn result_color(item: &EventItem, palette: &ForgePalette) -> Rgba {
    if item.is_error {
        return palette.warning;
    }
    match &item.feed_kind {
        Some(
            FeedKind::ActionDone(_)
            | FeedKind::CommandMatched
            | FeedKind::ChatSent(_)
            | FeedKind::ChatMessage,
        ) => palette.success,
        _ => palette.text_muted,
    }
}

fn send_failed_tag(delivery: FailedDelivery) -> gpui::SharedString {
    match delivery {
        FailedDelivery::NotDelivered => tr!("event_feed_outcome_not_sent").into(),
        FailedDelivery::Unconfirmed => tr!("event_feed_outcome_unconfirmed").into(),
    }
}

fn sent_tag(sent_as: Option<&ActingSender>) -> gpui::SharedString {
    match sent_as {
        Some(acting) => tr!("event_feed_sent_as", login = acting.login.clone()).into(),
        None => tr!("event_feed_outcome_sent").into(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use forge_components::{Density, ThemeId, tr_lookup};
    use forge_events::Event;
    use forge_storage::{EventLogRepo, Language, StorageError};
    use gpui::TestAppContext;
    use rstest::rstest;
    use tokio::sync::Notify;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{pump, runtime};
    use forge_components::Presentation;
    use forge_components::Toasts;
    use forge_types::DataOrigin;

    struct GatedEventLog {
        asked: Mutex<Vec<EventId>>,
        gate: Notify,
    }

    impl GatedEventLog {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                asked: Mutex::new(Vec::new()),
                gate: Notify::new(),
            })
        }

        fn asked(&self) -> Vec<String> {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect()
        }
    }

    #[async_trait::async_trait]
    impl EventLogRepo for GatedEventLog {
        async fn insert_batch(
            &self,
            _events: &[std::sync::Arc<Event>],
        ) -> Result<(), StorageError> {
            Ok(())
        }

        async fn get(&self, id: EventId) -> Result<Option<Event>, StorageError> {
            self.asked.lock().unwrap().push(id);
            self.gate.notified().await;
            Ok(None)
        }
        async fn recent_since(
            &self,
            _: usize,
            _: Option<EventId>,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(Vec::new())
        }

        async fn events_of_kinds_since(
            &self,
            _: &[String],
            _: time::OffsetDateTime,
        ) -> Result<Vec<Event>, StorageError> {
            Ok(Vec::new())
        }
    }

    fn item(id: &str) -> EventItem {
        EventItem {
            id: id.to_owned().into(),
            timestamp: time::OffsetDateTime::UNIX_EPOCH,
            source: EventSource::Core,
            kind: "core.test".into(),
            summary: "".into(),
            caused_by: None,
            sub_action_count: None,
            total_ms: None,
            is_error: false,
            severity: EventSeverity::Neutral,
            replay: false,
            user_login: "".into(),
            user_platform: "".into(),
            payload: serde_json::Value::Null,
            feed_kind: None,
            categories: Vec::new(),
            obs_owned: false,
            data_origin: DataOrigin::Local,
        }
    }

    struct Mounted {
        view: Entity<EventFeedView>,
        repo: Arc<GatedEventLog>,
        rt: tokio::runtime::Runtime,
    }

    fn mount(cx: &mut TestAppContext, ids: &[&str]) -> Mounted {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        let rt = runtime();
        let repo = GatedEventLog::new();
        let bus = {
            let repo = Arc::clone(&repo);
            rt.block_on(async move { EventBus::new(repo, forge_bus::EventBusConfig::default()) })
        };
        let log = cx.new(|_| {
            let mut log = EventLog::default();
            for id in ids {
                log.push(item(id));
            }
            log
        });
        let handle = rt.handle().clone();
        let view = cx.new(|cx| EventFeedView::new(log.clone(), handle, bus, cx));
        cx.run_until_parked();
        Mounted { view, repo, rt }
    }

    fn press_replay(m: &Mounted, cx: &mut TestAppContext) {
        m.view.update(cx, |view, cx| view.replay(cx));
        pump(&m.rt);
        cx.run_until_parked();
    }

    fn release_and_settle(m: &Mounted, cx: &mut TestAppContext) {
        m.repo.gate.notify_one();
        pump(&m.rt);
        cx.run_until_parked();
    }

    fn replaying(m: &Mounted, cx: &mut TestAppContext) -> bool {
        m.view.read_with(cx, |view, _| view.replaying)
    }

    fn toast_messages(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|t| t.message.to_string())
                .collect()
        })
    }

    fn storage_failure_message() -> String {
        replay_failure_message(&BusError::Storage(StorageError::Connection {
            reason: "disk gone".to_owned(),
        }))
    }

    fn decoded_item(source: EventSource, kind: &str, payload: serde_json::Value) -> EventItem {
        let event = Event::new(source, kind, payload);
        EventLog::item_from_event(&event, crate::event_categories::EventClasses::default())
    }

    fn send_outcome(kind: &str, payload: serde_json::Value) -> Option<gpui::SharedString> {
        install_language(Language::En);
        let item = decoded_item(EventSource::Twitch, kind, payload);
        EventFeedView::outcome_tag(&item, &EventCausation::default())
    }

    fn logged(id: &str) -> EventItem {
        item(id)
    }

    fn ring_capacity() -> usize {
        let mut log = EventLog::default();
        while log.first_seq() == 0 {
            log.push(logged("filler"));
        }
        log.items().len()
    }

    fn failed(id: &str) -> EventItem {
        let mut item = item(id);
        item.is_error = true;
        item
    }

    fn log_of(ids: impl IntoIterator<Item = String>) -> EventLog {
        let mut log = EventLog::default();
        for id in ids {
            log.push(logged(&id));
        }
        log
    }

    fn numbered(range: std::ops::Range<usize>) -> impl Iterator<Item = String> {
        range.map(|n| n.to_string())
    }

    fn listed(visible: &VecDeque<ListedEvent>) -> Vec<(u64, String)> {
        visible
            .iter()
            .map(|listed| (listed.seq, listed.item.id.to_string()))
            .collect()
    }

    fn pairs(entries: &[(u64, &str)]) -> Vec<(u64, String)> {
        entries
            .iter()
            .map(|(seq, id)| (*seq, (*id).to_owned()))
            .collect()
    }

    fn extend_all(visible: &mut VecDeque<ListedEvent>, synced_end: u64, log: &EventLog) -> u64 {
        extend_projection(visible, synced_end, log, EventFilter::All, "")
    }

    fn cleared_projection() -> (EventLog, VecDeque<ListedEvent>, u64) {
        let mut log = log_of(numbered(0..3));
        let mut visible = VecDeque::new();
        let synced = extend_all(&mut visible, 0, &log);
        log.clear();
        let synced = extend_all(&mut visible, synced, &log);
        (log, visible, synced)
    }

    fn shown_ids(view: &Entity<EventFeedView>, cx: &mut TestAppContext) -> Vec<String> {
        view.read_with(cx, |view, _| {
            view.visible
                .iter()
                .map(|listed| listed.item.id.to_string())
                .collect()
        })
    }

    mod replay_failure_message {
        use super::*;

        #[test]
        fn missing_event_reads_not_found() {
            install_language(Language::En);

            assert_eq!(
                replay_failure_message(&BusError::EventNotFound(EventId::new())),
                tr_lookup("event_feed_replay_not_found", None)
            );
        }

        #[test]
        fn storage_error_differs_from_not_found() {
            install_language(Language::En);

            assert_ne!(
                storage_failure_message(),
                tr_lookup("event_feed_replay_not_found", None)
            );
        }

        #[test]
        fn storage_error_hides_cause() {
            install_language(Language::En);

            let message = storage_failure_message();

            assert!(!message.contains("disk gone"), "{message}");
        }

        #[rstest]
        fn replay_message_is_translated(
            #[values(Language::En, Language::Uk)] lang: Language,
            #[values(
                "event_feed_replay_success",
                "event_feed_replay_not_found",
                "event_feed_replay_failed",
                "event_feed_replay_badge"
            )]
            key: &str,
        ) {
            install_language(lang);

            assert_ne!(tr_lookup(key, None), key);
        }
    }

    mod replay {
        use super::*;

        #[rstest]
        #[case::newest_without_selection(None, 1)]
        #[case::selected(Some(0), 0)]
        fn targets_selected_else_newest_event(
            #[case] selected: Option<usize>,
            #[case] expected: usize,
        ) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let ids = [EventId::new().to_string(), EventId::new().to_string()];
            let m = mount(cx, &[&ids[0], &ids[1]]);
            m.view.update(cx, |view, _| {
                view.selected = selected.map(|ix| ids[ix].clone().into())
            });

            press_replay(&m, cx);

            assert_eq!(m.repo.asked(), vec![ids[expected].clone()]);
        }

        #[gpui::test]
        fn inert_while_one_is_in_flight(cx: &mut TestAppContext) {
            let m = mount(cx, &[&EventId::new().to_string()]);

            press_replay(&m, cx);
            press_replay(&m, cx);

            assert!(replaying(&m, cx));
            assert_eq!(m.repo.asked().len(), 1);
        }

        #[gpui::test]
        fn flag_clears_after_answer(cx: &mut TestAppContext) {
            let m = mount(cx, &[&EventId::new().to_string()]);

            press_replay(&m, cx);
            release_and_settle(&m, cx);

            assert!(!replaying(&m, cx));
        }

        #[gpui::test]
        fn answer_without_event_toasts_not_found(cx: &mut TestAppContext) {
            let m = mount(cx, &[&EventId::new().to_string()]);

            press_replay(&m, cx);
            release_and_settle(&m, cx);

            assert_eq!(
                toast_messages(cx),
                vec![tr_lookup("event_feed_replay_not_found", None)]
            );
        }

        #[gpui::test]
        fn allowed_again_after_answer(cx: &mut TestAppContext) {
            let m = mount(cx, &[&EventId::new().to_string()]);
            press_replay(&m, cx);
            release_and_settle(&m, cx);

            press_replay(&m, cx);

            assert_eq!(m.repo.asked().len(), 2);
        }

        #[gpui::test]
        fn unparsable_id_toasts_without_touching_bus(cx: &mut TestAppContext) {
            let m = mount(cx, &["not-an-event-id"]);

            press_replay(&m, cx);

            assert!(m.repo.asked().is_empty());
            assert!(!replaying(&m, cx));
            assert_eq!(
                toast_messages(cx),
                vec![tr_lookup("event_feed_replay_not_found", None)]
            );
        }

        #[gpui::test]
        fn empty_log_does_nothing(cx: &mut TestAppContext) {
            let m = mount(cx, &[]);

            press_replay(&m, cx);

            assert!(m.repo.asked().is_empty());
            assert!(!replaying(&m, cx));
            assert!(toast_messages(cx).is_empty());
        }
    }

    mod type_color {
        use super::*;

        #[rstest]
        #[case::positive(EventSeverity::Positive, forge_components::FORGE_DEFAULT.success)]
        #[case::neutral(EventSeverity::Neutral, forge_components::FORGE_DEFAULT.text_secondary)]
        fn follows_severity(#[case] severity: EventSeverity, #[case] expected: gpui::Rgba) {
            let mut event =
                Event::new(EventSource::Obs, "obs.scene.changed", serde_json::json!({}));
            event.severity = severity;
            let scene =
                EventLog::item_from_event(&event, crate::event_categories::EventClasses::default());

            assert_eq!(
                type_color(&scene, &forge_components::FORGE_DEFAULT),
                expected
            );
        }

        #[test]
        fn failed_row_is_danger_whatever_event() {
            let p = forge_components::FORGE_DEFAULT;
            let mut scene =
                decoded_item(EventSource::Obs, "obs.scene.changed", serde_json::json!({}));
            scene.is_error = true;

            assert_eq!(type_color(&scene, &p), p.danger);
        }
    }

    mod outcome_tag {
        use super::*;

        #[rstest]
        #[case::chat_send("chat.send")]
        #[case::whisper("chat.whisper.sent")]
        fn sent_names_reported_acting_account(#[case] kind: &str) {
            let tag = send_outcome(
                kind,
                serde_json::json!({
                    "channel": "twitch",
                    "message": "hi",
                    "whisper_to_login": "viewer",
                    "sent_as": { "role": "bot", "login": "forgebot" },
                }),
            );

            let plain = tag.map(|tag| tag.replace(crate::test_support::FORMAT_ISOLATES, ""));
            assert!(
                plain.as_ref().is_some_and(|tag| tag.contains("@forgebot")),
                "{plain:?}"
            );
        }

        #[rstest]
        #[case::chat_send("chat.send", serde_json::json!({ "channel": "twitch", "message": "hi" }))]
        #[case::whisper(
            "chat.whisper.sent",
            serde_json::json!({ "channel": "twitch", "whisper_to_login": "viewer" })
        )]
        fn sent_without_acting_account_reads_plain_sent(
            #[case] kind: &str,
            #[case] payload: serde_json::Value,
        ) {
            assert_eq!(send_outcome(kind, payload), Some("sent".into()));
        }

        #[rstest]
        #[case::not_delivered("not_delivered", "not sent")]
        #[case::unconfirmed("unconfirmed", "may have been sent")]
        fn failed_send_tags_delivery_class(#[case] delivery: &str, #[case] expected: &str) {
            let tag = send_outcome(
                "chat.send.failed",
                serde_json::json!({ "channel": "kick", "error": "slow mode", "delivery": delivery }),
            );

            assert_eq!(tag, Some(expected.into()));
        }
    }

    mod projection {
        use super::*;

        #[test]
        fn sync_appends_only_new_rows() {
            let mut log = log_of(numbered(0..2));
            let mut visible = VecDeque::new();
            let synced = extend_all(&mut visible, 0, &log);

            log.push(logged("2"));
            let synced = extend_all(&mut visible, synced, &log);

            assert_eq!(
                (synced, listed(&visible)),
                (3, pairs(&[(0, "0"), (1, "1"), (2, "2")]))
            );
        }

        #[test]
        fn idle_sync_changes_nothing() {
            let log = log_of(numbered(0..2));
            let mut visible = VecDeque::new();
            let synced = extend_all(&mut visible, 0, &log);

            let again = extend_all(&mut visible, synced, &log);

            assert_eq!((again, visible.len()), (synced, 2));
        }

        #[test]
        fn evicted_rows_leave_list_from_front() {
            let capacity = ring_capacity();
            let mut log = log_of(numbered(0..capacity));
            let mut visible = VecDeque::new();
            let synced = extend_all(&mut visible, 0, &log);

            log.push(logged("newest"));
            extend_all(&mut visible, synced, &log);

            assert_eq!(
                (
                    visible.len(),
                    visible.front().map(|listed| listed.seq),
                    visible.back().map(|listed| listed.item.id.to_string()),
                ),
                (capacity, Some(1), Some("newest".to_owned()))
            );
        }

        #[test]
        fn burst_over_ring_lists_whole_ring_once() {
            let capacity = ring_capacity();
            let mut log = log_of(numbered(0..2));
            let mut visible = VecDeque::new();
            let synced = extend_all(&mut visible, 0, &log);

            for id in numbered(2..capacity + 10) {
                log.push(logged(&id));
            }
            let synced = extend_all(&mut visible, synced, &log);

            let expected: Vec<u64> = (log.first_seq()..log.end_seq()).collect();
            assert_eq!(
                (
                    visible.iter().map(|listed| listed.seq).collect::<Vec<_>>(),
                    synced,
                ),
                (expected, (capacity + 10) as u64)
            );
        }

        #[test]
        fn window_ending_at_oldest_row_skips_nothing() {
            let capacity = ring_capacity();
            let mut log = log_of(numbered(0..capacity));
            let mut visible = VecDeque::new();
            let synced = extend_all(&mut visible, 0, &log);

            for id in numbered(capacity..2 * capacity) {
                log.push(logged(&id));
            }
            assert_eq!(synced, log.first_seq());
            extend_all(&mut visible, synced, &log);

            assert_eq!(
                (
                    visible.len(),
                    visible.front().map(|listed| listed.seq),
                    visible.back().map(|listed| listed.seq),
                ),
                (capacity, Some(synced), Some(log.end_seq() - 1))
            );
        }

        #[test]
        fn cleared_log_empties_list() {
            let (_, visible, _) = cleared_projection();

            assert!(visible.is_empty());
        }

        #[test]
        fn rows_after_clear_append_past_cleared_range() {
            let (mut log, mut visible, synced) = cleared_projection();

            log.push(logged("after"));
            extend_all(&mut visible, synced, &log);

            assert_eq!(listed(&visible), pairs(&[(3, "after")]));
        }

        #[test]
        fn rejected_rows_never_rescanned() {
            let mut log = EventLog::default();
            log.push(logged("plain"));
            log.push(failed("broken"));
            let mut visible = VecDeque::new();
            let synced = extend_projection(&mut visible, 0, &log, EventFilter::Errors, "");

            log.push(logged("plain-2"));
            log.push(failed("broken-2"));
            let synced = extend_projection(&mut visible, synced, &log, EventFilter::Errors, "");

            assert_eq!(
                (synced, listed(&visible)),
                (4, pairs(&[(1, "broken"), (3, "broken-2")]))
            );
        }

        #[test]
        fn new_row_must_match_search_query() {
            let mut log = EventLog::default();
            let mut greeting = logged("wanted");
            greeting.summary = "Hello there".into();
            let mut other = logged("other");
            other.summary = "bye".into();
            log.push(greeting);
            log.push(other);
            let mut visible = VecDeque::new();

            extend_projection(&mut visible, 0, &log, EventFilter::All, "hello");

            assert_eq!(listed(&visible), pairs(&[(0, "wanted")]));
        }

        #[gpui::test]
        fn filter_change_relists_hidden_rows(cx: &mut TestAppContext) {
            let mounted = mount(cx, &["plain"]);
            let log = mounted.view.read_with(cx, |view, _| view.log.clone());
            log.update(cx, |log, cx| {
                log.push(failed("broken"));
                cx.notify();
            });
            cx.run_until_parked();

            mounted
                .view
                .update(cx, |view, cx| view.set_filter(EventFilter::Errors, cx));
            let errors_only = shown_ids(&mounted.view, cx);
            mounted
                .view
                .update(cx, |view, cx| view.set_filter(EventFilter::All, cx));
            let everything = shown_ids(&mounted.view, cx);

            assert_eq!(
                (errors_only, everything),
                (
                    vec!["broken".to_owned()],
                    vec!["plain".to_owned(), "broken".to_owned()]
                )
            );
        }
    }

    mod step_count_copy {
        use super::*;

        #[rstest]
        #[case::en_zero(Language::En, 0, "0 steps")]
        #[case::en_one(Language::En, 1, "1 step")]
        #[case::en_two(Language::En, 2, "2 steps")]
        #[case::en_twenty_one(Language::En, 21, "21 steps")]
        #[case::uk_zero(Language::Uk, 0, "0 кроків")]
        #[case::uk_one(Language::Uk, 1, "1 крок")]
        #[case::uk_few(Language::Uk, 2, "2 кроки")]
        #[case::uk_many(Language::Uk, 5, "5 кроків")]
        #[case::uk_teen(Language::Uk, 11, "11 кроків")]
        #[case::uk_twenty_one(Language::Uk, 21, "21 крок")]
        fn picks_plural_form(#[case] lang: Language, #[case] count: i64, #[case] expected: &str) {
            install_language(lang);
            let args = forge_components::TrArgs::new().set("count", count);

            let shown = tr_lookup("event_feed_step_count", Some(&args))
                .replace(crate::test_support::FORMAT_ISOLATES, "");

            assert_eq!(shown, expected);
        }
    }
}
