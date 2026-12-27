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

#[cfg(test)]
mod tests {
    use forge_components::{Density, ThemeId};
    use forge_engine::{QueueDepth, QueueDepths};
    use forge_storage::Language;
    use forge_storage::MockQueueRepo;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, size};

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        StubActions, alive_tasks, held_queue_scheduler, pump, pump_until, runtime, settle_until,
        settle_until_tasks_drain_to, worker_runtime,
    };
    use forge_components::Presentation;
    use forge_components::Toasts;

    const FREE_WINDOW_W: f32 = 1000.0;
    const FREE_WINDOW_H: f32 = 700.0;
    const FREE_BUTTONS_W: f32 = 640.0;
    const FREE_BUTTONS_H: f32 = 48.0;
    const FREE_SCAN_STEP: f32 = 8.0;

    fn queue(id: QueueId) -> Queue {
        Queue {
            id,
            name: "Default".to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::MIN,
        }
    }

    fn busy(id: QueueId) -> QueueDepths {
        QueueDepths::from([(
            id,
            QueueDepth {
                pending: 4,
                in_flight: 1,
                overflowed: 2,
            },
        )])
    }

    fn mount(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        id: QueueId,
        health: Entity<QueueHealth>,
    ) -> Entity<QueuesView> {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        let scheduler = held_queue_scheduler(rt, queue(id));
        let mut repo = MockQueueRepo::new();
        repo.expect_list().returning(move || Ok(vec![queue(id)]));
        let view = cx.update(|cx| {
            cx.new(|cx| {
                QueuesView::new(
                    health,
                    scheduler,
                    Arc::new(repo),
                    Arc::new(StubActions),
                    rt.handle().clone(),
                    cx,
                )
            })
        });
        pump(rt);
        cx.run_until_parked();
        view
    }

    struct Shown {
        view: Entity<QueuesView>,
    }

    impl Render for Shown {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.view.clone())
        }
    }

    fn on_screen<'a>(
        cx: &'a mut TestAppContext,
        view: &Entity<QueuesView>,
    ) -> &'a mut VisualTestContext {
        cx.update(forge_components::bind_confirm_keys);
        let view = view.clone();
        let (_, vcx) = cx.add_window_view(move |_, _| Shown { view });
        vcx.simulate_resize(size(px(FREE_WINDOW_W), px(FREE_WINDOW_H)));
        vcx.run_until_parked();
        vcx
    }

    fn staged_free(view: &Entity<QueuesView>, cx: &mut TestAppContext) -> Option<QueueId> {
        view.read_with(cx, |view, _| view.pending_free.get().copied())
    }

    async fn applied_live(
        repo: Arc<dyn QueueRepo>,
        scheduler: QueueSchedulerHandle,
        id: QueueId,
    ) -> Result<(), LiveApplyFailure> {
        QueueService::new(repo, scheduler)
            .apply_live(id)
            .await
            .map_err(LiveApplyFailure::from)
    }

    fn free_feedback() -> (ToastKind, String) {
        (
            ToastKind::Info,
            tr!("queues_free_feedback", name = "Default", count = 0),
        )
    }

    fn mounted(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        id: QueueId,
    ) -> Entity<QueuesView> {
        let health = cx.new(|_| QueueHealth::default());
        mount(cx, rt, id, health)
    }

    struct CardButtons {
        view: Entity<QueuesView>,
    }

    impl Render for CardButtons {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = cx.palette();
            let density = cx.density();
            let buttons = self.view.update(cx, |view, cx| {
                let view = &*view;
                view.queues
                    .first()
                    .map(|row| view.card_buttons(0, row, &palette, density, cx))
            });
            div().w(px(FREE_BUTTONS_W)).children(buttons)
        }
    }

    fn row_depth(view: &Entity<QueuesView>, cx: &mut TestAppContext) -> Option<(u32, u32, u64)> {
        view.read_with(cx, |view, _| {
            view.queues
                .first()
                .map(|row| (row.pending, row.in_flight, row.overflowed))
        })
    }

    fn mount_stored(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        scheduler: QueueSchedulerHandle,
        stored: Vec<Queue>,
    ) -> Entity<QueuesView> {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        let mut repo = MockQueueRepo::new();
        repo.expect_list().returning(move || Ok(stored.clone()));
        mount_over(cx, rt, scheduler, repo)
    }

    fn mount_over(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        scheduler: QueueSchedulerHandle,
        repo: MockQueueRepo,
    ) -> Entity<QueuesView> {
        let health = cx.new(|_| QueueHealth::default());
        let view = cx.update(|cx| {
            cx.new(|cx| {
                QueuesView::new(
                    health,
                    scheduler,
                    Arc::new(repo),
                    Arc::new(StubActions),
                    rt.handle().clone(),
                    cx,
                )
            })
        });
        settle(cx, rt);
        view
    }

    fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        crate::test_support::settle_runtime_work(cx, rt);
    }

    fn diverged(view: &Entity<QueuesView>, cx: &mut TestAppContext) -> Vec<QueueId> {
        view.read_with(cx, |view, _| {
            view.queues
                .iter()
                .filter(|row| !row.live)
                .map(|row| row.id)
                .collect()
        })
    }

    fn toasts(cx: &mut TestAppContext) -> Vec<(ToastKind, String)> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|t| (t.kind, t.message.to_string()))
                .collect()
        })
    }

    fn named(id: QueueId, name: &str) -> Queue {
        Queue {
            name: name.to_owned(),
            ..queue(id)
        }
    }

    const STORE_FAILURE: &str = "disk gone";

    fn live_mode(
        rt: &tokio::runtime::Runtime,
        scheduler: &QueueSchedulerHandle,
        id: QueueId,
    ) -> Option<QueueMode> {
        rt.block_on(scheduler.queue_states())
            .unwrap()
            .get(&id)
            .map(|state| state.mode)
    }

    fn row_mode(
        view: &Entity<QueuesView>,
        id: QueueId,
        cx: &mut TestAppContext,
    ) -> Option<QueueMode> {
        view.read_with(cx, |view, _| {
            view.queues.iter().find(|q| q.id == id).map(|q| q.mode)
        })
    }

    fn acting_on(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        view: &Entity<QueuesView>,
        act: impl FnOnce(&mut QueuesView, &mut Context<QueuesView>),
    ) {
        let background_tasks = alive_tasks(rt);
        view.update(cx, act);
        settle_until_tasks_drain_to(cx, rt, background_tasks);
    }

    fn saving_repo(
        stored: Vec<Queue>,
        outcome: Result<(), &'static str>,
    ) -> (MockQueueRepo, Arc<std::sync::Mutex<Vec<Queue>>>) {
        let saved = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = Arc::clone(&saved);
        let mut repo = MockQueueRepo::new();
        repo.expect_list().returning(move || Ok(stored.clone()));
        repo.expect_save().returning(move |queue| {
            outcome.map_err(|reason| forge_storage::StorageError::Connection {
                reason: reason.to_owned(),
            })?;
            recorded.lock().unwrap().push(queue.clone());
            Ok(())
        });
        (repo, saved)
    }

    fn with_open_modal(view: &Entity<QueuesView>, cx: &mut TestAppContext) {
        view.update(cx, |view, cx| {
            view.modal = Some(cx.new(|cx| EditQueueModal::new(None, "", "", 1, cx)));
        });
    }

    fn draft(editing: Option<QueueId>, concurrency: u32) -> QueueDraft {
        QueueDraft {
            editing,
            name: "Saved".to_owned(),
            description: String::new(),
            concurrency,
        }
    }

    fn modal_state(view: &Entity<QueuesView>, cx: &mut TestAppContext) -> Option<bool> {
        view.read_with(cx, |view, cx| {
            view.modal.as_ref().map(|modal| modal.read(cx).saving)
        })
    }

    fn mount_over_in_english(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        scheduler: QueueSchedulerHandle,
        repo: MockQueueRepo,
    ) -> Entity<QueuesView> {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        mount_over(cx, rt, scheduler, repo)
    }

    fn run_of(action_id: ActionId) -> RunningAction {
        RunningAction {
            action_id,
            started_at: Instant::now(),
        }
    }

    fn stored_action(name: &str, queue_id: QueueId) -> forge_types::Action {
        forge_types::Action {
            id: ActionId::new(),
            name: name.to_owned(),
            group: None,
            queue_id,
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: forge_types::ExecutionMode::default(),
            description: None,
            sub_actions: vec![],
        }
    }

    fn set_running(
        health: &Entity<QueueHealth>,
        id: QueueId,
        runs: Vec<RunningAction>,
        cx: &mut TestAppContext,
    ) {
        health.update(cx, |health, cx| {
            health.apply_running(forge_engine::QueueRunning::from([(id, runs)]));
            cx.notify();
        });
    }

    struct CountedLoads {
        view: Entity<QueuesView>,
        loads: Arc<std::sync::atomic::AtomicUsize>,
        actions: Arc<std::sync::Mutex<Vec<forge_types::Action>>>,
    }

    impl CountedLoads {
        fn count(&self) -> usize {
            self.loads.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn settle_at(
            &self,
            expected: usize,
            rt: &tokio::runtime::Runtime,
            cx: &mut TestAppContext,
        ) {
            pump_until(rt, || {
                cx.run_until_parked();
                self.count() >= expected
            });
            pump(rt);
            cx.run_until_parked();
        }

        fn running_names(&self, cx: &mut TestAppContext) -> Vec<String> {
            self.view.read_with(cx, |view, _| {
                view.queues
                    .first()
                    .map(|row| row.running.iter().map(|run| run.name.clone()).collect())
                    .unwrap_or_default()
            })
        }
    }

    fn mount_counted(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        id: QueueId,
        health: Entity<QueueHealth>,
    ) -> CountedLoads {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        let scheduler = held_queue_scheduler(rt, queue(id));
        let loads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let actions = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut queue_repo = MockQueueRepo::new();
        let counted = Arc::clone(&loads);
        queue_repo.expect_list().returning(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![queue(id)])
        });
        let mut action_repo = forge_storage::MockActionRepo::new();
        let stored = Arc::clone(&actions);
        action_repo
            .expect_list()
            .returning(move || Ok(stored.lock().unwrap().clone()));
        let view = cx.update(|cx| {
            cx.new(|cx| {
                QueuesView::new(
                    health,
                    scheduler,
                    Arc::new(queue_repo),
                    Arc::new(action_repo),
                    rt.handle().clone(),
                    cx,
                )
            })
        });
        let counted = CountedLoads {
            view,
            loads,
            actions,
        };
        counted.settle_at(1, rt, cx);
        counted
    }

    mod free {
        use super::*;

        #[gpui::test]
        fn button_stages_prompt_without_freeing(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let view = mounted(cx, &rt, id);
            let mut reached = None;
            {
                let shown = view.clone();
                let (_, vcx) = cx.add_window_view(move |_, _| CardButtons { view: shown });
                vcx.run_until_parked();
                let mut y = FREE_SCAN_STEP / 2.0;
                'scan: while y < FREE_BUTTONS_H {
                    let mut x = FREE_SCAN_STEP / 2.0;
                    while x < FREE_BUTTONS_W {
                        vcx.simulate_click(point(px(x), px(y)), Modifiers::none());
                        reached = view.read_with(vcx, |view, _| view.pending_free.get().copied());
                        if reached.is_some() {
                            break 'scan;
                        }
                        x += FREE_SCAN_STEP;
                    }
                    y += FREE_SCAN_STEP;
                }
            }
            settle(cx, &rt);

            assert_eq!(reached, Some(id));
            assert!(!toasts(cx).contains(&free_feedback()));
        }

        #[gpui::test]
        fn escape_cancels_prompt(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let view = mounted(cx, &rt, id);
            view.update(cx, |view, cx| view.request_free(id, cx));
            {
                let vcx = on_screen(cx, &view);
                vcx.simulate_keystrokes("escape");
                vcx.run_until_parked();
            }
            settle(cx, &rt);

            assert_eq!((staged_free(&view, cx), toasts(cx)), (None, Vec::new()));
        }

        #[gpui::test]
        fn enter_frees_named_queue(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let view = mounted(cx, &rt, id);
            view.update(cx, |view, cx| view.request_free(id, cx));
            {
                let vcx = on_screen(cx, &view);
                vcx.simulate_keystrokes("enter");
                vcx.run_until_parked();
            }
            settle(cx, &rt);

            assert_eq!(
                (staged_free(&view, cx), toasts(cx)),
                (None, vec![free_feedback()])
            );
        }

        #[gpui::test]
        fn confirm_after_cancel_does_nothing(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let view = mounted(cx, &rt, id);

            view.update(cx, |view, cx| {
                view.request_free(id, cx);
                view.cancel_free(cx);
                view.confirm_free(cx);
            });
            settle(cx, &rt);

            assert_eq!(toasts(cx), Vec::new());
        }

        #[gpui::test]
        fn confirming_twice_frees_once(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let view = mounted(cx, &rt, id);

            view.update(cx, |view, cx| {
                view.request_free(id, cx);
                view.confirm_free(cx);
                view.confirm_free(cx);
            });
            settle(cx, &rt);

            assert_eq!(toasts(cx), vec![free_feedback()]);
        }

        #[gpui::test]
        fn confirm_does_nothing_when_queue_gone(cx: &mut TestAppContext) {
            let rt = runtime();
            let view = mounted(cx, &rt, QueueId::new());

            view.update(cx, |view, cx| {
                view.request_free(QueueId::new(), cx);
                view.confirm_free(cx);
            });
            settle(cx, &rt);

            assert_eq!((staged_free(&view, cx), toasts(cx)), (None, Vec::new()));
        }

        #[gpui::test]
        fn does_nothing_when_queue_not_listed(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, named(id, "Alerts"));
            let view = mount_stored(cx, &rt, scheduler, vec![named(id, "Alerts")]);

            acting_on(cx, &rt, &view, |view, cx| view.free(QueueId::new(), cx));

            assert_eq!(toasts(cx), Vec::new());
        }

        #[gpui::test]
        fn toasts_error_when_scheduler_lost_queue(cx: &mut TestAppContext) {
            let rt = runtime();
            let (live, lost) = (QueueId::new(), QueueId::new());
            let scheduler = held_queue_scheduler(&rt, named(live, "Alerts"));
            let view = mount_stored(cx, &rt, scheduler, vec![named(lost, "Lost")]);

            acting_on(cx, &rt, &view, |view, cx| view.free(lost, cx));
            settle(cx, &rt);

            let shown = toasts(cx);
            assert!(
                matches!(shown.as_slice(), [(ToastKind::Error, _)]),
                "{shown:?}"
            );
        }
    }

    mod queue_filter {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::running(QueueMode::RUNNING, false)]
        #[case::draining(QueueMode::DRAINING, false)]
        #[case::holding(QueueMode::HOLDING, true)]
        #[case::paused(QueueMode::PAUSED, true)]
        fn splits_rows_on_frozen_processing(#[case] mode: QueueMode, #[case] paused: bool) {
            let row = QueueRow {
                id: QueueId::new(),
                name: String::new(),
                description: String::new(),
                blocking: true,
                concurrency: 1,
                mode,
                live: true,
                pending: 0,
                in_flight: 0,
                overflowed: 0,
                actions: 0,
                running: Vec::new(),
            };

            assert_eq!(
                (
                    QueueFilter::Paused.keeps(&row),
                    QueueFilter::Running.keeps(&row)
                ),
                (paused, !paused)
            );
        }
    }

    mod depth {
        use super::*;

        #[gpui::test]
        fn health_change_updates_row_without_reload(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let health = cx.new(|_| QueueHealth::default());
            let view = mount(cx, &rt, id, health.clone());

            health.update(cx, |health, cx| {
                health.apply_depths(busy(id));
                cx.notify();
            });
            cx.run_until_parked();

            assert_eq!(row_depth(&view, cx), Some((4, 1, 2)));
        }

        #[gpui::test]
        fn rows_loaded_later_show_existing_depths(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let health = cx.new(|_| {
                let mut health = QueueHealth::default();
                health.apply_depths(busy(id));
                health
            });

            let view = mount(cx, &rt, id, health);

            assert_eq!(row_depth(&view, cx), Some((4, 1, 2)));
        }
    }

    mod live_flag {
        use super::*;

        #[gpui::test]
        fn flags_stored_queue_scheduler_does_not_run(cx: &mut TestAppContext) {
            let rt = runtime();
            let (live, orphan) = (QueueId::new(), QueueId::new());
            let scheduler = held_queue_scheduler(&rt, queue(live));

            let view = mount_stored(cx, &rt, scheduler, vec![queue(live), queue(orphan)]);

            assert_eq!(diverged(&view, cx), vec![orphan]);
        }
    }

    mod apply_live {
        use super::*;

        #[gpui::test]
        fn registers_queue_clearing_flag(cx: &mut TestAppContext) {
            let rt = runtime();
            let (live, orphan) = (QueueId::new(), QueueId::new());
            let scheduler = held_queue_scheduler(&rt, queue(live));
            let view = mount_stored(cx, &rt, scheduler, vec![queue(live), queue(orphan)]);

            view.update(cx, |view, cx| view.apply_live(orphan, cx));
            settle(cx, &rt);

            assert_eq!(
                (diverged(&view, cx), toasts(cx)),
                (
                    Vec::new(),
                    vec![(ToastKind::Success, tr!("queues_apply_live_done"))]
                )
            );
        }

        #[gpui::test]
        fn toasts_failure_when_queue_deleted_meanwhile(cx: &mut TestAppContext) {
            let rt = runtime();
            let (live, orphan) = (QueueId::new(), QueueId::new());
            let scheduler = held_queue_scheduler(&rt, queue(live));
            let view = mount_stored(cx, &rt, scheduler, vec![queue(live), queue(orphan)]);

            view.update(cx, |view, cx| view.apply_live(QueueId::new(), cx));
            settle(cx, &rt);

            assert_eq!(
                (diverged(&view, cx), toasts(cx)),
                (
                    vec![orphan],
                    vec![(
                        ToastKind::Error,
                        tr!(
                            "queues_apply_live_failed",
                            error = tr!("queues_apply_live_missing")
                        )
                    )]
                )
            );
        }
    }

    mod request_delete {
        use super::*;

        fn staged_for_delete(
            cx: &mut TestAppContext,
            pick: fn(QueueId) -> QueueId,
        ) -> (QueueId, Option<QueueId>) {
            let rt = runtime();
            let impostor = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, named(DEFAULT_QUEUE_ID, "Main"));
            let view = mount_stored(
                cx,
                &rt,
                scheduler,
                vec![named(DEFAULT_QUEUE_ID, "Main"), named(impostor, "Default")],
            );
            let asked = pick(impostor);

            let pending = view.update(cx, |view, cx| {
                view.request_delete(asked, cx);
                view.pending_delete.get().copied()
            });
            (asked, pending)
        }

        #[gpui::test]
        fn refuses_default_queue(cx: &mut TestAppContext) {
            let (_, pending) = staged_for_delete(cx, |_| DEFAULT_QUEUE_ID);

            assert_eq!(pending, None);
        }

        #[gpui::test]
        fn stages_queue_named_default(cx: &mut TestAppContext) {
            let (asked, pending) = staged_for_delete(cx, |impostor| impostor);

            assert_eq!(pending, Some(asked));
        }
    }

    mod toggle_mode {
        use super::*;
        use rstest::rstest;

        fn mode_after(toggles: &[QueueMode]) -> (Option<QueueMode>, Option<QueueMode>) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let rt = runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, named(id, "Alerts"));
            let view = mount_stored(cx, &rt, scheduler.clone(), vec![named(id, "Alerts")]);

            for toggled in toggles {
                acting_on(cx, &rt, &view, |view, cx| {
                    view.toggle_mode(id, *toggled, cx);
                });
            }

            (row_mode(&view, id, cx), live_mode(&rt, &scheduler, id))
        }

        #[rstest]
        #[case::paused(QueueMode::PAUSED)]
        #[case::draining(QueueMode::DRAINING)]
        fn applies_inactive_mode(#[case] toggled: QueueMode) {
            assert_eq!(mode_after(&[toggled]), (Some(toggled), Some(toggled)));
        }

        #[rstest]
        #[case::holding(&[QueueMode::HOLDING])]
        #[case::draining(&[QueueMode::DRAINING, QueueMode::DRAINING])]
        fn returns_to_running_when_toggling_active_mode(#[case] toggles: &[QueueMode]) {
            assert_eq!(
                mode_after(toggles),
                (Some(QueueMode::RUNNING), Some(QueueMode::RUNNING))
            );
        }
    }

    mod pause_all {
        use super::*;

        struct PausedAll {
            live_mode: Option<QueueMode>,
            toasts: Vec<(ToastKind, String)>,
        }

        fn pause_all_with_two_lost_queues(cx: &mut TestAppContext) -> PausedAll {
            let rt = runtime();
            let (first_lost, second_lost, live) = (QueueId::new(), QueueId::new(), QueueId::new());
            let scheduler = held_queue_scheduler(&rt, named(live, "Alerts"));
            let view = mount_stored(
                cx,
                &rt,
                scheduler.clone(),
                vec![
                    named(first_lost, "Lost one"),
                    named(second_lost, "Lost two"),
                    named(live, "Alerts"),
                ],
            );

            acting_on(cx, &rt, &view, |view, cx| view.pause_all(cx));
            settle(cx, &rt);

            PausedAll {
                live_mode: live_mode(&rt, &scheduler, live),
                toasts: toasts(cx),
            }
        }

        #[gpui::test]
        fn reports_first_failure_once(cx: &mut TestAppContext) {
            let shown = pause_all_with_two_lost_queues(cx).toasts;

            assert!(
                matches!(shown.as_slice(), [(ToastKind::Error, _)]),
                "{shown:?}"
            );
        }

        #[gpui::test]
        fn pauses_queues_after_failure(cx: &mut TestAppContext) {
            assert_eq!(
                pause_all_with_two_lost_queues(cx).live_mode,
                Some(QueueMode::PAUSED)
            );
        }
    }

    mod persist {
        use super::*;
        use rstest::rstest;

        #[gpui::test]
        fn registers_new_queue_live(cx: &mut TestAppContext) {
            let rt = runtime();
            let live = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, named(live, "Alerts"));
            let (repo, saved) = saving_repo(vec![named(live, "Alerts")], Ok(()));
            let view = mount_over_in_english(cx, &rt, scheduler.clone(), repo);
            with_open_modal(&view, cx);

            view.update(cx, |view, cx| {
                view.persist(&draft(None, PARALLEL_CONCURRENCY), cx);
            });
            settle_until(cx, &rt, |cx| modal_state(&view, cx).is_none());

            let new_id = saved.lock().unwrap()[0].id;
            assert_ne!(new_id, live);
            assert_eq!(live_mode(&rt, &scheduler, new_id), Some(QueueMode::RUNNING));
        }

        struct Edited {
            saved: Vec<Queue>,
            live_queues: usize,
        }

        fn save_edit(id: QueueId, asked: u32) -> Edited {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let rt = runtime();
            let scheduler = held_queue_scheduler(&rt, named(id, "Alerts"));
            let (repo, saved) = saving_repo(vec![named(id, "Alerts")], Ok(()));
            let view = mount_over_in_english(cx, &rt, scheduler.clone(), repo);

            acting_on(cx, &rt, &view, |view, cx| {
                view.persist(&draft(Some(id), asked), cx);
            });

            let saved = saved.lock().unwrap().clone();
            Edited {
                saved,
                live_queues: rt.block_on(scheduler.queue_states()).unwrap().len(),
            }
        }

        #[test]
        fn edit_keeps_queue_id() {
            let id = QueueId::new();

            let saved = save_edit(id, MAX_CONCURRENCY).saved;

            assert_eq!(saved.last().map(|queue| queue.id), Some(id));
        }

        #[test]
        fn edit_registers_no_extra_live_queue() {
            assert_eq!(save_edit(QueueId::new(), MAX_CONCURRENCY).live_queues, 1);
        }

        #[rstest]
        #[case::at_max(MAX_CONCURRENCY, MAX_CONCURRENCY)]
        #[case::over_max(MAX_CONCURRENCY + 1, MAX_CONCURRENCY)]
        #[case::under_min(MIN_CONCURRENCY - 1, MIN_CONCURRENCY)]
        fn clamps_concurrency(#[case] asked: u32, #[case] kept: u32) {
            let saved = save_edit(QueueId::new(), asked).saved;

            assert_eq!(
                saved.last().map(|queue| queue.concurrency.get()),
                Some(kept)
            );
        }

        struct FailedSave {
            modal: Option<bool>,
            live_queues: usize,
            toasts: Vec<(ToastKind, String)>,
        }

        fn failed_save(cx: &mut TestAppContext) -> FailedSave {
            let rt = runtime();
            let live = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, named(live, "Alerts"));
            let (repo, _saved) = saving_repo(vec![named(live, "Alerts")], Err(STORE_FAILURE));
            let view = mount_over_in_english(cx, &rt, scheduler.clone(), repo);
            with_open_modal(&view, cx);

            acting_on(cx, &rt, &view, |view, cx| {
                view.persist(&draft(None, PARALLEL_CONCURRENCY), cx);
            });

            FailedSave {
                modal: modal_state(&view, cx),
                live_queues: rt.block_on(scheduler.queue_states()).unwrap().len(),
                toasts: toasts(cx),
            }
        }

        #[gpui::test]
        fn keeps_modal_open_when_save_fails(cx: &mut TestAppContext) {
            assert_eq!(failed_save(cx).modal, Some(false));
        }

        #[gpui::test]
        fn registers_nothing_when_save_fails(cx: &mut TestAppContext) {
            assert_eq!(failed_save(cx).live_queues, 1);
        }

        #[gpui::test]
        fn toasts_error_when_save_fails(cx: &mut TestAppContext) {
            let shown = failed_save(cx).toasts;

            assert!(
                matches!(shown.as_slice(), [(ToastKind::Error, _)]),
                "{shown:?}"
            );
        }
    }

    mod queue_service {
        use super::*;

        #[test]
        fn delete_keeps_queue_live_when_store_refuses() {
            let rt = runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, named(id, "Alerts"));
            let mut repo = MockQueueRepo::new();
            repo.expect_delete_reassigning_actions().returning(|_| {
                Err(forge_storage::StorageError::Connection {
                    reason: STORE_FAILURE.to_owned(),
                })
            });

            let deleted =
                rt.block_on(QueueService::new(Arc::new(repo), scheduler.clone()).delete(id));

            assert_eq!(
                (deleted.is_err(), live_mode(&rt, &scheduler, id)),
                (true, Some(QueueMode::HOLDING))
            );
        }

        #[test]
        fn delete_keeps_scheduler_when_queue_already_gone() {
            let rt = runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, named(id, "Alerts"));
            let mut repo = MockQueueRepo::new();
            repo.expect_delete_reassigning_actions()
                .returning(|_| Ok(None));

            let deleted =
                rt.block_on(QueueService::new(Arc::new(repo), scheduler.clone()).delete(id));

            assert_eq!(
                (deleted.is_ok(), live_mode(&rt, &scheduler, id)),
                (true, Some(QueueMode::HOLDING))
            );
        }

        #[test]
        fn apply_live_reconfigures_running_queue() {
            let rt = runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, queue(id));
            let mut changed = queue(id);
            changed.concurrency = NonZeroU32::new(3).unwrap();
            let mut repo = MockQueueRepo::new();
            repo.expect_list()
                .returning(move || Ok(vec![changed.clone()]));

            let outcome = rt.block_on(applied_live(Arc::new(repo), scheduler.clone(), id));
            let states = rt.block_on(scheduler.queue_states());

            assert_eq!(outcome, Ok(()));
            assert!(states.is_ok_and(|s| s.contains_key(&id)));
        }

        fn refusing_save() -> MockQueueRepo {
            let mut refusing = MockQueueRepo::new();
            refusing.expect_save().returning(|_| {
                Err(forge_storage::StorageError::Connection {
                    reason: STORE_FAILURE.to_owned(),
                })
            });
            refusing
        }

        #[test]
        fn save_live_registers_saved_queue() {
            let rt = runtime();
            let scheduler = held_queue_scheduler(&rt, named(QueueId::new(), "Alerts"));
            let mut accepting = MockQueueRepo::new();
            accepting.expect_save().returning(|_| Ok(()));
            let saved = named(QueueId::new(), "Saved");

            let accepted = rt.block_on(
                QueueService::new(Arc::new(accepting), scheduler.clone()).save_live(saved.clone()),
            );

            assert!(matches!(accepted, Ok(Ok(_))), "{accepted:?}");
            assert!(live_mode(&rt, &scheduler, saved.id).is_some());
        }

        #[test]
        fn save_live_keeps_queue_store_refused_out_of_scheduler() {
            let rt = runtime();
            let scheduler = held_queue_scheduler(&rt, named(QueueId::new(), "Alerts"));
            let refused = named(QueueId::new(), "Refused");

            let turned_down = rt.block_on(
                QueueService::new(Arc::new(refusing_save()), scheduler.clone())
                    .save_live(refused.clone()),
            );

            assert_eq!(
                (turned_down.is_err(), live_mode(&rt, &scheduler, refused.id)),
                (true, None)
            );
        }

        fn service_listing(
            rt: &tokio::runtime::Runtime,
            known: &Queue,
        ) -> (QueueService, QueueSchedulerHandle) {
            let scheduler = held_queue_scheduler(rt, named(QueueId::new(), "Alerts"));
            let listed = vec![known.clone()];
            let mut repo = MockQueueRepo::new();
            repo.expect_list().returning(move || Ok(listed.clone()));
            (
                QueueService::new(Arc::new(repo), scheduler.clone()),
                scheduler,
            )
        }

        #[test]
        fn apply_live_registers_stored_queue() {
            let rt = runtime();
            let known = named(QueueId::new(), "Known");
            let (service, scheduler) = service_listing(&rt, &known);

            let applied = rt.block_on(service.apply_live(known.id));

            assert!(applied.is_ok(), "{applied:?}");
            assert!(live_mode(&rt, &scheduler, known.id).is_some());
        }

        #[test]
        fn apply_live_returns_missing_when_not_stored() {
            let rt = runtime();
            let (service, _scheduler) = service_listing(&rt, &named(QueueId::new(), "Known"));

            let missing = rt.block_on(service.apply_live(QueueId::new()));

            assert!(
                matches!(missing, Err(forge_engine::QueueApplyError::Missing)),
                "{missing:?}"
            );
        }

        #[test]
        fn delete_stops_queue_live() {
            let rt = runtime();
            let doomed = named(QueueId::new(), "Doomed");
            let scheduler = held_queue_scheduler(&rt, doomed.clone());
            rt.block_on(async {
                let provider = crate::test_support::sandboxed_provider().await;
                let queues = provider.queue_repo();
                queues.save(&named(DEFAULT_QUEUE_ID, "Main")).await.unwrap();
                queues.save(&doomed).await.unwrap();

                QueueService::new(queues, scheduler.clone())
                    .delete(doomed.id)
                    .await
                    .unwrap();
            });

            assert_eq!(live_mode(&rt, &scheduler, doomed.id), None);
        }
    }

    mod live_apply_failure {
        use super::*;
        use rstest::rstest;

        #[test]
        fn hides_store_diagnostic() {
            let shown =
                crate::test_support::shown_in_english(forge_storage::StorageError::Connection {
                    reason: "disk gone".to_owned(),
                });
            let rt = runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, queue(id));
            let mut repo = MockQueueRepo::new();
            repo.expect_list().returning(|| {
                Err(forge_storage::StorageError::Connection {
                    reason: "disk gone".to_owned(),
                })
            });

            let outcome = rt.block_on(applied_live(Arc::new(repo), scheduler, id));

            assert_eq!(outcome.map_err(LiveApplyFailure::message), Err(shown));
        }

        #[test]
        fn defers_missing_queue_translation_to_ui_thread() {
            let rt = worker_runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, queue(id));
            let mut repo = MockQueueRepo::new();
            repo.expect_list().returning(|| Ok(Vec::new()));

            let joined = rt.block_on(rt.spawn(applied_live(Arc::new(repo), scheduler, id)));
            install_language(Language::Uk);

            assert_eq!(
                joined
                    .ok()
                    .map(|outcome| outcome.map_err(LiveApplyFailure::message)),
                Some(Err("черги більше не існує".to_owned()))
            );
        }

        #[test]
        fn defers_store_failure_translation_to_ui_thread() {
            let shown =
                crate::test_support::shown_in_english(forge_storage::StorageError::Connection {
                    reason: "disk gone".to_owned(),
                });
            let rt = worker_runtime();
            let id = QueueId::new();
            let scheduler = held_queue_scheduler(&rt, queue(id));
            let mut repo = MockQueueRepo::new();
            repo.expect_list().returning(|| {
                Err(forge_storage::StorageError::Connection {
                    reason: "disk gone".to_owned(),
                })
            });

            let joined = rt.block_on(rt.spawn(applied_live(Arc::new(repo), scheduler, id)));

            assert_eq!(
                joined
                    .ok()
                    .map(|outcome| outcome.map_err(LiveApplyFailure::message)),
                Some(Err(shown))
            );
        }

        #[rstest]
        #[case::queue_missing(LiveApplyFailure::QueueMissing, "черги більше не існує")]
        #[case::scheduler_lost(
            LiveApplyFailure::SchedulerLostQueue,
            "планувальник не знає цієї черги"
        )]
        #[case::failed(
            LiveApplyFailure::Failed(forge_ui_base::RepoFailure::localized("disk gone")),
            "disk gone"
        )]
        fn message_resolves_in_installed_language(
            #[case] failure: LiveApplyFailure,
            #[case] expected: &str,
        ) {
            install_language(Language::Uk);

            assert_eq!(failure.message(), expected);
        }
    }

    mod running_entries {
        use super::*;

        #[test]
        fn names_run_after_known_action() {
            let known = ActionId::new();
            let names = HashMap::from([(known, "Intro".to_owned())]);
            let runs = [run_of(known)];

            let entries = running_entries(&runs, &names);

            assert_eq!(
                entries
                    .iter()
                    .map(|entry| (entry.name.as_str(), entry.started_at))
                    .collect::<Vec<_>>(),
                vec![("Intro", runs[0].started_at)]
            );
        }

        #[test]
        fn names_unknown_action_run_with_placeholder() {
            let runs = [run_of(ActionId::new())];

            let entries = running_entries(&runs, &HashMap::new());

            assert_eq!(
                entries
                    .iter()
                    .map(|entry| (entry.name.as_str(), entry.started_at))
                    .collect::<Vec<_>>(),
                vec![(UNNAMED_ACTION, runs[0].started_at)]
            );
        }
    }

    mod elapsed_text {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::zero(Duration::ZERO, "0ms")]
        #[case::just_below_second(Duration::from_millis(999), "999ms")]
        #[case::one_second(Duration::from_millis(1_000), "1s")]
        #[case::over_minute(Duration::from_secs(61), "1m 1s")]
        fn switches_from_milliseconds_to_uptime_at_one_second(
            #[case] elapsed: Duration,
            #[case] expected: &str,
        ) {
            install_language(Language::En);

            let shown = elapsed_text(elapsed).replace(crate::test_support::FORMAT_ISOLATES, "");

            assert_eq!(shown, expected);
        }
    }

    mod running_names {
        use super::*;

        #[gpui::test]
        fn reloads_actions_to_name_unknown_run(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let health = cx.new(|_| QueueHealth::default());
            let screen = mount_counted(cx, &rt, id, health.clone());
            let created = stored_action("Intro", id);
            let created_id = created.id;
            screen.actions.lock().unwrap().push(created);

            set_running(&health, id, vec![run_of(created_id)], cx);
            screen.settle_at(2, &rt, cx);

            assert_eq!(screen.running_names(cx), vec!["Intro".to_owned()]);
        }

        #[gpui::test]
        fn reloads_once_per_unknown_action(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let health = cx.new(|_| QueueHealth::default());
            let screen = mount_counted(cx, &rt, id, health.clone());
            let unknown = ActionId::new();
            set_running(&health, id, vec![run_of(unknown)], cx);
            screen.settle_at(2, &rt, cx);

            set_running(&health, id, vec![run_of(unknown)], cx);
            pump(&rt);
            cx.run_until_parked();

            assert_eq!(screen.count(), 2);
        }

        #[gpui::test]
        fn reloads_again_for_new_unknown_action(cx: &mut TestAppContext) {
            let rt = runtime();
            let id = QueueId::new();
            let health = cx.new(|_| QueueHealth::default());
            let screen = mount_counted(cx, &rt, id, health.clone());
            let (first, second) = (ActionId::new(), ActionId::new());
            set_running(&health, id, vec![run_of(first)], cx);
            screen.settle_at(2, &rt, cx);

            set_running(&health, id, vec![run_of(first), run_of(second)], cx);
            screen.settle_at(3, &rt, cx);

            assert_eq!(screen.count(), 3);
        }
    }
}
