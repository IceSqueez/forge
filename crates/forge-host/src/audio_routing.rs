mod overlay_removal;
mod receiver;
mod remote_audio;
mod routed_sink;
mod router;
mod routes;

pub use overlay_removal::{OverlayRemoval, remove_overlay};
pub use receiver::{assign_receiver, current_receiver};
pub(crate) use routed_sink::RoutedSink;
pub(crate) use router::AudioRouterParts;
pub use router::{AppliedRoutes, AudioRouter};
pub use routes::{
    AudioDestination, AudioDomain, AudioRoutes, CLIPS_ROUTE, RouteFallback, RoutePlan,
    SPEECH_ROUTE, load_audio_routes, plan_route, resolve_destination, set_destination, set_route,
};
