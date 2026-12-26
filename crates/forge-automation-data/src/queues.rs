mod confirms;
mod edit_modal;
mod queue_card;
mod store;
mod subheader;

pub(crate) use queue_card::running_pill;

use crate::queue_health::QueueHealth;
use crate::scheduled_runs_section::ScheduledRunsView;
use edit_modal::{EditQueueEvent, EditQueueModal, QueueDraft};
use forge_components::design_rems;
use forge_components::{
    ActivePresentation, BreadcrumbCrumb, Confirm, FONT_FIELD, FONT_LABEL, FONT_META, ForgePalette,
    Icon, InputEvent, OverflowRevealingFocus, PushToast, SearchState, Spacing, TextInput,
    ToastKind, empty_state, fmt_uptime, focus_inside_modal, page_frame, spacing, tr,
};
use forge_engine::{
    MembershipOutcome, QueueIntake, QueueMode, QueueProcessing, QueueSchedulerHandle, QueueService,
    RunningAction,
};
use forge_run_kit::engine_failure;
use forge_storage::{ActionRepo, QueueRepo};
use forge_types::{ActionId, DEFAULT_QUEUE_ID, Queue, QueueId};
use forge_ui_base::Loadable;
use forge_ui_base::NavRequested;
use forge_ui_base::PresenceGate;
use forge_ui_base::RepoFailure;
use forge_ui_base::{LoadNotice, NoticeWidth, load_notice};
use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, Entity, EventEmitter, Pixels, Point, Rems, Rgba, SharedString,
    Subscription, Task, Window, div, px,
};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::{LiveApplyFailure, load_queues};

const BADGE_RADIUS: Rems = design_rems(8.0);
const PILL_RADIUS: Rems = design_rems(5.0);
const CONCURRENCY_BOX_RADIUS: Rems = design_rems(7.0);
const CONCURRENCY_VALUE_W: Rems = design_rems(28.0);
const BADGE_GLYPH: Rems = design_rems(9.0);
const PANEL_GLYPH: Rems = design_rems(12.0);
const CARDS_PER_ROW: usize = 2;
const STATS_FS: Rems = FONT_LABEL;
const CARD_PAD: Pixels = px(14.0);
const HEADER_GAP: Pixels = px(12.0);
const BAR_GAP: Pixels = px(8.0);
const STAT_VALUE_FS: Rems = FONT_FIELD;
const DESC_FS: Rems = FONT_META;
const MAX_PILLS: usize = 3;
const RUNNING_ELAPSED_TICK: Duration = Duration::from_millis(250);
const UNNAMED_ACTION: &str = "-";
const SERIAL_CONCURRENCY: u32 = 1;
const PARALLEL_CONCURRENCY: u32 = 8;
const MIN_CONCURRENCY: u32 = 1;
const MAX_CONCURRENCY: u32 = 16;

#[derive(Clone, Copy, PartialEq, Default)]
enum QueueFilter {
    #[default]
    All,
    Running,
    Paused,
    Parallel,
    Sequential,
}

