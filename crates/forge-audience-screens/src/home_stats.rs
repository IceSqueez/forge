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

#[cfg(test)]
mod tests {
    use forge_events::TypedEvent;
    use rstest::rstest;

    use super::*;

    fn stats_with(connections: Vec<(IntegrationId, bool)>) -> HomeStats {
        HomeStats {
            connections,
            ..HomeStats::default()
        }
    }

    fn twitch_obs(twitch: bool, obs: bool) -> Vec<(IntegrationId, bool)> {
        vec![
            (PlatformId::Twitch.integration_id(), twitch),
            (IntegrationId::from_static("obs"), obs),
        ]
    }

    const NOW: i64 = 1_000;
    const WINDOW: usize = THROUGHPUT_WINDOW_SECS as usize;

    fn window_of(seconds: &[i64]) -> ThroughputWindow {
        let mut window = ThroughputWindow::default();
        for second in seconds {
            window.record(*second);
        }
        window
    }

    fn live(dropped_frames: u64, total_frames: u64) -> StreamHealthReading {
        StreamHealthReading {
            stream_active: true,
            stream_duration: None,
            bitrate_kbps: None,
            dropped_frames,
            total_frames,
            fps: 0.0,
            cpu_percent: 0.0,
        }
    }

    fn notable(name: &str) -> Event {
        Event::new(EventSource::Twitch, name, serde_json::json!({}))
    }

    fn names(stats: &HomeStats, limit: usize) -> Vec<String> {
        stats
            .recent(limit)
            .into_iter()
            .map(|event| event.name.to_string())
            .collect()
    }

    fn dashboard(actions_count: usize) -> DashboardStats {
        DashboardStats {
            actions_count,
            commands_count: 2,
            triggers_fired: 3,
            globals_count: 4,
        }
    }

    fn action_done() -> forge_events::ActionDone {
        forge_events::ActionDone {
            action_id: forge_types::ActionId::new(),
            action_name: "Shoutout".to_owned(),
            outcome: forge_events::RunOutcome::Success,
            total_ms: 12,
            manual_test: false,
            reason: None,
            reason_text: None,
        }
    }

    fn action_started() -> Event {
        forge_events::ActionStarted {
            action_id: forge_types::ActionId::new(),
            action_name: "Shoutout".to_owned(),
            sub_action_count: 1,
        }
        .into_event(EventSource::Core, None)
    }

    fn sub_action_run() -> Event {
        forge_events::SubActionRun {
            step_index: 0,
            kind: "chat.send".to_owned(),
        }
        .into_event(EventSource::Core, None)
    }

    fn script_started() -> Event {
        forge_events::ScriptStarted {
            script_id: None,
            script_name: Some("greet".to_owned()),
            is_inline: true,
        }
        .into_event(EventSource::Rhai, None)
    }

    fn timer_tick() -> Event {
        forge_events::TimerTick {
            instance_id: forge_types::TriggerInstanceId::new(),
            interval_minutes: 5,
            message_count: 0,
        }
        .into_event(EventSource::Timer, None)
    }

    fn past_cap() -> HomeStats {
        let mut stats = HomeStats::default();
        for i in 0..=RECENT_CAP {
            stats.record_event(&notable(&format!("event-{i}")));
        }
        stats
    }

    mod connections {
        use super::*;

        #[test]
        fn tally_counts_only_enabled_integrations() {
            let stats = stats_with(vec![
                (PlatformId::Twitch.integration_id(), true),
                (PlatformId::Kick.integration_id(), false),
                (IntegrationId::from_static("obs"), true),
                (IntegrationId::from_static("vtube"), false),
            ]);

            let tally =
                stats.enabled_connections(|integ| *integ != IntegrationId::from_static("obs"));

            assert_eq!(
                tally,
                ConnectionsTally {
                    connections: vec![
                        (PlatformId::Twitch.integration_id(), true),
                        (PlatformId::Kick.integration_id(), false),
                        (IntegrationId::from_static("vtube"), false),
                    ],
                    connected: 1,
                    total: 3,
                }
            );
        }

        #[rstest]
        #[case::same_slice(vec![], twitch_obs(false, false), false)]
        #[case::differing_slice(vec![], twitch_obs(false, true), true)]
        #[case::repeated_slice(vec![twitch_obs(false, true)], twitch_obs(false, true), false)]
        fn set_reports_change_only_when_slice_differs(
            #[case] earlier: Vec<Vec<(IntegrationId, bool)>>,
            #[case] next: Vec<(IntegrationId, bool)>,
            #[case] changed: bool,
        ) {
            let mut stats = stats_with(twitch_obs(false, false));
            for slice in earlier {
                stats.set_connections(&slice);
            }

            assert_eq!(stats.set_connections(&next), changed);
        }

        #[test]
        fn tally_reflects_set_connections() {
            let mut stats = stats_with(vec![
                (PlatformId::Twitch.integration_id(), false),
                (IntegrationId::from_static("obs"), false),
            ]);

            stats.set_connections(&[
                (PlatformId::Twitch.integration_id(), true),
                (IntegrationId::from_static("obs"), false),
            ]);

            let tally = stats.enabled_connections(|_| true);
            assert_eq!((tally.connected, tally.total), (1, 2));
        }

