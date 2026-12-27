use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, SynthesisHint, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::automod as automod_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), held_author_identity)
            .message_text(|event| payload_read::text(event, automod_fields::MESSAGE_TEXT))
            .event_specific(
                DeclaredVariable {
                    name: "automod.message_id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        automod_fields::AUTOMOD,
                        automod_fields::MESSAGE_ID,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.category".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        automod_fields::AUTOMOD,
                        automod_fields::CATEGORY,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.level".to_owned(),
                    kind: VariantKind::Int,
                    synthesis: Some(SynthesisHint::BoundedInt { min: 0, max: 4 }),
                },
                |event| {
                    Variant::Int(payload_read::nested_number(
                        event,
                        automod_fields::AUTOMOD,
                        automod_fields::LEVEL,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.reason".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| Variant::String(payload_read::text(event, automod_fields::REASON)),
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.terms_found".to_owned(),
                    kind: VariantKind::Array,
                    synthesis: None,
                },
                |event| {
                    payload_read::nested_text_list(
                        event,
                        automod_fields::BLOCKED_TERM,
                        automod_fields::TERMS_FOUND,
                    )
                },
            )
            .event_specific_optional(
                DeclaredVariable {
                    name: "held_at".to_owned(),
                    kind: VariantKind::Datetime,
                    synthesis: None,
                },
                |event| {
                    payload_read::nested_timestamp(
                        event,
                        automod_fields::AUTOMOD,
                        automod_fields::HELD_AT,
                    )
                },
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::AUTOMOD_MESSAGE_HELD,
    category: TriggerCategory::Moderation,
    label: "AutoMod message held",
    summary: "Fires when AutoMod holds a chat message for moderator review",
    search_text: "twitch automod message held review moderation",
    icon: "shield",
    kind: event_kinds::AUTOMOD_MESSAGE_HOLD,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn held_author_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(automod_fields::USER),
        automod_fields::USER_ID,
        automod_fields::USER_LOGIN,
        automod_fields::USER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text, texts};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_message_id_with_typed_level() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "automod": { "message_id": "hold-abc-123", "category": "harassment", "level": 3 },
                    "user": { "id": "777", "login": "viewer_one", "display_name": "ViewerOne" },
                    "message_text": "borderline message",
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("automod.message_id", text("hold-abc-123")),
                    ("automod.level", Variant::Int(3)),
                    ("message_text", text("borderline message")),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[rstest]
        #[case::held(&SPEC)]
        #[case::updated(&crate::triggers::automod_message_updated::SPEC)]
        fn publishes_blocked_terms_found(#[case] descriptor: &dyn TriggerKindDescriptor) {
            let stack = stack_of(
                descriptor,
                serde_json::json!({
                    "automod": { "message_id": "hold-blocked" },
                    "reason": "blocked_term",
                    "blocked_term": { "terms_found": ["term-1", "term-2"] },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("automod.reason", text("blocked_term")),
                    ("automod.terms_found", texts(&["term-1", "term-2"])),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