impl QueueFilter {
    const TABS: [(&'static str, QueueFilter); 5] = [
        ("queue-filter-all", QueueFilter::All),
        ("queue-filter-running", QueueFilter::Running),
        ("queue-filter-paused", QueueFilter::Paused),
        ("queue-filter-parallel", QueueFilter::Parallel),
        ("queue-filter-sequential", QueueFilter::Sequential),
    ];

    fn keeps(self, row: &QueueRow) -> bool {
        match self {
            QueueFilter::All => true,
            QueueFilter::Running => !row.frozen(),
            QueueFilter::Paused => row.frozen(),
            QueueFilter::Parallel => !row.blocking,
            QueueFilter::Sequential => row.blocking,
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            QueueFilter::All => "queues_filter_all",
            QueueFilter::Running => "queues_filter_running",
            QueueFilter::Paused => "queues_filter_paused",
            QueueFilter::Parallel => "queues_filter_parallel",
            QueueFilter::Sequential => "queues_filter_sequential",
        }
    }

    fn dot(self, palette: &ForgePalette) -> Rgba {
        match self {
            QueueFilter::All => palette.brand,
            QueueFilter::Running => palette.success,
            QueueFilter::Paused => palette.warning,
            QueueFilter::Parallel => palette.info,
            QueueFilter::Sequential => palette.accent_peach,
        }
    }
}

fn queue_matches(row: &QueueRow, filter: QueueFilter, search: &SearchState) -> bool {
    filter.keeps(row) && search.matches(&row.name)
}

struct ModePreset {
    mode: QueueMode,
    label_key: &'static str,
    tooltip_key: &'static str,
    element_id: &'static str,
    glyph: Icon,
}

const MODE_PRESETS: [ModePreset; 3] = [
    ModePreset {
        mode: QueueMode::PAUSED,
        label_key: "queues_pause_btn",
        tooltip_key: "queues_mode_pause_tooltip",
        element_id: "q-mode-pause",
        glyph: Icon::PlayerPause,
    },
    ModePreset {
        mode: QueueMode::DRAINING,
        label_key: "queues_drain_btn",
        tooltip_key: "queues_mode_drain_tooltip",
        element_id: "q-mode-drain",
        glyph: Icon::FilterOff,
    },
    ModePreset {
        mode: QueueMode::HOLDING,
        label_key: "queues_hold_btn",
        tooltip_key: "queues_mode_hold_tooltip",
        element_id: "q-mode-hold",
        glyph: Icon::ClockPause,
    },
];

fn mode_ink(mode: QueueMode, palette: &ForgePalette) -> Rgba {
    match (mode.processing, mode.intake) {
        (QueueProcessing::Running, QueueIntake::Accept) => palette.success,
        (QueueProcessing::Running, QueueIntake::Skip) => palette.info,
        (QueueProcessing::Frozen, QueueIntake::Accept) => palette.accent_peach,
        (QueueProcessing::Frozen, QueueIntake::Skip) => palette.warning,
    }
}

fn mode_glyph(mode: QueueMode) -> Icon {
    match (mode.processing, mode.intake) {
        (QueueProcessing::Running, QueueIntake::Accept) => Icon::PlayerPlay,
        (QueueProcessing::Running, QueueIntake::Skip) => Icon::FilterOff,
        (QueueProcessing::Frozen, QueueIntake::Accept) => Icon::ClockPause,
        (QueueProcessing::Frozen, QueueIntake::Skip) => Icon::PlayerPause,
    }
}

fn mode_badge_key(mode: QueueMode) -> &'static str {
    match (mode.processing, mode.intake) {
        (QueueProcessing::Running, QueueIntake::Accept) => "queues_status_running",
        (QueueProcessing::Running, QueueIntake::Skip) => "queues_status_draining",
        (QueueProcessing::Frozen, QueueIntake::Accept) => "queues_status_held",
        (QueueProcessing::Frozen, QueueIntake::Skip) => "queues_status_paused",
    }
}

fn mode_caption_key(mode: QueueMode) -> &'static str {
    match (mode.processing, mode.intake) {
        (QueueProcessing::Running, QueueIntake::Accept) => "queues_mode_running_caption",
        (QueueProcessing::Running, QueueIntake::Skip) => "queues_mode_drain_caption",
        (QueueProcessing::Frozen, QueueIntake::Accept) => "queues_mode_hold_caption",
        (QueueProcessing::Frozen, QueueIntake::Skip) => "queues_mode_pause_caption",
    }
}

struct QueueRow {
    id: QueueId,
    name: String,
    description: String,
    blocking: bool,
    concurrency: u32,
    mode: QueueMode,
    live: bool,
    pending: u32,
    in_flight: u32,
    overflowed: u64,
    actions: u32,
    running: Vec<RunningEntry>,
}

#[derive(PartialEq)]
struct RunningEntry {
    name: String,
    started_at: Instant,
}

