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