        #[rstest]
        #[case::one_down(twitch_obs(true, false), true)]
        #[case::all_connected(twitch_obs(true, true), false)]
        #[case::nothing_enabled(Vec::new(), false)]
        fn tally_warns_only_while_enabled_integration_is_down(
            #[case] connections: Vec<(IntegrationId, bool)>,
            #[case] warn: bool,
        ) {
            let tally = stats_with(connections).enabled_connections(|_| true);

            assert_eq!(tally.warn(), warn);
        }
    }

    mod throughput {
        use super::*;

        #[test]
        fn out_of_order_events_land_in_their_second() {
            let window = window_of(&[NOW - 2, NOW, NOW - 1, NOW - 1, NOW - 2, NOW - 2]);

            assert_eq!(window.samples(NOW)[WINDOW - 3..], [3.0, 2.0, 1.0]);
        }

        #[test]
        fn keeps_second_fifty_nine_behind_newest() {
            let window = window_of(&[NOW - 59, NOW]);

            assert_eq!(window.seconds.front().copied(), Some((NOW - 59, 1)));
        }

        #[test]
        fn prunes_second_sixty_behind_newest() {
            let window = window_of(&[NOW - 60, NOW]);

            assert_eq!(window.seconds.front().copied(), Some((NOW, 1)));
        }

        #[test]
        fn drops_event_arriving_sixty_behind_newest() {
            let window = window_of(&[NOW, NOW - 60]);

            assert_eq!(window.seconds.len(), 1);
        }

        #[test]
        fn samples_span_sixty_seconds_ending_at_now() {
            let samples = window_of(&[NOW - 59, NOW]).samples(NOW);

            assert_eq!(
                (
                    samples.len(),
                    samples[0],
                    samples[WINDOW - 1],
                    samples.iter().sum::<f32>()
                ),
                (WINDOW, 1.0, 1.0, 2.0)
            );
        }

        #[rstest]
        #[case::too_old(&[NOW - 60, NOW - 1])]
        #[case::ahead_of_now(&[NOW, NOW + 1])]
        fn samples_leave_out_seconds_outside_window(#[case] seconds: &[i64]) {
            let samples = window_of(seconds).samples(NOW);

            assert_eq!(samples.iter().sum::<f32>(), 1.0);
        }

        #[test]
        fn empty_window_yields_sixty_zero_samples() {
            assert_eq!(ThroughputWindow::default().samples(NOW), vec![0.0; WINDOW]);
        }
    }

    mod obs_health {
        use super::*;

        #[test]
        fn live_stream_reports_every_reading_with_units() {
            crate::test_support::install_language(forge_storage::Language::En);
            let stats = StreamHealthReading {
                stream_active: true,
                stream_duration: Some(std::time::Duration::from_secs(3_725)),
                bitrate_kbps: Some(600),
                dropped_frames: 5,
                total_frames: 1_000,
                fps: 59.94,
                cpu_percent: 12.5,
            };

            let mut health = ObsHealth::from_stats(stats, vec![1.0]);
            health.live_for = health
                .live_for
                .map(|live_for| live_for.replace(crate::test_support::FORMAT_ISOLATES, ""));

            assert_eq!(
                health,
                ObsHealth {
                    live_for: Some("LIVE 1h 2m".to_owned()),
                    bitrate: "600".to_owned(),
                    bitrate_known: true,
                    dropped: "5".to_owned(),
                    dropped_pct: Some("0.50%".to_owned()),
                    dropped_ok: true,
                    fps: "59.9".to_owned(),
                    cpu: "12.5".to_owned(),
                    throughput: vec![1.0],
                }
            );
        }

        #[test]
        fn offline_stream_shows_only_app_readings() {
            crate::test_support::install_language(forge_storage::Language::En);
            let stats = StreamHealthReading {
                stream_active: false,
                stream_duration: None,
                bitrate_kbps: None,
                dropped_frames: 90,
                total_frames: 100,
                fps: 30.0,
                cpu_percent: 2.0,
            };

            assert_eq!(
                ObsHealth::from_stats(stats, Vec::new()),
                ObsHealth {
                    live_for: None,
                    bitrate: "-".to_owned(),
                    bitrate_known: false,
                    dropped: "-".to_owned(),
                    dropped_pct: None,
                    dropped_ok: true,
                    fps: "30.0".to_owned(),
                    cpu: "2.0".to_owned(),
                    throughput: Vec::new(),
                }
            );
        }

        #[rstest]
        #[case::below_one_percent(99, true)]
        #[case::at_one_percent(100, false)]
        #[case::above_one_percent(101, false)]
        fn dropped_share_stops_being_healthy_at_one_percent(
            #[case] dropped: u64,
            #[case] healthy: bool,
        ) {
            crate::test_support::install_language(forge_storage::Language::En);

            let health = ObsHealth::from_stats(live(dropped, 10_000), Vec::new());

            assert_eq!(health.dropped_ok, healthy);
        }

