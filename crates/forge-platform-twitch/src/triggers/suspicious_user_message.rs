use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::suspicious as suspicious_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), suspicious_user_identity)
            .message_text(|event| payload_read::text(event, suspicious_fields::MESSAGE_TEXT))
            .event_specific(
                DeclaredVariable {
                    name: "low_trust_status".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::text(
                        event,
                        suspicious_fields::LOW_TRUST_STATUS,
                    ))
                },
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_SUSPICIOUS_USER_MESSAGE,
    category: TriggerCategory::Moderation,
    label: "Suspicious user message",
    summary: "Fires when a user flagged as suspicious sends a message in the channel",
    search_text: "twitch suspicious user low trust message moderation ban",
    icon: "alert-triangle",
    kind: event_kinds::CHANNEL_SUSPICIOUS_USER_MESSAGE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn suspicious_user_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(suspicious_fields::USER),
        suspicious_fields::USER_ID,
        suspicious_fields::USER_LOGIN,
        suspicious_fields::USER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_user_trust_status_with_message() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "user": { "id": "321", "login": "shady_one", "display_name": "ShadyOne" },
                    "low_trust_status": "active_monitoring",
                    "message_text": "is this a scam link",
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_login", text("shady_one")),
                    ("user_id", text("321")),
                    ("low_trust_status", text("active_monitoring")),
                    ("message_text", text("is this a scam link")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
