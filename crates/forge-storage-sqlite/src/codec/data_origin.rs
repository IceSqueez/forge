use forge_events::EventSource;
use forge_types::PlatformId;

pub(crate) const LOCAL_ORIGIN: &str = "local";
pub(crate) const UNATTRIBUTED_ORIGIN: &str = "unattributed";

pub(crate) fn event_origin(source: EventSource) -> &'static str {
    source
        .to_platform_id()
        .map_or(UNATTRIBUTED_ORIGIN, PlatformId::as_str)
}

pub(crate) fn origin_through_trigger_event(trigger_event_id: Option<&str>) -> &'static str {
    match trigger_event_id {
        Some(_) => UNATTRIBUTED_ORIGIN,
        None => LOCAL_ORIGIN,
    }
}
