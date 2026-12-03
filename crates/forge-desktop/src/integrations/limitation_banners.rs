use forge_components::{
    ActivePresentation, DateShape, Spacing, fmt_display, spacing, tr, warning_banner,
};
use forge_host::integrations::BuiltinRegistry;
use forge_platform_core::{BuiltinStatus, RevisionWait};
use forge_types::PlatformId;
use gpui::{Context, Task, Window, div, prelude::*};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use time::OffsetDateTime;

use crate::app::window_presence::PresenceGate;
use crate::shared::user_text::user_text_string;

const MINUTES_PER_HOUR: u64 = 60;
const MINUTE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Limitation {
    pub(crate) integration: String,
    pub(crate) reason: String,
    pub(crate) ends_at: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResetClock {
    In { hours: u64, minutes: u64 },
    Resetting,
}

pub(crate) fn declared_limitation(status: &dyn BuiltinStatus) -> Option<Limitation> {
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

pub(crate) fn reset_clock(ends_at: SystemTime, now: SystemTime) -> ResetClock {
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

pub(crate) fn next_clock_change(ends_at: SystemTime, now: SystemTime) -> Option<Duration> {
    let left = time_left(ends_at, now)?;
    let into_minute = left.as_nanos() % MINUTE.as_nanos();
    if into_minute == 0 {
        return Some(MINUTE);
    }
    Some(u64::try_from(into_minute).map_or(MINUTE, Duration::from_nanos))
}

pub(crate) fn limitation_title(limitation: &Limitation) -> String {
    tr!(
        "integration_limitation_title",
        integration = limitation.integration.clone(),
        reason = limitation.reason.clone()
    )
}

pub(crate) fn limitation_detail(limitation: &Limitation, now: SystemTime) -> String {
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

pub(crate) struct LimitationBanners {
    sources: LimitationSources,
    shown: Vec<Limitation>,
    observed_at: SystemTime,
    _status_watches: Vec<Task<()>>,
    _registry_watch: Option<Task<()>>,
    _clock: Option<Task<()>>,
}

impl LimitationBanners {
    pub(crate) fn of_status(status: Arc<dyn BuiltinStatus>, cx: &mut Context<Self>) -> Self {
        Self::watching(LimitationSources::Status(status), cx)
    }

    pub(crate) fn of_chat_platforms(registry: BuiltinRegistry, cx: &mut Context<Self>) -> Self {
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

    pub(crate) fn set_status(&mut self, status: Arc<dyn BuiltinStatus>, cx: &mut Context<Self>) {
        self.sources = LimitationSources::Status(status);
        self.rewatch(cx);
        self.refresh_at(SystemTime::now(), cx);
    }

    pub(crate) fn is_empty(&self) -> bool {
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

    pub(crate) fn refresh_at(&mut self, now: SystemTime, cx: &mut Context<Self>) {
        self.shown = self
            .sources
            .statuses()
            .iter()
            .filter_map(|status| declared_limitation(status.as_ref()))
            .collect();
        self.tick_at(now, cx);
    }

    pub(crate) fn tick_at(&mut self, now: SystemTime, cx: &mut Context<Self>) {
        self.observed_at = now;
        self.sync_clock(cx);
        cx.notify();
    }

    pub(crate) fn next_tick(&self) -> Option<Duration> {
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

    use forge_platform_core::{
        BuiltinStatus, CapabilityFlags, CollectionRevisionSignal, CollectionRevisions,
        ConnectionState, CredentialState, HeaderAction,
    };
    use forge_storage::Language;
    use forge_types::{IntegrationId, PlatformId, UserText, VerbatimText};
    use gpui::{AppContext as _, TestAppContext};

    use super::{
        Limitation, LimitationBanners, ResetClock, declared_limitation, next_clock_change,
        reset_clock,
    };
    use crate::app::i18n::install_language;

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

    #[test]
    fn a_limitation_is_declared_only_when_limited_with_a_known_end() {
        install_language(Language::En);
        for (limited, ends_at) in [(false, Some(reset_at())), (true, None), (false, None)] {
            let status = Limiting::new(limited, Some(QUOTA_LABEL), ends_at);

            assert_eq!(declared_limitation(&status), None, "{limited} {ends_at:?}");
        }
    }

    #[test]
    fn a_declared_limitation_names_the_integration_its_reason_and_its_end() {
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
    fn a_limitation_without_a_label_falls_back_to_the_generic_reason() {
        install_language(Language::En);
        let status = Limiting::new(true, None, Some(reset_at()));

        let reason = declared_limitation(&status).map(|limitation| limitation.reason);

        assert_eq!(reason.as_deref(), Some("Limited"));
    }

    #[test]
    fn the_reset_clock_rounds_the_time_left_up_to_whole_minutes() {
        let secs = Duration::from_secs;
        let tick = Duration::from_micros(1);
        for (left, hours, minutes) in [
            (tick, 0, 1),
            (secs(60), 0, 1),
            (secs(60) + tick, 0, 2),
            (secs(3_599), 1, 0),
            (secs(3_600), 1, 0),
            (secs(3_600) + tick, 1, 1),
            (secs(9_000), 2, 30),
        ] {
            assert_eq!(
                reset_clock(reset_at(), reset_at() - left),
                ResetClock::In { hours, minutes },
                "{left:?}"
            );
        }
    }

    #[test]
    fn the_reset_clock_reads_resetting_from_the_end_onwards() {
        for now in [reset_at(), reset_at() + Duration::from_secs(1)] {
            assert_eq!(reset_clock(reset_at(), now), ResetClock::Resetting);
        }
    }

    #[test]
    fn the_next_clock_change_lands_exactly_where_the_shown_minute_turns() {
        let tick = Duration::from_micros(1);
        for left in [
            tick,
            Duration::from_secs(1),
            Duration::from_secs(60),
            Duration::from_secs(90),
            Duration::from_millis(3_600_500),
        ] {
            let now = reset_at() - left;
            let wait = next_clock_change(reset_at(), now).expect("time is left");

            assert_eq!(
                reset_clock(reset_at(), now + wait - tick),
                reset_clock(reset_at(), now),
                "{left:?}"
            );
            assert_ne!(
                reset_clock(reset_at(), now + wait),
                reset_clock(reset_at(), now),
                "{left:?}"
            );
        }
    }

    #[test]
    fn no_clock_change_is_due_once_the_limitation_has_ended() {
        assert_eq!(next_clock_change(reset_at(), reset_at()), None);
    }

    #[gpui::test]
    fn the_banner_appears_and_goes_as_the_status_revision_reports_the_limitation(
        cx: &mut TestAppContext,
    ) {
        install_language(Language::En);
        let status = Arc::new(Limiting::new(false, Some(QUOTA_LABEL), None));
        let watched: Arc<dyn BuiltinStatus> = status.clone();
        let banners = cx.new(|cx| LimitationBanners::of_status(watched, cx));
        let shown =
            |cx: &mut TestAppContext| banners.read_with(cx, |banners, _| !banners.is_empty());
        let before = shown(cx);

        status.declare(Some(SystemTime::now() + Duration::from_secs(3_600)));
        cx.run_until_parked();
        let while_limited = shown(cx);
        status.declare(None);
        cx.run_until_parked();

        assert_eq!((before, while_limited, shown(cx)), (false, true, false));
    }
}
