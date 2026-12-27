use super::spec::TwitchTriggerSpec;
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, TriggerConfig, UserText, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::user as user_fields;

fn condition_display(_: &TriggerConfig) -> UserText {
    messages::CONDITION_ANY_PROFILE_CHANGE.into()
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), updated_user_identity)
            .event_specific(
                DeclaredVariable {
                    name: "user.description".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        user_fields::USER,
                        user_fields::USER_DESCRIPTION,
                    ))
                },
            )
            .legacy(
                "user.id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            )
            .legacy(
                "user.login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "user.display_name",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::USER_UPDATE,
    category: TriggerCategory::Users,
    label: "User profile updated",
    summary: "Fires when the authenticated user changes their profile description or display name",
    search_text: "twitch user update profile description display name account changed",
    icon: "user-pen",
    kind: event_kinds::USER_UPDATE,
    variables,
    condition_display,
    ..TwitchTriggerSpec::BASE
};

fn updated_user_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(user_fields::USER),
        user_fields::USER_ID,
        user_fields::USER_LOGIN,
        user_fields::USER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_every_user_field() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "user": {
                        "id": "1337",
                        "login": "thestreamer",
                        "display_name": "TheStreamer",
                        "description": "now playing forge",
                    },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user.id", text("1337")),
                    ("user.login", text("thestreamer")),
                    ("user.display_name", text("TheStreamer")),
                    ("user.description", text("now playing forge")),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[test]
        fn omits_email() {
            let secret_email = "streamer@example.com";
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "user": {
                        "id": "1337",
                        "login": "thestreamer",
                        "email": secret_email,
                        "email_verified": true,
                    },
                }),
            );

            let leaked: Vec<String> = stack
                .snapshot()
                .into_iter()
                .filter(|(name, value)| name.contains("email") || *value == text(secret_email))
                .map(|(name, _)| name)
                .collect();
            assert_eq!(leaked, Vec::<String>::new());
        }
    }
}
