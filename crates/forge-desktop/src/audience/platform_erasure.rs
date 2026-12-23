use forge_events::{Event, EventSource, PlatformDataErased, TypedEvent};
use forge_types::PlatformId;

pub(crate) fn erased_platform(event: &Event) -> Option<PlatformId> {
    if event.source != EventSource::Core {
        return None;
    }
    PlatformDataErased::from_event(event).map(|erased| erased.platform_id)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_core_announcement_names_an_erased_platform() {
        let erased = |source| {
            PlatformDataErased {
                platform_id: PlatformId::Kick,
            }
            .into_event(source, None)
        };
        for (label, event, expected) in [
            ("core", erased(EventSource::Core), Some(PlatformId::Kick)),
            ("twitch", erased(EventSource::Twitch), None),
            ("rhai", erased(EventSource::Rhai), None),
            ("http", erased(EventSource::Http), None),
            ("server", erased(EventSource::Server), None),
            (
                "unreadable payload",
                Event::new(
                    EventSource::Core,
                    PlatformDataErased::KIND,
                    json!({ "platform_id": "myspace" }),
                ),
                None,
            ),
        ] {
            assert_eq!(erased_platform(&event), expected, "{label}");
        }
    }
}