impl QueueRow {
    fn concurrency_label(&self) -> SharedString {
        if self.blocking {
            SharedString::from(tr!("queues_metric_serial"))
        } else {
            SharedString::from(tr!("queues_metric_parallel"))
        }
    }

    fn frozen(&self) -> bool {
        self.mode.processing == QueueProcessing::Frozen
    }
}

struct QueueListing {
    rows: Vec<QueueRow>,
    action_names: HashMap<ActionId, String>,
}

fn running_entries(
    running: &[RunningAction],
    action_names: &HashMap<ActionId, String>,
) -> Vec<RunningEntry> {
    running
        .iter()
        .map(|run| RunningEntry {
            name: action_names
                .get(&run.action_id)
                .cloned()
                .unwrap_or_else(|| UNNAMED_ACTION.to_owned()),
            started_at: run.started_at,
        })
        .collect()
}

fn elapsed_text(elapsed: Duration) -> String {
    let millis = elapsed.as_millis();
    if millis < 1_000 {
        tr!(
            "queues_elapsed_ms",
            ms = i64::try_from(millis).unwrap_or(i64::MAX)
        )
    } else {
        fmt_uptime(elapsed.as_secs())
    }
}

pub struct QueuesView {
    queues: Vec<QueueRow>,
    list_load: Loadable<()>,
    modal: Option<Entity<EditQueueModal>>,
    _modal_sub: Option<Subscription>,
    pending_delete: Confirm<QueueId>,
    pending_free: Confirm<QueueId>,
    menu_open: Option<QueueId>,
    menu_click_pos: Option<Point<Pixels>>,
    queue_health: Entity<QueueHealth>,
    scheduler: QueueSchedulerHandle,
    queue_repo: Arc<dyn QueueRepo>,
    action_repo: Arc<dyn ActionRepo>,
    rt_handle: tokio::runtime::Handle,
    status_filter: QueueFilter,
    search: SearchState,
    scheduled: Option<Entity<ScheduledRunsView>>,
    _scheduled_sub: Option<Subscription>,
    action_names: HashMap<ActionId, String>,
    named_lookups_requested: HashSet<ActionId>,
    now: Instant,
    _elapsed_tick: Option<Task<()>>,
    _health_obs: Subscription,
    _search_sub: Subscription,
}

impl EventEmitter<NavRequested> for QueuesView {}

impl QueuesView {
    pub fn new(
        queue_health: Entity<QueueHealth>,
        scheduler: QueueSchedulerHandle,
        queue_repo: Arc<dyn QueueRepo>,
        action_repo: Arc<dyn ActionRepo>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let health_obs = cx.observe(&queue_health, |this, health, cx| {
            this.sync_modes(&health, cx);
            if this.apply_depths(health.read(cx)) {
                cx.notify();
            }
            this.look_up_unnamed_runs(&health, cx);
            this.sync_elapsed_tick(cx);
        });
        let search = SearchState::new(cx, tr!("queues_search_placeholder"));
        let search_sub = cx.subscribe(search.field(), Self::on_search_event);
        let view = Self {
            queues: vec![],
            list_load: Loadable::Loading,
            modal: None,
            _modal_sub: None,
            pending_delete: Confirm::default(),
            pending_free: Confirm::default(),
            menu_open: None,
            menu_click_pos: None,
            queue_health,
            scheduler,
            queue_repo,
            action_repo,
            rt_handle,
            status_filter: QueueFilter::default(),
            search,
            scheduled: None,
            _scheduled_sub: None,
            action_names: HashMap::new(),
            named_lookups_requested: HashSet::new(),
            now: Instant::now(),
            _elapsed_tick: None,
            _health_obs: health_obs,
            _search_sub: search_sub,
        };
        view.reload(cx);
        view
    }

    pub fn with_scheduled(
        mut self,
        section: Entity<ScheduledRunsView>,
        cx: &mut Context<Self>,
    ) -> Self {
        self._scheduled_sub = Some(cx.subscribe(
            &section,
            |_this, _section, event: &NavRequested, cx| {
                cx.emit(NavRequested(event.0.clone()));
            },
        ));
        self.scheduled = Some(section);
        self
    }

