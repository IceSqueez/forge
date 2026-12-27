use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::ChatEventKind;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::support as fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), subscriber_identity)
            .sub_tier(|event| payload_read::text(event, fields::TIER))
            .event_specific(
                DeclaredVariable {
                    name: "sub_is_gift".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| Variant::Bool(payload_read::flag(event, fields::IS_GIFT)),
            )
            .event_specific(
                DeclaredVariable {
                    name: "sub_is_prime".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| Variant::Bool(payload_read::flag(event, fields::IS_PRIME)),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_SUBSCRIBER,
    category: TriggerCategory::Subscriptions,
    label: "New subscriber",
    summary: "Fires on a first-time channel subscription",
    search_text: "twitch subscribe subscribed subbed sub subscriber new subscription tier",
    icon: "user-plus",
    kind: event_kinds::CHANNEL_SUBSCRIBE,
    variables,
    chat_event: Some(ChatEventKind::Subscription),
    ..TwitchTriggerSpec::BASE
};

fn subscriber_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(fields::USER),
        fields::USER_ID,
        fields::USER_LOGIN,
        fields::USER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_subscriber_with_native_tier() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "user": { "id": "111", "login": "newbie", "display_name": "Newbie" },
                    "tier": "1000",
                    "is_gift": false
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_id", text("111")),
                    ("user_name", text("Newbie")),
                    ("user_login", text("newbie")),
                    ("user_platform", text("twitch")),
                    ("sub_tier", text("1000")),
                    ("sub_is_gift", Variant::Bool(false)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