        #[test]
        fn no_frames_yet_has_no_dropped_share() {
            crate::test_support::install_language(forge_storage::Language::En);

            let health = ObsHealth::from_stats(live(0, 0), Vec::new());

            assert_eq!((health.dropped_pct, health.dropped_ok), (None, true));
        }

        #[test]
        fn lost_stats_clear_card() {
            crate::test_support::install_language(forge_storage::Language::En);
            let mut stats = HomeStats::default();
            let now = OffsetDateTime::UNIX_EPOCH;
            stats.set_obs_stats(Some(live(0, 0)), now);
            assert!(stats.obs_health.is_some());

            stats.set_obs_stats(None, now);

            assert_eq!(stats.obs_health, None);
        }

        #[test]
        fn card_carries_recent_throughput() {
            crate::test_support::install_language(forge_storage::Language::En);
            let mut stats = HomeStats::default();
            let now = OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(NOW);
            stats.throughput.record(NOW);

            stats.set_obs_stats(Some(live(0, 0)), now);

            let throughput = stats.obs_health.map(|health| health.throughput);
            assert_eq!(
                throughput.and_then(|samples| samples.last().copied()),
                Some(1.0)
            );
        }
    }

    mod recent {
        use super::*;

        #[rstest]
        #[case::action_started(action_started(), false)]
        #[case::sub_action_run(sub_action_run(), false)]
        #[case::script_started(script_started(), false)]
        #[case::global_set(
            Event::new(EventSource::Core, forge_events::GlobalSet::KIND, serde_json::json!({})),
            false
        )]
        #[case::action_done(action_done().into_event(EventSource::Core, None), true)]
        #[case::timer_tick(timer_tick(), true)]
        #[case::notable(notable("shown"), true)]
        fn record_event_feeds_only_run_results(#[case] event: Event, #[case] recorded: bool) {
            let mut stats = HomeStats::default();

            assert_eq!(stats.record_event(&event), recorded);
        }

        #[test]
        fn only_readable_action_done_counts_fired_trigger() {
            let mut stats = HomeStats::default();
            stats.set_stats(dashboard(1));

            stats.record_event(&action_done().into_event(EventSource::Core, None));
            stats.record_event(&Event::new(
                EventSource::Core,
                forge_events::ActionDone::KIND,
                serde_json::json!({}),
            ));

            assert_eq!(stats.triggers_fired, Some(4));
        }

        #[test]
        fn lists_newest_first() {
            assert_eq!(names(&past_cap(), 1), [format!("event-{RECENT_CAP}")]);
        }

        #[test]
        fn event_past_cap_evicts_oldest() {
            let feed = names(&past_cap(), RECENT_CAP + 1);

            assert_eq!(
                (feed.len(), feed.last().cloned()),
                (RECENT_CAP, Some("event-1".to_owned()))
            );
        }

        #[test]
        fn forget_platform_drops_its_erased_events() {
            let mut stats = HomeStats::default();
            stats.record_event(&notable("twitch"));
            stats.record_event(&Event::new(
                EventSource::Core,
                "local",
                serde_json::json!({}),
            ));

            let changed = stats.forget_platform(PlatformId::Twitch);

            assert_eq!(
                (changed, names(&stats, RECENT_CAP)),
                (true, vec!["local".to_owned()])
            );
        }

        #[test]
        fn forget_platform_without_its_events_is_no_change() {
            let mut stats = HomeStats::default();
            stats.record_event(&Event::new(
                EventSource::Core,
                "local",
                serde_json::json!({}),
            ));

            assert!(!stats.forget_platform(PlatformId::Twitch));
        }
    }

    mod change_report {
        use super::*;

        #[rstest]
        #[case::first_reading(vec![], 1, true)]
        #[case::same_reading(vec![1], 1, false)]
        #[case::new_reading(vec![1], 2, true)]
        fn set_stats_only_when_value_differs(
            #[case] earlier: Vec<usize>,
            #[case] actions: usize,
            #[case] changed: bool,
        ) {
            let mut stats = HomeStats::default();
            for count in earlier {
                stats.set_stats(dashboard(count));
            }

            assert_eq!(stats.set_stats(dashboard(actions)), changed);
        }

        #[rstest]
        #[case::still_unknown(vec![], LiveViewerCount::Empty, false)]
        #[case::first_count(vec![], LiveViewerCount::Reporting(5), true)]
        #[case::same_count(vec![LiveViewerCount::Reporting(5)], LiveViewerCount::Reporting(5), false)]
        #[case::new_count(vec![LiveViewerCount::Reporting(5)], LiveViewerCount::Reporting(6), true)]
        #[case::reporting_ended(vec![LiveViewerCount::Reporting(6)], LiveViewerCount::Empty, true)]
        fn set_live_viewers_only_when_count_differs(
            #[case] earlier: Vec<LiveViewerCount>,
            #[case] count: LiveViewerCount,
            #[case] changed: bool,
        ) {
            let mut stats = HomeStats::default();
            for previous in earlier {
                stats.set_live_viewers(previous);
            }

            assert_eq!(stats.set_live_viewers(count), changed);
        }
    }
}