    fn on_search_event(
        &mut self,
        _f: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        if self.search.on_changed(event) {
            cx.notify();
        }
    }

    fn set_status_filter(&mut self, filter: QueueFilter, cx: &mut Context<Self>) {
        self.status_filter = filter;
        cx.notify();
    }

    fn sync_modes(&mut self, health: &Entity<QueueHealth>, cx: &mut Context<Self>) {
        let mut changed = false;
        {
            let health = health.read(cx);
            for row in &mut self.queues {
                if let Some(mode) = health.mode(row.id)
                    && row.mode != mode
                {
                    row.mode = mode;
                    changed = true;
                }
            }
        }
        if changed {
            self.reload(cx);
            cx.notify();
        }
    }

    fn apply_depths(&mut self, health: &QueueHealth) -> bool {
        let mut changed = false;
        for row in &mut self.queues {
            let depth = health.depth(row.id).unwrap_or_default();
            let pending = u32::try_from(depth.pending).unwrap_or(u32::MAX);
            let in_flight = u32::try_from(depth.in_flight).unwrap_or(u32::MAX);
            let running = running_entries(health.running(row.id), &self.action_names);
            if (row.pending, row.in_flight, row.overflowed)
                != (pending, in_flight, depth.overflowed)
                || row.running != running
            {
                row.pending = pending;
                row.in_flight = in_flight;
                row.overflowed = depth.overflowed;
                row.running = running;
                changed = true;
            }
        }
        if changed {
            self.now = Instant::now();
        }
        changed
    }

    fn look_up_unnamed_runs(&mut self, health: &Entity<QueueHealth>, cx: &mut Context<Self>) {
        let unknown: Vec<ActionId> = {
            let health = health.read(cx);
            self.queues
                .iter()
                .flat_map(|row| health.running(row.id))
                .map(|run| run.action_id)
                .filter(|id| !self.action_names.contains_key(id))
                .filter(|id| !self.named_lookups_requested.contains(id))
                .collect()
        };
        if !unknown.is_empty() {
            self.named_lookups_requested.extend(unknown);
            self.reload(cx);
        }
    }

    fn sync_elapsed_tick(&mut self, cx: &mut Context<Self>) {
        let running = self.queues.iter().any(|row| !row.running.is_empty());
        if !running {
            self._elapsed_tick = None;
        } else if self._elapsed_tick.is_none() {
            self._elapsed_tick = Some(Self::spawn_elapsed_tick(cx));
        }
    }

