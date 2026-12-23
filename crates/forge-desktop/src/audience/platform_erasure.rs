use forge_events::{Event, EventSource, PlatformDataErased, TypedEvent};
use forge_types::PlatformId;

pub(crate) fn erased_platform(event: &Event) -> Option<PlatformId> {
    if event.source != EventSource::Core {
        return None;
    }
    PlatformDataErased::from_event(event).map(|erased| erased.platform_id)
}
