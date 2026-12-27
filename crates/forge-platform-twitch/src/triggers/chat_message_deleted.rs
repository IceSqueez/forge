use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, TriggerCategory, TriggerVariables,
};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::chat_mod as chat_mod_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), deleted_author_identity)
            .chat_message_id(|event| payload_read::text(event, chat_mod_fields::MESSAGE_ID))
            .legacy(
                "chat.target_user.login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "chat.target_user.id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHAT_MESSAGE_DELETED,
    category: TriggerCategory::Chat,
    label: "Chat Message Deleted",
    summary: "Fires when a chat message is deleted by a moderator or bot",
    search_text: "twitch chat delete message removed moderation",
    icon: "trash",
    kind: event_kinds::CHANNEL_CHAT_MESSAGE_DELETE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn deleted_author_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(chat_mod_fields::TARGET_USER),
        chat_mod_fields::TARGET_USER_ID,
        chat_mod_fields::TARGET_USER_LOGIN,
        chat_mod_fields::TARGET_USER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_message_id_with_target_user() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "message_id": "msg-abc-123",
                    "target_user": { "id": "9001", "login": "spammer_user", "display_name": "SpammerUser" }
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("message_id", text("msg-abc-123")),
                    ("chat.message_id", text("msg-abc-123")),
                    ("chat.target_user.login", text("spammer_user")),
                    ("chat.target_user.id", text("9001")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