    fn spawn_elapsed_tick(cx: &mut Context<Self>) -> Task<()> {
        let mut presence = PresenceGate::of(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RUNNING_ELAPSED_TICK).await;
                presence.until_visible().await;
                let alive = this.update(cx, |this, cx| {
                    this.now = Instant::now();
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
    }

    fn visible_indices(&self) -> Vec<usize> {
        self.queues
            .iter()
            .enumerate()
            .filter(|(_, row)| queue_matches(row, self.status_filter, &self.search))
            .map(|(i, _)| i)
            .collect()
    }

    fn reload(&self, cx: &mut Context<Self>) {
        let queue_repo = Arc::clone(&self.queue_repo);
        let action_repo = Arc::clone(&self.action_repo);
        let scheduler = self.scheduler.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            load_queues(queue_repo, action_repo, scheduler),
            |this, result, cx| match result {
                Ok(listing) => {
                    this.action_names = listing.action_names;
                    this.apply_rows(listing.rows, cx);
                }
                Err(failure) => this.on_load_error(failure, cx),
            },
            cx,
        );
    }

    fn apply_rows(&mut self, rows: Vec<QueueRow>, cx: &mut Context<Self>) {
        self.queues = rows;
        self.list_load = Loadable::Loaded(());
        let health = self.queue_health.clone();
        self.apply_depths(health.read(cx));
        self.sync_elapsed_tick(cx);
        cx.notify();
    }

    fn on_load_error(&mut self, failure: RepoFailure, cx: &mut Context<Self>) {
        if !self.queues.is_empty() {
            cx.push_toast(
                ToastKind::Error,
                tr!("queues_load_failed", error = failure.text()),
            );
        }
        self.list_load = Loadable::Failed(failure);
        cx.notify();
    }

    fn retry_list_load(&mut self, cx: &mut Context<Self>) {
        self.list_load = Loadable::Loading;
        self.reload(cx);
        cx.notify();
    }

    fn log_membership_outcome(id: QueueId, outcome: &Result<MembershipOutcome, RepoFailure>) {
        match outcome {
            Ok(MembershipOutcome::Applied | MembershipOutcome::AlreadyRegistered) => {}
            Ok(MembershipOutcome::NotFound) => {
                tracing::warn!(queue = %id, "scheduler reported the queue as not found");
            }
            Err(error) => {
                tracing::warn!(queue = %id, %error, "scheduler membership call failed");
            }
        }
    }

    fn queue_service(&self) -> QueueService {
        QueueService::new(Arc::clone(&self.queue_repo), self.scheduler.clone())
    }

    fn apply_live(&mut self, id: QueueId, cx: &mut Context<Self>) {
        let service = self.queue_service();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { service.apply_live(id).await.map_err(LiveApplyFailure::from) },
            |this, result, cx| {
                match result {
                    Ok(()) => cx.push_toast(ToastKind::Success, tr!("queues_apply_live_done")),
                    Err(failure) => cx.push_toast(
                        ToastKind::Error,
                        tr!("queues_apply_live_failed", error = failure.message()),
                    ),
                }
                this.reload(cx);
            },
            cx,
        );
    }

