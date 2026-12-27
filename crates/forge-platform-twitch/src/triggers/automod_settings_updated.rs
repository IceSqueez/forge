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
            .actor(
                twitch_actor(ActorRole::Principal),
                settings_moderator_identity,
            )
            .actor(
                twitch_actor(ActorRole::Moderator),
                settings_moderator_identity,
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.overall_level".to_owned(),
                    kind: VariantKind::Int,
                    synthesis: Some(SynthesisHint::BoundedInt { min: 0, max: 4 }),
                },
                |event| Variant::Int(payload_read::number(event, automod_fields::OVERALL_LEVEL)),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::AUTOMOD_SETTINGS_UPDATED,
    category: TriggerCategory::Moderation,
    label: "AutoMod settings updated",
    summary: "Fires when a moderator changes the channel AutoMod filter settings",
    search_text: "twitch automod settings filter level moderator updated changed",
    icon: "shield",
    kind: event_kinds::AUTOMOD_SETTINGS_UPDATE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn settings_moderator_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(automod_fields::MODERATOR),
        automod_fields::MODERATOR_ID,
        automod_fields::MODERATOR_LOGIN,
        automod_fields::MODERATOR_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_moderator_with_typed_overall_level() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "moderator": { "id": "mod-42", "login": "mod_login", "display_name": "ModLogin" },
                    "overall_level": 3,
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("moderator_login", text("mod_login")),
                    ("moderator_id", text("mod-42")),
                    ("automod.overall_level", Variant::Int(3)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
