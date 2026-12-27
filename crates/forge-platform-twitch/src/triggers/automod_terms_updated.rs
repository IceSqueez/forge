use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::automod as automod_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), terms_moderator_identity)
            .actor(twitch_actor(ActorRole::Moderator), terms_moderator_identity)
            .event_specific(
                DeclaredVariable {
                    name: "automod.action".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| Variant::String(payload_read::text(event, automod_fields::ACTION)),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::AUTOMOD_TERMS_UPDATED,
    category: TriggerCategory::Moderation,
    label: "AutoMod terms updated",
    summary: "Fires when a moderator adds or removes permitted or blocked AutoMod terms",
    search_text: "twitch automod terms blocked permitted moderator added removed updated",
    icon: "shield",
    kind: event_kinds::AUTOMOD_TERMS_UPDATE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn terms_moderator_identity(event: &Event) -> ActorIdentity {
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
        fn publishes_top_level_action_with_moderator() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "moderator": { "id": "mod-7", "login": "mod_login", "display_name": "ModLogin" },
                    "action": "add_blocked",
                    "terms": ["badword"],
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("moderator_login", text("mod_login")),
                    ("automod.action", text("add_blocked")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