    fn on_scheduler_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.push_toast(ToastKind::Error, message);
        self.reload(cx);
    }

    fn dispatch_mode(&self, id: QueueId, mode: QueueMode, cx: &mut Context<Self>) {
        let scheduler = self.scheduler.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { scheduler.set_mode(id, mode).await.map_err(engine_failure) },
            |this, result, cx| {
                if let Err(message) = result {
                    this.on_scheduler_error(
                        tr!("queues_mode_change_failed", error = message.text()),
                        cx,
                    );
                }
            },
            cx,
        );
    }

    fn dispatch_pause_all(&self, ids: Vec<QueueId>, cx: &mut Context<Self>) {
        let scheduler = self.scheduler.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let mut failure: Option<RepoFailure> = None;
                for id in ids {
                    if let Err(err) = scheduler.set_mode(id, QueueMode::PAUSED).await
                        && failure.is_none()
                    {
                        failure = Some(engine_failure(err));
                    }
                }
                match failure {
                    Some(message) => Err(message),
                    None => Ok(()),
                }
            },
            |this, result, cx| {
                if let Err(message) = result {
                    this.on_scheduler_error(
                        tr!("queues_pause_all_failed", error = message.text()),
                        cx,
                    );
                }
            },
            cx,
        );
    }

    fn set_mode(&mut self, id: QueueId, mode: QueueMode, cx: &mut Context<Self>) {
        if let Some(q) = self.queues.iter_mut().find(|q| q.id == id) {
            q.mode = mode;
        }
        self.dispatch_mode(id, mode, cx);
        cx.notify();
    }

    fn toggle_mode(&mut self, id: QueueId, preset: QueueMode, cx: &mut Context<Self>) {
        let current = self.queues.iter().find(|q| q.id == id).map(|q| q.mode);
        let next = if current == Some(preset) {
            QueueMode::RUNNING
        } else {
            preset
        };
        self.set_mode(id, next, cx);
    }

    fn resume(&mut self, id: QueueId, cx: &mut Context<Self>) {
        self.set_mode(id, QueueMode::RUNNING, cx);
    }

    fn request_free(&mut self, id: QueueId, cx: &mut Context<Self>) {
        self.pending_free.request(id);
        cx.notify();
    }

    fn cancel_free(&mut self, cx: &mut Context<Self>) {
        self.pending_free.cancel();
        cx.notify();
    }

    fn confirm_free(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.pending_free.take() {
            self.free(id, cx);
        }
        cx.notify();
    }

    fn free(&mut self, id: QueueId, cx: &mut Context<Self>) {
        let Some(q) = self.queues.iter().find(|q| q.id == id) else {
            return;
        };
        let name = q.name.clone();

        let scheduler = self.scheduler.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                scheduler
                    .clear(id, forge_engine::ClearMode::KeepCurrent)
                    .await
                    .map_err(engine_failure)
            },
            move |this, result, cx| match result {
                Ok(dropped) => {
                    cx.push_toast(
                        ToastKind::Info,
                        tr!(
                            "queues_free_feedback",
                            name = name.as_str(),
                            count = dropped
                        ),
                    );
                    this.reload(cx);
                }
                Err(message) => {
                    this.on_scheduler_error(tr!("queues_free_failed", error = message.text()), cx)
                }
            },
            cx,
        );
    }

    fn pause_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<QueueId> = self.queues.iter().map(|q| q.id).collect();
        for q in &mut self.queues {
            q.mode = QueueMode::PAUSED;
        }
        self.dispatch_pause_all(ids, cx);
        cx.notify();
    }

    fn request_delete(&mut self, id: QueueId, cx: &mut Context<Self>) {
        self.menu_open = None;
        if id != DEFAULT_QUEUE_ID {
            self.pending_delete.request(id);
        }
        cx.notify();
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.pending_delete.cancel();
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(deleted_id) = self.pending_delete.take() else {
            return;
        };
        cx.notify();

        let service = self.queue_service();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { service.delete(deleted_id).await.map_err(RepoFailure::from) },
            |this, result, cx| match result {
                Ok(()) => this.reload(cx),
                Err(message) => {
                    this.on_scheduler_error(tr!("queues_delete_failed", error = message.text()), cx)
                }
            },
            cx,
        );
    }

    fn open_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let modal = cx.new(|cx| EditQueueModal::new(None, "", "", PARALLEL_CONCURRENCY, cx));
        focus_inside_modal(window, cx, |window, cx| {
            modal.update(cx, |m, cx| m.focus(window, cx))
        });
        self._modal_sub = Some(cx.subscribe(&modal, Self::on_modal_event));
        self.modal = Some(modal);
        cx.notify();
    }

    fn open_configure(&mut self, id: QueueId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.queues.iter().find(|q| q.id == id) else {
            return;
        };
        let name = q.name.clone();
        let description = q.description.clone();
        let concurrency = q.concurrency;
        let modal =
            cx.new(|cx| EditQueueModal::new(Some(id), &name, &description, concurrency, cx));
        focus_inside_modal(window, cx, |window, cx| {
            modal.update(cx, |m, cx| m.focus(window, cx))
        });
        self._modal_sub = Some(cx.subscribe(&modal, Self::on_modal_event));
        self.modal = Some(modal);
        cx.notify();
    }

    fn on_modal_event(
        &mut self,
        _modal: Entity<EditQueueModal>,
        event: &EditQueueEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditQueueEvent::Submit(draft) => self.persist(draft, cx),
            EditQueueEvent::Cancel => self.close_modal(cx),
        }
    }

    fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.modal = None;
        self._modal_sub = None;
        cx.notify();
    }

    fn toggle_menu(&mut self, id: QueueId, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.menu_open == Some(id) {
            self.menu_open = None;
        } else {
            self.menu_open = Some(id);
            self.menu_click_pos = Some(position);
        }
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_open = None;
        cx.notify();
    }

    fn persist(&mut self, draft: &QueueDraft, cx: &mut Context<Self>) {
        let editing = draft.editing;
        let queue = Queue {
            id: editing.unwrap_or_else(QueueId::new),
            name: draft.name.clone(),
            description: draft.description.clone(),
            concurrency: NonZeroU32::new(draft.concurrency.clamp(MIN_CONCURRENCY, MAX_CONCURRENCY))
                .unwrap_or(NonZeroU32::MIN),
        };
        let id = queue.id;
        if let Some(modal) = self.modal.as_ref() {
            modal.update(cx, |m, cx| {
                m.saving = true;
                cx.notify();
            });
        }
        cx.notify();

        let service = self.queue_service();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let membership = service.save_live(queue).await.map_err(RepoFailure::from)?;
                Ok::<_, RepoFailure>(membership.map_err(engine_failure))
            },
            move |this, result, cx| match result {
                Ok(membership) => {
                    Self::log_membership_outcome(id, &membership);
                    this.close_modal(cx);
                    this.reload(cx);
                }
                Err(message) => this.on_save_error(&message.text(), cx),
            },
            cx,
        );
    }

    fn on_save_error(&mut self, message: &str, cx: &mut Context<Self>) {
        tracing::warn!(error = %message, "queue save failed");
        if let Some(modal) = self.modal.as_ref() {
            modal.update(cx, |m, cx| {
                m.saving = false;
                cx.notify();
            });
        }
        cx.push_toast(ToastKind::Error, tr!("queues_save_failed", error = message));
        cx.notify();
    }
}

