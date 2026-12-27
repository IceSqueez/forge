use forge_components::{
    ActivePresentation, DateShape, Spacing, fmt_display, spacing, tr, warning_banner,
};
use forge_host::BuiltinRegistry;
use forge_platform_core::{BuiltinStatus, RevisionWait};
use forge_types::PlatformId;
use gpui::{Context, Task, Window, div, prelude::*};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use time::OffsetDateTime;

use forge_ui_base::PresenceGate;
use forge_ui_base::user_text_string;

const MINUTES_PER_HOUR: u64 = 60;
const MINUTE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Limitation {
    integration: String,
    reason: String,
    ends_at: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResetClock {
    In { hours: u64, minutes: u64 },
    Resetting,
}

fn declared_limitation(status: &dyn BuiltinStatus) -> Option<Limitation> {
    let flags = status.capability_flags();
    if !flags.limited {
        return None;
    }
    let ends_at = status.limitation_ends_at()?;
    let reason = flags
        .label
        .as_ref()
        .map_or_else(|| tr!("widget_header_capability_limited"), user_text_string);
    Some(Limitation {
        integration: status.display_name().to_owned(),
        reason,
        ends_at,
    })
}

fn time_left(ends_at: SystemTime, now: SystemTime) -> Option<Duration> {
    ends_at
        .duration_since(now)
        .ok()
        .filter(|left| !left.is_zero())
}

fn reset_clock(ends_at: SystemTime, now: SystemTime) -> ResetClock {
    let Some(left) = time_left(ends_at, now) else {
        return ResetClock::Resetting;
    };
    let minutes_left =
        u64::try_from(left.as_nanos().div_ceil(MINUTE.as_nanos())).unwrap_or(u64::MAX);
    ResetClock::In {
        hours: minutes_left / MINUTES_PER_HOUR,
        minutes: minutes_left % MINUTES_PER_HOUR,
    }
}

fn next_clock_change(ends_at: SystemTime, now: SystemTime) -> Option<Duration> {
    let left = time_left(ends_at, now)?;
    let into_minute = left.as_nanos() % MINUTE.as_nanos();
    if into_minute == 0 {
        return Some(MINUTE);
    }
    Some(u64::try_from(into_minute).map_or(MINUTE, Duration::from_nanos))
}

fn limitation_title(limitation: &Limitation) -> String {
    tr!(
        "integration_limitation_title",
        integration = limitation.integration.clone(),
        reason = limitation.reason.clone()
    )
}

fn limitation_detail(limitation: &Limitation, now: SystemTime) -> String {
    match reset_clock(limitation.ends_at, now) {
        ResetClock::In { hours, minutes } => tr!(
            "integration_limitation_resets_in",
            time = format!("{hours:02}:{minutes:02}"),
            at = fmt_display(DateShape::Time, OffsetDateTime::from(limitation.ends_at))
        ),
        ResetClock::Resetting => tr!(
            "integration_limitation_resetting",
            integration = limitation.integration.clone()
        ),
    }
}

enum LimitationSources {
    Status(Arc<dyn BuiltinStatus>),
    ChatPlatforms(BuiltinRegistry),
}

impl LimitationSources {
    fn statuses(&self) -> Vec<Arc<dyn BuiltinStatus>> {
        match self {
            Self::Status(status) => vec![Arc::clone(status)],
            Self::ChatPlatforms(registry) => PlatformId::ALL
                .iter()
                .filter_map(|platform| registry.get(&platform.integration_id()))
                .map(|object| object.status)
                .collect(),
        }
    }
}

pub struct LimitationBanners {
    sources: LimitationSources,
    shown: Vec<Limitation>,
    observed_at: SystemTime,
    _status_watches: Vec<Task<()>>,
    _registry_watch: Option<Task<()>>,
    _clock: Option<Task<()>>,
}

impl LimitationBanners {
    pub fn of_status(status: Arc<dyn BuiltinStatus>, cx: &mut Context<Self>) -> Self {
        Self::watching(LimitationSources::Status(status), cx)
    }

    pub fn of_chat_platforms(registry: BuiltinRegistry, cx: &mut Context<Self>) -> Self {
        let registry_watch = Self::watch_registry(&registry, cx);
        let mut this = Self::watching(LimitationSources::ChatPlatforms(registry), cx);
        this._registry_watch = Some(registry_watch);
        this
    }

    fn watching(sources: LimitationSources, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            sources,
            shown: Vec::new(),
            observed_at: SystemTime::now(),
            _status_watches: Vec::new(),
            _registry_watch: None,
            _clock: None,
        };
        this.rewatch(cx);
        this.refresh_at(SystemTime::now(), cx);
        this
    }

    pub fn set_status(&mut self, status: Arc<dyn BuiltinStatus>, cx: &mut Context<Self>) {
        self.sources = LimitationSources::Status(status);
        self.rewatch(cx);
        self.refresh_at(SystemTime::now(), cx);
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    fn watch_registry(registry: &BuiltinRegistry, cx: &mut Context<Self>) -> Task<()> {
        let mut changes = registry.changes();
        cx.spawn(async move |this, cx| {
            while changes.changed().await {
                let alive = this.update(cx, |this, cx| {
                    this.rewatch(cx);
                    this.refresh_at(SystemTime::now(), cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
    }

    fn rewatch(&mut self, cx: &mut Context<Self>) {
        self._status_watches = self
            .sources
            .statuses()
            .iter()
            .filter_map(|status| status.status_revisions())
            .map(|mut revisions| {
                cx.spawn(async move |this, cx| {
                    while revisions.changed().await == RevisionWait::Changed {
                        let alive =
                            this.update(cx, |this, cx| this.refresh_at(SystemTime::now(), cx));
                        if alive.is_err() {
                            break;
                        }
                    }
                })
            })
            .collect();
    }

    fn refresh_at(&mut self, now: SystemTime, cx: &mut Context<Self>) {
        self.shown = self
            .sources
            .statuses()
            .iter()
            .filter_map(|status| declared_limitation(status.as_ref()))
            .collect();
        self.tick_at(now, cx);
    }

    fn tick_at(&mut self, now: SystemTime, cx: &mut Context<Self>) {
        self.observed_at = now;
        self.sync_clock(cx);
        cx.notify();
    }

    fn next_tick(&self) -> Option<Duration> {
        self.shown
            .iter()
            .filter_map(|limitation| next_clock_change(limitation.ends_at, self.observed_at))
            .min()
    }

    fn sync_clock(&mut self, cx: &mut Context<Self>) {
        self._clock = self.next_tick().map(|delay| {
            let mut presence = PresenceGate::of(cx);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                presence.until_visible().await;
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the banners may close before the minute turns"
                )]
                let _ = this.update(cx, |this, cx| this.tick_at(SystemTime::now(), cx));
            })
        });
    }
}

impl Render for LimitationBanners {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        let now = self.observed_at;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .children(self.shown.iter().map(|limitation| {
                warning_banner(
                    limitation_title(limitation),
                    limitation_detail(limitation, now),
                    &palette,
                    density,
                    cx,
                )
            }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    use forge_events::ConnectionState;
    use forge_platform_core::{
        BuiltinStatus, CapabilityFlags, CollectionRevisionSignal, CollectionRevisions,
        CredentialState, HeaderAction,
    };
    use forge_storage::Language;
    use forge_types::{IntegrationId, PlatformId, UserText, VerbatimText};
    use gpui::{AppContext as _, TestAppContext};

    use super::{
        Limitation, LimitationBanners, ResetClock, declared_limitation, next_clock_change,
        reset_clock,
    };
    use crate::test_support::install_language;
    use rstest::rstest;

    const QUOTA_LABEL: &str = "Daily quota used up";

    struct Limiting {
        id: IntegrationId,
        limited: Mutex<bool>,
        label: Option<UserText>,
        ends_at: Mutex<Option<SystemTime>>,
        revisions: CollectionRevisionSignal,
    }

    impl Limiting {
        fn new(limited: bool, label: Option<&str>, ends_at: Option<SystemTime>) -> Self {
            Self {
                id: PlatformId::YouTube.integration_id(),
                limited: Mutex::new(limited),
                label: label.map(|text| VerbatimText::new(text).into()),
                ends_at: Mutex::new(ends_at),
                revisions: CollectionRevisionSignal::new(),
            }
        }

        fn declare(&self, ends_at: Option<SystemTime>) {
            *self.limited.lock().unwrap() = ends_at.is_some();
            *self.ends_at.lock().unwrap() = ends_at;
            self.revisions.bump();
        }
    }

    impl BuiltinStatus for Limiting {
        fn id(&self) -> &IntegrationId {
            &self.id
        }
        fn display_name(&self) -> &str {
            "YouTube"
        }
        fn version(&self) -> Option<String> {
            None
        }
        fn connection(&self) -> ConnectionState {
            ConnectionState::Connected
        }
        fn uptime(&self) -> Option<Duration> {
            None
        }
        fn endpoint(&self) -> Option<UserText> {
            None
        }
        fn capability_flags(&self) -> CapabilityFlags {
            CapabilityFlags {
                limited: *self.limited.lock().unwrap(),
                label: self.label.clone(),
            }
        }
        fn header_actions(&self) -> Vec<HeaderAction> {
            Vec::new()
        }
        fn limitation_ends_at(&self) -> Option<SystemTime> {
            *self.ends_at.lock().unwrap()
        }
        fn credential_state(&self) -> CredentialState {
            CredentialState::Valid
        }
        fn status_revisions(&self) -> Option<CollectionRevisions> {
            Some(self.revisions.subscribe())
        }
    }

    fn reset_at() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    }

    mod declared_limitation {
        use super::*;

        #[rstest]
        #[case::not_limited_with_end(false, Some(reset_at()))]
        #[case::limited_without_end(true, None)]
        #[case::neither(false, None)]
        fn is_none_without_limit_with_known_end(
            #[case] limited: bool,
            #[case] ends_at: Option<SystemTime>,
        ) {
            install_language(Language::En);
            let status = Limiting::new(limited, Some(QUOTA_LABEL), ends_at);

            assert_eq!(declared_limitation(&status), None);
        }

        #[test]
        fn names_integration_with_reason_with_end() {
            install_language(Language::En);
            let status = Limiting::new(true, Some(QUOTA_LABEL), Some(reset_at()));

            assert_eq!(
                declared_limitation(&status),
                Some(Limitation {
                    integration: "YouTube".to_owned(),
                    reason: QUOTA_LABEL.to_owned(),
                    ends_at: reset_at(),
                })
            );
        }

        #[test]
        fn falls_back_to_generic_reason_without_label() {
            install_language(Language::En);
            let status = Limiting::new(true, None, Some(reset_at()));

            let reason = declared_limitation(&status).map(|limitation| limitation.reason);

            assert_eq!(reason.as_deref(), Some("Limited"));
        }
    }

    const TICK: Duration = Duration::from_micros(1);

    mod reset_clock {
        use super::*;

        #[rstest]
        #[case::one_tick(TICK, 0, 1)]
        #[case::one_minute(Duration::from_secs(60), 0, 1)]
        #[case::minute_plus_tick(Duration::from_secs(60) + TICK, 0, 2)]
        #[case::hour_minus_second(Duration::from_secs(3_599), 1, 0)]
        #[case::one_hour(Duration::from_secs(3_600), 1, 0)]
        #[case::hour_plus_tick(Duration::from_secs(3_600) + TICK, 1, 1)]
        #[case::two_hours_thirty_minutes(Duration::from_secs(9_000), 2, 30)]
        fn rounds_time_left_up_to_whole_minutes(
            #[case] left: Duration,
            #[case] hours: u64,
            #[case] minutes: u64,
        ) {
            assert_eq!(
                reset_clock(reset_at(), reset_at() - left),
                ResetClock::In { hours, minutes }
            );
        }

        #[rstest]
        #[case::at_end(Duration::ZERO)]
        #[case::after_end(Duration::from_secs(1))]
        fn reads_resetting_from_end_onwards(#[case] past_end: Duration) {
            assert_eq!(
                reset_clock(reset_at(), reset_at() + past_end),
                ResetClock::Resetting
            );
        }
    }

    mod next_clock_change {
        use super::*;

        #[rstest]
        #[case::one_tick(TICK)]
        #[case::one_second(Duration::from_secs(1))]
        #[case::one_minute(Duration::from_secs(60))]
        #[case::ninety_seconds(Duration::from_secs(90))]
        #[case::hour_plus_half_second(Duration::from_millis(3_600_500))]
        fn lands_where_shown_minute_turns(#[case] left: Duration) {
            let now = reset_at() - left;
            let wait = next_clock_change(reset_at(), now).expect("time is left");

            assert_eq!(
                reset_clock(reset_at(), now + wait - TICK),
                reset_clock(reset_at(), now)
            );
            assert_ne!(
                reset_clock(reset_at(), now + wait),
                reset_clock(reset_at(), now)
            );
        }

        #[test]
        fn is_none_once_limitation_ended() {
            assert_eq!(next_clock_change(reset_at(), reset_at()), None);
        }
    }

    mod banner {
        use super::*;

        fn watch(cx: &mut TestAppContext) -> (Arc<Limiting>, gpui::Entity<LimitationBanners>) {
            install_language(Language::En);
            let status = Arc::new(Limiting::new(false, Some(QUOTA_LABEL), None));
            let watched: Arc<dyn BuiltinStatus> = status.clone();
            let banners = cx.new(|cx| LimitationBanners::of_status(watched, cx));
            (status, banners)
        }

        fn shown(cx: &mut TestAppContext, banners: &gpui::Entity<LimitationBanners>) -> bool {
            banners.read_with(cx, |banners, _| !banners.is_empty())
        }

        fn in_an_hour() -> Option<SystemTime> {
            Some(SystemTime::now() + Duration::from_secs(3_600))
        }

        #[gpui::test]
        fn is_hidden_before_limitation(cx: &mut TestAppContext) {
            let (_status, banners) = watch(cx);

            assert!(!shown(cx, &banners));
        }

        #[gpui::test]
        fn appears_when_status_reports_limitation(cx: &mut TestAppContext) {
            let (status, banners) = watch(cx);

            status.declare(in_an_hour());
            cx.run_until_parked();

            assert!(shown(cx, &banners));
        }

        #[gpui::test]
        fn disappears_when_limitation_ends(cx: &mut TestAppContext) {
            let (status, banners) = watch(cx);
            status.declare(in_an_hour());
            cx.run_until_parked();

            status.declare(None);
            cx.run_until_parked();

            assert!(!shown(cx, &banners));
        }
    }
}
