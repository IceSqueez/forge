use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use forge_audio::{
    AudioRoute, AudioSink, FanOutSink, RemoteAudioDestination, RemoteLegFactory,
    TargetedSinkFactory,
};
use forge_soundboard::ClipRoute;
use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::Portable;
use forge_storage::settings::core_settings::AUDIO_OVERLAY_ID;
use forge_storage::{
    OptionalText, OverlayId, OverlayRepo, Setting, SettingsRepo, StorageError, read_setting,
    write_setting,
};

pub const SPEECH_ROUTE: Setting<OptionalText> =
    Setting::new("audio.speech_route", OptionalText, Portable, Verbatim);

pub const CLIPS_ROUTE: Setting<OptionalText> =
    Setting::new("audio.clips_route", OptionalText, Portable, Verbatim);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioDomain {
    Speech,
    Clips,
}

impl AudioDomain {
    fn declaration(self) -> &'static Setting<OptionalText> {
        match self {
            Self::Speech => &SPEECH_ROUTE,
            Self::Clips => &CLIPS_ROUTE,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Speech => "speech",
            Self::Clips => "clips",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioRoutes {
    pub speech: AudioRoute,
    pub clips: AudioRoute,
    pub destination: Option<OverlayId>,
}

pub async fn load_audio_routes(repo: &dyn SettingsRepo) -> AudioRoutes {
    AudioRoutes {
        speech: stored_route(repo, AudioDomain::Speech).await,
        clips: stored_route(repo, AudioDomain::Clips).await,
        destination: stored_destination(repo).await,
    }
}

pub async fn set_route(
    repo: &dyn SettingsRepo,
    domain: AudioDomain,
    route: AudioRoute,
) -> Result<(), StorageError> {
    write_setting(repo, domain.declaration(), &Some(route.as_str().to_owned())).await
}

pub async fn set_destination(
    repo: &dyn SettingsRepo,
    destination: Option<&OverlayId>,
) -> Result<(), StorageError> {
    let id = destination
        .map(OverlayId::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    write_setting(repo, &AUDIO_OVERLAY_ID, &id).await
}

async fn stored_route(repo: &dyn SettingsRepo, domain: AudioDomain) -> AudioRoute {
    let setting = domain.declaration();
    let key = setting.name();
    let raw = match read_setting(repo, setting).await {
        Ok(Some(raw)) => raw,
        Ok(None) => return AudioRoute::default(),
        Err(e) => {
            tracing::warn!(key, error = %e, "could not read the stored audio route");
            return AudioRoute::default();
        }
    };
    AudioRoute::from_str(&raw).unwrap_or_else(|e| {
        tracing::warn!(key, error = %e, "ignoring an unknown stored audio route");
        AudioRoute::default()
    })
}

async fn stored_destination(repo: &dyn SettingsRepo) -> Option<OverlayId> {
    match read_setting(repo, &AUDIO_OVERLAY_ID).await {
        Ok(raw) => raw
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .map(OverlayId::new),
        Err(e) => {
            tracing::warn!(error = %e, "could not read the chosen audio overlay identity");
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioDestination {
    Unset,
    ServerOff,
    Unreadable,
    NotFound,
    Ready(OverlayId),
}

impl AudioDestination {
    pub(crate) fn ready(&self) -> Option<&OverlayId> {
        match self {
            Self::Ready(id) => Some(id),
            _ => None,
        }
    }
}

pub async fn resolve_destination(
    repo: &dyn OverlayRepo,
    server_available: bool,
    destination: Option<&OverlayId>,
) -> AudioDestination {
    let Some(id) = destination else {
        return AudioDestination::Unset;
    };
    if !server_available {
        return AudioDestination::ServerOff;
    }
    match repo.get(id).await {
        Ok(Some(_)) => AudioDestination::Ready(id.clone()),
        Ok(None) => AudioDestination::NotFound,
        Err(e) => {
            tracing::warn!(error = %e, "could not look up the chosen audio overlay");
            AudioDestination::Unreadable
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteFallback {
    NoDestinationChosen,
    ServerUnavailable,
    DestinationUnreadable,
    DestinationNotFound,
}

impl fmt::Display for RouteFallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoDestinationChosen => "no audio overlay is chosen",
            Self::ServerUnavailable => "the server that carries overlay audio is not running",
            Self::DestinationUnreadable => "the chosen audio overlay could not be looked up",
            Self::DestinationNotFound => "the chosen audio overlay no longer exists",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutePlan {
    pub route: AudioRoute,
    pub destination: Option<OverlayId>,
    pub fallback: Option<RouteFallback>,
}

pub fn plan_route(requested: AudioRoute, destination: &AudioDestination) -> RoutePlan {
    if !requested.plays_overlay() {
        return RoutePlan {
            route: requested,
            destination: None,
            fallback: None,
        };
    }
    match destination {
        AudioDestination::Ready(id) => RoutePlan {
            route: requested,
            destination: Some(id.clone()),
            fallback: None,
        },
        AudioDestination::Unset => fall_back(RouteFallback::NoDestinationChosen),
        AudioDestination::ServerOff => fall_back(RouteFallback::ServerUnavailable),
        AudioDestination::Unreadable => fall_back(RouteFallback::DestinationUnreadable),
        AudioDestination::NotFound => fall_back(RouteFallback::DestinationNotFound),
    }
}

fn fall_back(fallback: RouteFallback) -> RoutePlan {
    RoutePlan {
        route: AudioRoute::Local,
        destination: None,
        fallback: Some(fallback),
    }
}

pub(crate) fn compose_sink(
    plan: &RoutePlan,
    local: Arc<dyn AudioSink>,
    overlay: Option<Arc<dyn AudioSink>>,
) -> Arc<dyn AudioSink> {
    match overlay.filter(|_| plan.destination.is_some()) {
        Some(overlay) if plan.route.plays_local() => {
            Arc::new(FanOutSink::new(vec![local, overlay]))
        }
        Some(overlay) => overlay,
        None => local,
    }
}

pub(crate) struct RoutesInstall {
    pub(crate) speech_sink: Arc<dyn AudioSink>,
    pub(crate) clip_route: ClipRoute,
}

pub(crate) fn compose_routes(
    speech_plan: &RoutePlan,
    clips_plan: &RoutePlan,
    destination: &AudioDestination,
    speech_local: Arc<dyn AudioSink>,
    overlay_sink: impl FnOnce(&OverlayId) -> Option<Arc<dyn AudioSink>>,
) -> RoutesInstall {
    let overlay_sink = destination
        .ready()
        .filter(|_| speech_plan.route.plays_overlay() || clips_plan.route.plays_overlay())
        .and_then(overlay_sink);

    RoutesInstall {
        speech_sink: compose_sink(speech_plan, speech_local, overlay_sink.clone()),
        clip_route: ClipRoute::new(clips_plan.route, overlay_sink),
    }
}

pub(crate) fn show_speech_legs(
    speech_plan: &RoutePlan,
    remote: Arc<dyn RemoteAudioDestination>,
    local: Arc<dyn AudioSink>,
) -> Arc<dyn TargetedSinkFactory> {
    let local = speech_plan.route.plays_local().then_some(local);
    Arc::new(RemoteLegFactory::new(remote, local))
}

pub(crate) fn report_plan(domain: AudioDomain, plan: &RoutePlan) {
    match plan.fallback {
        Some(fallback) => tracing::warn!(
            domain = domain.as_str(),
            reason = %fallback,
            "audio route falls back to local playback until the routing changes"
        ),
        None => tracing::info!(
            domain = domain.as_str(),
            route = plan.route.as_str(),
            "audio route applied"
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use forge_overlay::kinds::alert::KIND_ID as ALERT_OVERLAY_KIND;
    use forge_overlay::kinds::blank::KIND_ID as BLANK_OVERLAY_KIND;
    use forge_storage::MockOverlayRepo;
    use forge_storage::test_support::MemorySettings;

    use super::*;
    use crate::test_support::{RecordingSink, overlay_named, test_backend, tone};

    const CHOSEN: &str = "stage-audio";

    #[derive(Clone, Copy, Debug)]
    enum Lookup {
        ABlankOverlay,
        AnotherLook,
        Nothing,
        AFailure,
    }

    fn overlays(lookup: Lookup) -> Arc<dyn OverlayRepo> {
        let mut repo = MockOverlayRepo::new();
        repo.expect_get().returning(move |id| match lookup {
            Lookup::ABlankOverlay => Ok(Some(overlay_named(id.as_str(), BLANK_OVERLAY_KIND))),
            Lookup::AnotherLook => Ok(Some(overlay_named(id.as_str(), ALERT_OVERLAY_KIND))),
            Lookup::Nothing => Ok(None),
            Lookup::AFailure => Err(StorageError::Connection {
                reason: "the database went away".to_owned(),
            }),
        });
        Arc::new(repo)
    }

    fn unreadable_settings() -> MemorySettings {
        let repo = MemorySettings::new();
        repo.fail_reads(true);
        repo
    }

    fn plan_with(route: AudioRoute, destination: Option<&str>) -> RoutePlan {
        RoutePlan {
            route,
            destination: destination.map(OverlayId::new),
            fallback: None,
        }
    }

    fn overlay_plan(route: AudioRoute) -> RoutePlan {
        plan_with(route, route.plays_overlay().then_some(CHOSEN))
    }

    #[derive(Default)]
    struct DeliveredTo(std::sync::Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl RemoteAudioDestination for DeliveredTo {
        async fn deliver(
            &self,
            destination: &forge_audio::RemoteDestinationId,
            _: forge_audio::RemoteClip,
        ) -> Result<forge_audio::RemoteDelivery, forge_audio::AudioError> {
            self.0.lock().unwrap().push(destination.to_string());
            Ok(forge_audio::RemoteDelivery {
                clip_id: forge_types::RemoteClipId::new("clip-1"),
                live_players: 1,
            })
        }

        async fn control(
            &self,
            _: &forge_audio::RemoteDestinationId,
            _: &forge_types::RemoteClipId,
            _: forge_audio::RemoteCommand,
        ) -> Result<(), forge_audio::AudioError> {
            Ok(())
        }

        async fn verdict(
            &self,
            _: &forge_types::RemoteClipId,
        ) -> Result<forge_audio::RemoteVerdict, forge_audio::AudioError> {
            Ok(forge_audio::RemoteVerdict::Played)
        }
    }

    mod load_audio_routes {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn defaults_to_local_when_settings_absent() {
            let (backend, _writes) = test_backend();

            assert_eq!(
                load_audio_routes(backend.settings_repo().as_ref()).await,
                AudioRoutes {
                    speech: AudioRoute::Local,
                    clips: AudioRoute::Local,
                    destination: None,
                }
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::whitespace("   ")]
        #[case::remote("remote")]
        #[case::obs("obs")]
        #[case::two_words("local overlay")]
        #[tokio::test]
        async fn falls_back_to_local_when_route_unparsable(#[case] stored: &str) {
            let (backend, _writes) = test_backend();
            backend.seed_raw(&SPEECH_ROUTE, stored);

            assert_eq!(
                load_audio_routes(backend.settings_repo().as_ref())
                    .await
                    .speech,
                AudioRoute::Local
            );
        }

        #[tokio::test]
        async fn returns_defaults_when_settings_unreadable() {
            assert_eq!(
                load_audio_routes(&unreadable_settings()).await,
                AudioRoutes::default()
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        #[case::tab_newline("\t\n")]
        #[tokio::test]
        async fn reads_blank_destination_as_none(#[case] blank: &str) {
            let (backend, _writes) = test_backend();
            backend.seed_raw(&AUDIO_OVERLAY_ID, blank);

            assert_eq!(
                load_audio_routes(backend.settings_repo().as_ref())
                    .await
                    .destination,
                None
            );
        }
    }

    mod set_route {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::local(AudioRoute::Local)]
        #[case::overlay(AudioRoute::Overlay)]
        #[case::both(AudioRoute::Both)]
        #[tokio::test]
        async fn round_trips_speech_route(#[case] route: AudioRoute) {
            let (backend, _writes) = test_backend();
            set_route(backend.settings_repo().as_ref(), AudioDomain::Speech, route)
                .await
                .expect("the route is stored");

            assert_eq!(
                load_audio_routes(backend.settings_repo().as_ref())
                    .await
                    .speech,
                route
            );
        }

        #[rstest]
        #[case::local(AudioRoute::Local)]
        #[case::overlay(AudioRoute::Overlay)]
        #[case::both(AudioRoute::Both)]
        #[tokio::test]
        async fn round_trips_clips_route(#[case] route: AudioRoute) {
            let (backend, _writes) = test_backend();
            set_route(backend.settings_repo().as_ref(), AudioDomain::Clips, route)
                .await
                .expect("the route is stored");

            assert_eq!(
                load_audio_routes(backend.settings_repo().as_ref())
                    .await
                    .clips,
                route
            );
        }
    }

    mod set_destination {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::none(None)]
        #[case::empty(Some(""))]
        #[case::spaces(Some("   "))]
        #[tokio::test]
        async fn removes_key_when_cleared(#[case] cleared: Option<&str>) {
            let (backend, _writes) = test_backend();
            set_destination(
                backend.settings_repo().as_ref(),
                Some(&OverlayId::new(CHOSEN)),
            )
            .await
            .expect("the destination is written");

            set_destination(
                backend.settings_repo().as_ref(),
                cleared.map(OverlayId::new).as_ref(),
            )
            .await
            .expect("the destination is cleared");

            assert_eq!(backend.row(AUDIO_OVERLAY_ID.name()), None);
        }

        #[tokio::test]
        async fn second_choice_replaces_first() {
            let (backend, _writes) = test_backend();
            for receiver in ["sub-alert", CHOSEN] {
                set_destination(
                    backend.settings_repo().as_ref(),
                    Some(&OverlayId::new(receiver)),
                )
                .await
                .expect("the receiver is chosen");
            }

            assert_eq!(
                load_audio_routes(backend.settings_repo().as_ref())
                    .await
                    .destination,
                Some(OverlayId::new(CHOSEN))
            );
        }

        #[tokio::test]
        async fn trims_padding() {
            let (backend, _writes) = test_backend();
            set_destination(
                backend.settings_repo().as_ref(),
                Some(&OverlayId::new("  stage-audio  ")),
            )
            .await
            .expect("the destination is written");

            assert_eq!(
                load_audio_routes(backend.settings_repo().as_ref())
                    .await
                    .destination,
                Some(OverlayId::new(CHOSEN))
            );
        }
    }

    mod resolve_destination {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::unset_server_on(true, false, Lookup::ABlankOverlay, AudioDestination::Unset)]
        #[case::unset_server_off(false, false, Lookup::ABlankOverlay, AudioDestination::Unset)]
        #[case::server_off(false, true, Lookup::ABlankOverlay, AudioDestination::ServerOff)]
        #[case::lookup_failure(true, true, Lookup::AFailure, AudioDestination::Unreadable)]
        #[case::not_found(true, true, Lookup::Nothing, AudioDestination::NotFound)]
        #[case::ready_other_kind(
            true,
            true,
            Lookup::AnotherLook,
            AudioDestination::Ready(OverlayId::new(CHOSEN))
        )]
        #[case::ready_blank_kind(
            true,
            true,
            Lookup::ABlankOverlay,
            AudioDestination::Ready(OverlayId::new(CHOSEN))
        )]
        #[tokio::test]
        async fn returns_verdict(
            #[case] server_available: bool,
            #[case] chosen: bool,
            #[case] lookup: Lookup,
            #[case] expected: AudioDestination,
        ) {
            let destination = chosen.then(|| OverlayId::new(CHOSEN));
            let repo = overlays(lookup);

            assert_eq!(
                resolve_destination(repo.as_ref(), server_available, destination.as_ref()).await,
                expected
            );
        }
    }

    mod plan_route {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::overlay(AudioRoute::Overlay)]
        #[case::both(AudioRoute::Both)]
        fn keeps_ready_destination(#[case] requested: AudioRoute) {
            let ready = OverlayId::new(CHOSEN);

            assert_eq!(
                plan_route(requested, &AudioDestination::Ready(ready.clone())),
                RoutePlan {
                    route: requested,
                    destination: Some(ready),
                    fallback: None,
                }
            );
        }

        #[rstest]
        #[case::overlay_unset(
            AudioRoute::Overlay,
            AudioDestination::Unset,
            RouteFallback::NoDestinationChosen
        )]
        #[case::overlay_server_off(
            AudioRoute::Overlay,
            AudioDestination::ServerOff,
            RouteFallback::ServerUnavailable
        )]
        #[case::overlay_unreadable(
            AudioRoute::Overlay,
            AudioDestination::Unreadable,
            RouteFallback::DestinationUnreadable
        )]
        #[case::overlay_not_found(
            AudioRoute::Overlay,
            AudioDestination::NotFound,
            RouteFallback::DestinationNotFound
        )]
        #[case::both_unset(
            AudioRoute::Both,
            AudioDestination::Unset,
            RouteFallback::NoDestinationChosen
        )]
        #[case::both_server_off(
            AudioRoute::Both,
            AudioDestination::ServerOff,
            RouteFallback::ServerUnavailable
        )]
        #[case::both_unreadable(
            AudioRoute::Both,
            AudioDestination::Unreadable,
            RouteFallback::DestinationUnreadable
        )]
        #[case::both_not_found(
            AudioRoute::Both,
            AudioDestination::NotFound,
            RouteFallback::DestinationNotFound
        )]
        fn falls_back_to_local(
            #[case] requested: AudioRoute,
            #[case] state: AudioDestination,
            #[case] fallback: RouteFallback,
        ) {
            assert_eq!(
                plan_route(requested, &state),
                RoutePlan {
                    route: AudioRoute::Local,
                    destination: None,
                    fallback: Some(fallback),
                }
            );
        }

        #[rstest]
        #[case::ready(AudioDestination::Ready(OverlayId::new(CHOSEN)))]
        #[case::unset(AudioDestination::Unset)]
        #[case::server_off(AudioDestination::ServerOff)]
        #[case::unreadable(AudioDestination::Unreadable)]
        #[case::not_found(AudioDestination::NotFound)]
        fn local_route_ignores_destination(#[case] state: AudioDestination) {
            assert_eq!(
                plan_route(AudioRoute::Local, &state),
                RoutePlan {
                    route: AudioRoute::Local,
                    destination: None,
                    fallback: None,
                }
            );
        }
    }

    mod compose_sink {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::local(AudioRoute::Local, None, true, (1, 0))]
        #[case::overlay(AudioRoute::Overlay, Some(CHOSEN), true, (0, 1))]
        #[case::both(AudioRoute::Both, Some(CHOSEN), true, (1, 1))]
        #[case::overlay_not_offered(AudioRoute::Overlay, Some(CHOSEN), false, (1, 0))]
        #[case::overlay_without_destination(AudioRoute::Overlay, None, true, (1, 0))]
        #[case::both_without_destination(AudioRoute::Both, None, true, (1, 0))]
        #[tokio::test]
        async fn plays_named_legs(
            #[case] route: AudioRoute,
            #[case] destination: Option<&str>,
            #[case] offered_overlay: bool,
            #[case] plays: (usize, usize),
        ) {
            let local = RecordingSink::new();
            let overlay = RecordingSink::new();
            let sink = compose_sink(
                &plan_with(route, destination),
                Arc::clone(&local) as Arc<dyn AudioSink>,
                offered_overlay.then(|| Arc::clone(&overlay) as Arc<dyn AudioSink>),
            );

            sink.play(tone()).await.expect("the composed sink plays");

            assert_eq!((local.calls(), overlay.calls()), plays);
        }

        #[test]
        fn returns_local_leg_unwrapped() {
            let local = Arc::new(RecordingSink::default()) as Arc<dyn AudioSink>;
            let overlay = Arc::new(RecordingSink::default()) as Arc<dyn AudioSink>;

            let sink = compose_sink(
                &plan_with(AudioRoute::Local, None),
                Arc::clone(&local),
                Some(overlay),
            );

            assert!(Arc::ptr_eq(&sink, &local));
        }

        #[test]
        fn returns_overlay_leg_unwrapped() {
            let local = Arc::new(RecordingSink::default()) as Arc<dyn AudioSink>;
            let overlay = Arc::new(RecordingSink::default()) as Arc<dyn AudioSink>;

            let sink = compose_sink(
                &plan_with(AudioRoute::Overlay, Some(CHOSEN)),
                local,
                Some(Arc::clone(&overlay)),
            );

            assert!(Arc::ptr_eq(&sink, &overlay));
        }
    }

    mod compose_routes {
        use rstest::rstest;

        use super::*;

        fn ready() -> AudioDestination {
            AudioDestination::Ready(OverlayId::new(CHOSEN))
        }

        #[rstest]
        #[case::both_local(AudioRoute::Local, AudioRoute::Local, ready(), 0)]
        #[case::speech_overlay(AudioRoute::Overlay, AudioRoute::Local, ready(), 1)]
        #[case::clips_overlay(AudioRoute::Local, AudioRoute::Overlay, ready(), 1)]
        #[case::both_overlay(AudioRoute::Overlay, AudioRoute::Overlay, ready(), 1)]
        #[case::both_both(AudioRoute::Both, AudioRoute::Both, ready(), 1)]
        #[case::unset(AudioRoute::Overlay, AudioRoute::Overlay, AudioDestination::Unset, 0)]
        #[case::server_off(
            AudioRoute::Overlay,
            AudioRoute::Overlay,
            AudioDestination::ServerOff,
            0
        )]
        #[case::unreadable(AudioRoute::Both, AudioRoute::Both, AudioDestination::Unreadable, 0)]
        #[case::not_found(AudioRoute::Both, AudioRoute::Both, AudioDestination::NotFound, 0)]
        fn builds_overlay_sink_at_most_once(
            #[case] speech: AudioRoute,
            #[case] clips: AudioRoute,
            #[case] destination: AudioDestination,
            #[case] expected: usize,
        ) {
            let built = Cell::new(0_usize);

            let _install = compose_routes(
                &overlay_plan(speech),
                &overlay_plan(clips),
                &destination,
                RecordingSink::new() as Arc<dyn AudioSink>,
                |_| {
                    built.set(built.get() + 1);
                    Some(RecordingSink::new() as Arc<dyn AudioSink>)
                },
            );

            assert_eq!(built.get(), expected);
        }

        #[rstest]
        #[case::speech_local(AudioRoute::Local, AudioRoute::Overlay, false)]
        #[case::speech_overlay(AudioRoute::Overlay, AudioRoute::Local, true)]
        #[case::both_overlay(AudioRoute::Overlay, AudioRoute::Overlay, true)]
        fn speech_sink_follows_speech_route(
            #[case] speech: AudioRoute,
            #[case] clips: AudioRoute,
            #[case] takes_overlay: bool,
        ) {
            let local = Arc::new(RecordingSink::default()) as Arc<dyn AudioSink>;
            let overlay = Arc::new(RecordingSink::default()) as Arc<dyn AudioSink>;

            let install = compose_routes(
                &overlay_plan(speech),
                &overlay_plan(clips),
                &ready(),
                Arc::clone(&local),
                |_| Some(Arc::clone(&overlay)),
            );

            assert_eq!(Arc::ptr_eq(&install.speech_sink, &overlay), takes_overlay);
        }

        #[test]
        fn clip_route_shares_overlay_sink() {
            let overlay = Arc::new(RecordingSink::default()) as Arc<dyn AudioSink>;
            let install = compose_routes(
                &overlay_plan(AudioRoute::Overlay),
                &overlay_plan(AudioRoute::Overlay),
                &ready(),
                RecordingSink::new() as Arc<dyn AudioSink>,
                |_| Some(Arc::clone(&overlay)),
            );
            let held_by_both = Arc::strong_count(&overlay);

            drop(install.clip_route);

            assert_eq!(Arc::strong_count(&overlay), held_by_both - 1);
        }
    }

    mod show_speech_legs {
        use rstest::rstest;

        use super::*;

        const SHOWING: &str = "stage-alert";

        async fn play_show_speech(route: AudioRoute) -> (usize, Vec<String>) {
            let local = RecordingSink::new();
            let remote = Arc::new(DeliveredTo::default());
            let legs = show_speech_legs(
                &plan_with(route, Some(CHOSEN)),
                Arc::clone(&remote) as Arc<dyn RemoteAudioDestination>,
                Arc::clone(&local) as Arc<dyn AudioSink>,
            );

            legs.sink_for(&forge_audio::PlaybackTarget {
                destination: forge_audio::RemoteDestinationId::new(SHOWING),
                correlation: forge_audio::PlaybackCorrelation::new("show-1"),
            })
            .start(tone())
            .await
            .expect("the show legs start")
            .await
            .expect("the show legs finish");

            let delivered = remote.0.lock().unwrap().clone();
            (local.calls(), delivered)
        }

        #[rstest]
        #[case::local(AudioRoute::Local, 1)]
        #[case::overlay(AudioRoute::Overlay, 0)]
        #[case::both(AudioRoute::Both, 1)]
        #[tokio::test]
        async fn local_leg_plays_per_route(#[case] route: AudioRoute, #[case] local_plays: usize) {
            assert_eq!(play_show_speech(route).await.0, local_plays);
        }

        #[rstest]
        #[case::local(AudioRoute::Local)]
        #[case::overlay(AudioRoute::Overlay)]
        #[case::both(AudioRoute::Both)]
        #[tokio::test]
        async fn delivers_to_showing_overlay(#[case] route: AudioRoute) {
            assert_eq!(play_show_speech(route).await.1, vec![SHOWING.to_owned()]);
        }
    }
}