impl Render for QueuesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();

        let stats = self.render_stats(&palette, density, cx);
        let subheader_left = self.render_subheader_left(&palette, density, cx);
        let subheader_right = self.render_subheader_right(&palette, density, cx);

        let subtitle = div()
            .font_family(cx.body_family())
            .text_size(STATS_FS)
            .text_color(palette.text_muted)
            .child(tr!("queues_subtitle"));

        let visible_count = self.visible_indices().len();
        let body = if self.queues.is_empty() {
            load_notice(
                &self.list_load,
                LoadNotice {
                    id: "queues-load",
                    loading: tr!("queues_loading"),
                    width: NoticeWidth::Pane,
                },
                cx.listener(|this, _: &ClickEvent, _, cx| this.retry_list_load(cx)),
                &palette,
                density,
                cx,
            )
            .unwrap_or_else(|| {
                empty_state(tr!("queues_empty"), &palette)
                    .density(density)
                    .into_any_element()
            })
        } else if visible_count == 0 {
            empty_state(tr!("queues_no_filter_match"), &palette)
                .density(density)
                .into_any_element()
        } else {
            self.queue_grid(&palette, density, cx)
        };

        let scroll = div()
            .id("queues-scroll")
            .flex_1()
            .h_full()
            .overflow_y_revealing_focus()
            .bg(palette.base)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(spacing(Spacing::Sm, density))
                    .p(spacing(Spacing::Md, density))
                    .child(subtitle)
                    .child(body)
                    .children(self.scheduled.clone()),
            );

        let body_col = div().flex_1().h_full().flex().flex_col().child(scroll);

        let frame = page_frame(
            vec![
                BreadcrumbCrumb::leaf(tr!("queues_breadcrumb_automation")),
                BreadcrumbCrumb::leaf(tr!("queues_breadcrumb_queues")),
            ],
            &palette,
        )
        .header_right(stats)
        .subheader_left(subheader_left)
        .subheader_right(subheader_right)
        .density(density)
        .body(body_col);

        let modal_overlay = self.modal.clone();

        let delete_overlay = self.pending_delete.get().copied().and_then(|id| {
            let name = self.queues.iter().find(|q| q.id == id)?.name.clone();
            Some(self.render_delete_confirm(SharedString::from(name), &palette, cx))
        });
        let free_overlay = self.pending_free.get().copied().and_then(|id| {
            let name = self.queues.iter().find(|q| q.id == id)?.name.clone();
            Some(self.render_free_confirm(SharedString::from(name), &palette, cx))
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.base)
            .child(frame)
            .children(modal_overlay)
            .children(delete_overlay)
            .children(free_overlay)
    }
}
