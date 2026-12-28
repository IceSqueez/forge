use forge_events::{Event, EventSource, PlatformDataErased, TypedEvent};
use forge_types::PlatformId;

pub fn erased_platform(event: &Event) -> Option<PlatformId> {
    if event.source != EventSource::Core {
        return None;
    }
    PlatformDataErased::from_event(event).map(|erased| erased.platform_id)
}

#[cfg(test)]
mod tests {
    mod erased_platform {
        use serde_json::json;

        use crate::platform_erasure::*;

        fn erased_by(source: EventSource) -> Event {
            PlatformDataErased {
                platform_id: PlatformId::Kick,
            }
            .into_event(source, None)
        }

        #[test]
        fn named_by_core_announcement() {
            assert_eq!(
                erased_platform(&erased_by(EventSource::Core)),
                Some(PlatformId::Kick)
            );
        }

        #[test]
        fn ignored_from_non_core_source() {
            assert_eq!(erased_platform(&erased_by(EventSource::Twitch)), None);
        }

        #[test]
        fn ignored_when_payload_is_unreadable() {
            let event = Event::new(
                EventSource::Core,
                PlatformDataErased::KIND,
                json!({ "platform_id": "myspace" }),
            );

            assert_eq!(erased_platform(&event), None);
        }
    }
}
