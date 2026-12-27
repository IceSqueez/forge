use std::sync::Arc;

use forge_events::{Delivery, Event};
use forge_net::TaskOwner;
use forge_overlay::RowRemoval;
use forge_types::ChatModerationPayload;

use crate::overlay_service::OverlayServiceHandle;
use forge_bus::EventBus;

const CHAT_OVERLAYS: &str = "chat_overlays";

pub fn spawn_chat_removal_feed(
    bus: &Arc<EventBus>,
    overlays: OverlayServiceHandle,
    tasks: &TaskOwner,
) {
    let mut subscription = bus.subscribe_observer(CHAT_OVERLAYS);
    tasks.spawn_until_stopped(async move {
        loop {
            match subscription.next().await {
                Delivery::Event(event) => {
                    if let Some(removal) = removal_of(&event) {
                        overlays.remove_chat_rows(&removal).await;
                    }
                }
                Delivery::Skipped(missed) => {
                    tracing::warn!(missed, "chat overlay removals fell behind the bus");
                }
                Delivery::Closed => break,
            }
        }
    });
}

pub fn removal_of(event: &Event) -> Option<RowRemoval> {
    let platform = event.source.to_platform_id()?;
    let value = event.payload.get(ChatModerationPayload::KEY)?;
    let payload: ChatModerationPayload = serde_json::from_value(value.clone()).ok()?;
    RowRemoval::from_moderation(platform, &payload.action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::EventSource;
    use forge_overlay::RowRemovalScope;
    use forge_types::{ChatModerationAction, PlatformId, UserRemoval};
    use rstest::rstest;

    fn moderation_event(source: EventSource, action: ChatModerationAction) -> Event {
        let mut payload = serde_json::json!({});
        ChatModerationPayload { action }.attach(&mut payload);
        Event::new(source, "moderation", payload)
    }

    fn user_removed(removal: UserRemoval) -> ChatModerationAction {
        ChatModerationAction::RemoveUser {
            user_id: Some("u-1".to_owned()),
            user_name: "viewer".to_owned(),
            removal,
        }
    }

    mod removal_of {
        use super::*;

        #[rstest]
        #[case::twitch(EventSource::Twitch, PlatformId::Twitch)]
        #[case::youtube(EventSource::YouTube, PlatformId::YouTube)]
        #[case::kick(EventSource::Kick, PlatformId::Kick)]
        fn deleted_message_removes_row_on_source_platform(
            #[case] source: EventSource,
            #[case] platform: PlatformId,
        ) {
            let event = moderation_event(
                source,
                ChatModerationAction::DeleteMessage {
                    message_id: "m-1".to_owned(),
                },
            );

            assert_eq!(
                removal_of(&event),
                Some(RowRemoval {
                    platform,
                    scope: RowRemovalScope::Message {
                        message_id: "m-1".to_owned()
                    },
                })
            );
        }

        #[rstest]
        #[case::timeout(user_removed(UserRemoval::Timeout))]
        #[case::ban(user_removed(UserRemoval::Ban))]
        fn removed_user_removes_rows_of_that_user(#[case] action: ChatModerationAction) {
            assert_eq!(
                removal_of(&moderation_event(EventSource::Twitch, action)),
                Some(RowRemoval {
                    platform: PlatformId::Twitch,
                    scope: RowRemovalScope::User {
                        user_id: "u-1".to_owned(),
                    },
                })
            );
        }

        #[test]
        fn cleared_chat_removes_every_row_of_platform() {
            assert_eq!(
                removal_of(&moderation_event(
                    EventSource::Twitch,
                    ChatModerationAction::ClearChat
                )),
                Some(RowRemoval {
                    platform: PlatformId::Twitch,
                    scope: RowRemovalScope::Platform,
                })
            );
        }

        #[rstest]
        #[case::core_source(moderation_event(EventSource::Core, ChatModerationAction::ClearChat))]
        #[case::no_moderation_envelope(Event::new(
            EventSource::Twitch,
            "chat.message",
            serde_json::json!({})
        ))]
        fn returns_none(#[case] event: Event) {
            assert_eq!(removal_of(&event), None);
        }
    }
}
