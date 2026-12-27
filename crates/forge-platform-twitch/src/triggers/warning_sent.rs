use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::warning as warning_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), warned_user_identity)
            .actor(
                twitch_actor(ActorRole::Moderator),
                warning_moderator_identity,
            )
            .event_specific(
                DeclaredVariable {
                    name: "warning.reason".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| Variant::String(payload_read::text(event, warning_fields::REASON)),
            )
            .event_specific(
                DeclaredVariable {
                    name: "warning.chat_rules_cited".to_owned(),
                    kind: VariantKind::Array,
                    synthesis: None,
                },
                |event| payload_read::text_list(event, warning_fields::CHAT_RULES_CITED),
            )
            .legacy(
                "warning.target.login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "warning.target.id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            )
            .legacy(
                "warning.target.display_name",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
            )
            .legacy(
                "warning.moderator.id",
                CanonicalVariable::actor(ActorRole::Moderator, ActorSlot::Id),
            )
            .legacy(
                "warning.moderator.login",
                CanonicalVariable::actor(ActorRole::Moderator, ActorSlot::Login),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_WARNING_SENT,
    category: TriggerCategory::Moderation,
    label: "Warning sent",
    summary: "Fires when a moderator issues a warning to a user",
    search_text: "twitch warning sent moderator reason chat rules moderation",
    icon: "bell-alert",
    kind: event_kinds::CHANNEL_WARNING_SEND,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn warned_user_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(warning_fields::USER),
        warning_fields::USER_ID,
        warning_fields::USER_LOGIN,
        warning_fields::USER_DISPLAY_NAME,
    )
}

fn warning_moderator_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(warning_fields::MODERATOR),
        warning_fields::MODERATOR_ID,
        warning_fields::MODERATOR_LOGIN,
        warning_fields::MODERATOR_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text, texts};

    mod arg_stack {
        use super::*;

        fn warning_stack() -> forge_types::ArgStack {
            stack_of(
                &SPEC,
                serde_json::json!({
                    "user": { "id": "999", "login": "rulebreaker", "display_name": "RuleBreaker" },
                    "moderator": { "login": "mod_jane" },
                    "reason": "spamming links",
                    "chat_rules_cited": ["No spam", "Be kind"],
                }),
            )
        }

        #[test]
        fn publishes_target_moderator_with_reason() {
            let (actual, wanted) = published(
                &warning_stack(),
                &[
                    ("warning.target.id", text("999")),
                    ("warning.target.login", text("rulebreaker")),
                    ("warning.target.display_name", text("RuleBreaker")),
                    ("warning.moderator.login", text("mod_jane")),
                    ("warning.reason", text("spamming links")),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[test]
        fn publishes_cited_rules_as_array() {
            assert_eq!(
                warning_stack().get("warning.chat_rules_cited"),
                Some(&texts(&["No spam", "Be kind"]))
            );
        }
    }
}
