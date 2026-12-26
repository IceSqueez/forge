use std::collections::VecDeque;

use forge_audience_state::LiveViewerCount;
use forge_components::{ForgePalette, fmt_number, fmt_uptime, tr};
use forge_engine::DashboardStats;
use forge_events::{Event, EventSource};
use forge_integration_presence::platform_color;
use forge_types::{DataOrigin, IntegrationId, PlatformId};
use gpui::{Rgba, SharedString};
use time::OffsetDateTime;

use crate::event_categories::EventCategories;
use crate::event_log::EventLog;
use crate::feed_kind::FeedKind;
use forge_integration_presence::connection_roster;

const NO_DATA: &str = "-";

const RECENT_CAP: usize = 50;

#[derive(Clone, Debug)]
pub(crate) struct SourceHue(Option<PlatformId>);

impl SourceHue {
    fn from_source(source: EventSource) -> Self {
        Self(source.to_platform_id())
    }

    pub(crate) fn color(self, palette: &ForgePalette) -> Rgba {
        self.0.map_or(palette.success, |platform| {
            platform_color(platform, palette)
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HomeEvent {
    pub(crate) id: SharedString,
    pub(crate) at: OffsetDateTime,
    pub(crate) source: SharedString,
    pub(crate) name: SharedString,
    pub(crate) desc: SharedString,
    pub(crate) hue: SourceHue,
    data_origin: DataOrigin,
}

impl HomeEvent {
    fn from_event(event: &Event, feed_kind: Option<&FeedKind>) -> Option<Self> {
        if feed_kind.is_some_and(FeedKind::is_run_bookkeeping) {
            return None;
        }
        Some(Self {
            id: event.id.to_string().into(),
            at: event.timestamp,
            source: event.source.as_str().into(),
            name: event.kind.clone().into(),
            desc: EventLog::summarize(event, feed_kind).into(),
            hue: SourceHue::from_source(event.source),
            data_origin: event.data_origin,
        })
    }
}

const THROUGHPUT_WINDOW_SECS: i64 = 60;
const HEALTHY_DROPPED_PERCENT: f64 = 1.0;
const PERCENT_SCALE: f64 = 100.0;
const NO_READING: &str = "-";

#[derive(Default)]
struct ThroughputWindow {
    seconds: VecDeque<(i64, u32)>,
}

impl ThroughputWindow {
    fn record(&mut self, second: i64) {
        if let Some(bucket) = self.seconds.iter_mut().rev().find(|(at, _)| *at == second) {
            bucket.1 += 1;
            return;
        }
        let position = self.seconds.partition_point(|(at, _)| *at < second);
        self.seconds.insert(position, (second, 1));
        let newest = self.seconds.back().map_or(second, |(at, _)| *at);
        while self
            .seconds
            .front()
            .is_some_and(|(at, _)| newest - *at >= THROUGHPUT_WINDOW_SECS)
        {
            self.seconds.pop_front();
        }
    }

    fn samples(&self, now_second: i64) -> Vec<f32> {
        let oldest = now_second - THROUGHPUT_WINDOW_SECS + 1;
        (oldest..=now_second)
            .map(|second| {
                self.seconds
                    .iter()
                    .find(|(at, _)| *at == second)
                    .map_or(0.0, |(_, count)| *count as f32)
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
pub struct StreamHealthReading {
    pub stream_active: bool,
    pub stream_duration: Option<std::time::Duration>,
    pub bitrate_kbps: Option<u32>,
    pub dropped_frames: u64,
    pub total_frames: u64,
    pub fps: f64,
    pub cpu_percent: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ObsHealth {
    pub(crate) live_for: Option<String>,
    pub(crate) bitrate: String,
    pub(crate) bitrate_known: bool,
    pub(crate) dropped: String,
    pub(crate) dropped_pct: Option<String>,
    pub(crate) dropped_ok: bool,
    pub(crate) fps: String,
    pub(crate) cpu: String,
    pub(crate) throughput: Vec<f32>,
}

impl ObsHealth {
    fn from_stats(stats: StreamHealthReading, throughput: Vec<f32>) -> Self {
        let live = stats.stream_active;
        let dropped_share = (live && stats.total_frames > 0)
            .then(|| stats.dropped_frames as f64 / stats.total_frames as f64 * PERCENT_SCALE);
        Self {
            live_for: live.then(|| {
                let duration = fmt_uptime(stats.stream_duration.unwrap_or_default().as_secs());
                tr!("home_health_live_for", duration = duration.as_str())
            }),
            bitrate: stats.bitrate_kbps.filter(|_| live).map_or_else(
                || NO_READING.to_owned(),
                |kbps| fmt_number(f64::from(kbps), 0),
            ),
            bitrate_known: live && stats.bitrate_kbps.is_some(),
            dropped: if live {
                stats.dropped_frames.to_string()
            } else {
                NO_READING.to_owned()
            },
            dropped_pct: dropped_share.map(|share| format!("{}%", fmt_number(share, 2))),
            dropped_ok: dropped_share.is_none_or(|share| share < HEALTHY_DROPPED_PERCENT),
            fps: fmt_number(stats.fps, 1),
            cpu: fmt_number(stats.cpu_percent, 1),
            throughput,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectionsTally {
    pub(crate) connections: Vec<(IntegrationId, bool)>,
    pub(crate) connected: usize,
    pub(crate) total: usize,
}

impl ConnectionsTally {
    pub(crate) fn warn(&self) -> bool {
        self.connected < self.total
    }
}

pub struct HomeStats {
    live_viewers: Option<u64>,
    actions_count: Option<usize>,
    commands_count: Option<usize>,
    triggers_fired: Option<u64>,
    globals_count: Option<usize>,
    connections: Vec<(IntegrationId, bool)>,
    obs_health: Option<ObsHealth>,
    throughput: ThroughputWindow,
    recent_events: VecDeque<HomeEvent>,
    categories: EventCategories,
}

impl Default for HomeStats {
    fn default() -> Self {
        let connections = connection_roster()
            .into_iter()
            .map(|id| (id, false))
            .collect();

        Self {
            live_viewers: None,
            actions_count: None,
            commands_count: None,
            triggers_fired: None,
            globals_count: None,
            connections,
            obs_health: None,
            throughput: ThroughputWindow::default(),
            recent_events: VecDeque::with_capacity(RECENT_CAP),
            categories: EventCategories::default(),
        }
    }
}

impl HomeStats {
    pub fn set_obs_stats(&mut self, stats: Option<StreamHealthReading>, now: OffsetDateTime) {
        let samples = self.throughput.samples(now.unix_timestamp());
        self.obs_health = stats.map(|stats| ObsHealth::from_stats(stats, samples));
    }

    pub fn set_categories(&mut self, categories: EventCategories) {
        self.categories = categories;
    }

    pub fn record_event(&mut self, event: &Event) -> bool {
        self.throughput.record(event.timestamp.unix_timestamp());
        let feed_kind = FeedKind::of(event, self.categories.role_of(event));
        if matches!(feed_kind, Some(FeedKind::ActionDone(_))) {
            self.record_action_done();
        }
        let Some(home_event) = HomeEvent::from_event(event, feed_kind.as_ref()) else {
            return false;
        };
        if self.recent_events.len() >= RECENT_CAP {
            self.recent_events.pop_front();
        }
        self.recent_events.push_back(home_event);
        true
    }

    pub fn forget_platform(&mut self, platform: PlatformId) -> bool {
        let before = self.recent_events.len();
        self.recent_events
            .retain(|recent| !recent.data_origin.is_erased_with(platform));
        self.recent_events.len() != before
    }

    fn record_action_done(&mut self) {
        self.triggers_fired = Some(self.triggers_fired.unwrap_or(0) + 1);
    }

    pub(crate) fn set_stats(&mut self, stats: DashboardStats) -> bool {
        let next_actions = Some(stats.actions_count);
        let next_commands = Some(stats.commands_count);
        let next_fired = Some(stats.triggers_fired);
        let next_globals = Some(stats.globals_count);
        if self.actions_count == next_actions
            && self.commands_count == next_commands
            && self.triggers_fired == next_fired
            && self.globals_count == next_globals
        {
            return false;
        }
        self.actions_count = next_actions;
        self.commands_count = next_commands;
        self.triggers_fired = next_fired;
        self.globals_count = next_globals;
        true
    }

    pub fn set_live_viewers(&mut self, count: LiveViewerCount) -> bool {
        let next = match count {
            LiveViewerCount::Reporting(n) => Some(n),
            LiveViewerCount::Empty => None,
        };
        if self.live_viewers == next {
            return false;
        }
        self.live_viewers = next;
        true
    }

    pub(crate) fn viewers_display(&self) -> String {
        self.live_viewers
            .map_or_else(|| NO_DATA.to_owned(), |n| fmt_number(n as f64, 0))
    }

    pub(crate) fn actions_display(&self) -> String {
        self.actions_count
            .map_or_else(|| NO_DATA.to_owned(), |n| n.to_string())
    }

    pub(crate) fn commands_display(&self) -> String {
        self.commands_count
            .map_or_else(|| NO_DATA.to_owned(), |n| n.to_string())
    }

    pub(crate) fn triggers_fired_display(&self) -> String {
        self.triggers_fired
            .map_or_else(|| NO_DATA.to_owned(), |n| fmt_number(n as f64, 0))
    }

    pub(crate) fn globals_display(&self) -> String {
        self.globals_count
            .map_or_else(|| NO_DATA.to_owned(), |n| n.to_string())
    }

    pub(crate) fn enabled_connections(
        &self,
        is_enabled: impl Fn(&IntegrationId) -> bool,
    ) -> ConnectionsTally {
        let connections: Vec<(IntegrationId, bool)> = self
            .connections
            .iter()
            .filter(|(integ, _)| is_enabled(integ))
            .cloned()
            .collect();
        ConnectionsTally {
            connected: connections.iter().filter(|(_, ok)| *ok).count(),
            total: connections.len(),
            connections,
        }
    }

    pub(crate) fn is_connected(&self, integration: &IntegrationId) -> bool {
        self.connections
            .iter()
            .any(|(integ, connected)| integ == integration && *connected)
    }

    pub fn set_connections(&mut self, connections: &[(IntegrationId, bool)]) -> bool {
        if self.connections == connections {
            return false;
        }
        self.connections = connections.to_vec();
        true
    }

    pub(crate) fn obs_health_snapshot(&self) -> Option<ObsHealth> {
        self.obs_health.clone()
    }

    pub(crate) fn recent(&self, limit: usize) -> Vec<HomeEvent> {
        self.recent_events
            .iter()
            .rev()
            .take(limit)
            .cloned()
            .collect()
    }
}
