use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::unban_request as unban_request_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), unban_target_identity)
            .message_text(|event| payload_read::text(event, unban_request_fields::REASON_TEXT))
            .event_specific(
                DeclaredVariable {
                    name: "unban.request_id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::text(event, unban_request_fields::REQUEST_ID))
                },
            )
            .legacy(
                "unban.target.login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy("unban.reason_text", CanonicalVariable::MessageText),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_UNBAN_REQUEST_CREATED,
    category: TriggerCategory::Moderation,
    label: "Unban request created",
    summary: "Fires when a banned viewer submits an unban request",
    search_text: "twitch unban request created submitted appeal moderation",
    icon: "shield-question",
    kind: event_kinds::CHANNEL_UNBAN_REQUEST_CREATE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn unban_target_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(unban_request_fields::USER),
        unban_request_fields::USER_ID,
        unban_request_fields::USER_LOGIN,
        unban_request_fields::USER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_request_with_reason() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "id": "req-7",
                    "user": { "login": "banned_viewer" },
                    "reason_text": "please unban me",
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("unban.request_id", text("req-7")),
                    ("unban.target.login", text("banned_viewer")),
                    ("unban.reason_text", text("please unban me")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
