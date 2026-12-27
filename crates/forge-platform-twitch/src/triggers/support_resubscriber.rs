use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::ChatEventKind;
use forge_registry::{
    ActorIdentity, ActorRole, CanonicalCount, CanonicalVariable, TriggerCategory, TriggerVariables,
};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::support as fields;
use forge_types::{DeclaredVariable, Variant, VariantKind};

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), resubscriber_identity)
            .message_text(resub_message)
            .count(CanonicalCount::SubCumulativeMonths, |event| {
                payload_read::number(event, fields::CUMULATIVE_MONTHS)
            })
            .count(CanonicalCount::SubStreakMonths, |event| {
                payload_read::number(event, fields::STREAK_MONTHS)
            })
            .sub_tier(|event| payload_read::text(event, fields::TIER))
            .event_specific(
                DeclaredVariable {
                    name: "sub_is_prime".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| Variant::Bool(payload_read::flag(event, fields::IS_PRIME)),
            )
            .legacy("sub_message", CanonicalVariable::MessageText),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_RESUBSCRIBER,
    category: TriggerCategory::Subscriptions,
    label: "Re-subscriber",
    summary: "Fires on subscription renewals",
    search_text: "twitch resub resubscribed resubscribe renewal subscription months streak",
    icon: "repeat",
    kind: event_kinds::CHANNEL_SUBSCRIPTION_MESSAGE,
    variables,
    chat_event: Some(ChatEventKind::Resubscription),
    ..TwitchTriggerSpec::BASE
};

fn resubscriber_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(fields::USER),
        fields::USER_ID,
        fields::USER_LOGIN,
        fields::USER_DISPLAY_NAME,
    )
}

fn resub_message(event: &Event) -> String {
    payload_read::text(event, fields::MESSAGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_resubscriber_tier_months_with_message() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "user": { "id": "222", "login": "loyalfan", "display_name": "LoyalFan" },
                    "tier": "1000",
                    "cumulative_months": 12,
                    "streak_months": 6,
                    "message": "Love this channel!",
                    "share_streak": true
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_id", text("222")),
                    ("user_name", text("LoyalFan")),
                    ("user_login", text("loyalfan")),
                    ("user_platform", text("twitch")),
                    ("sub_tier", text("1000")),
                    ("message_text", text("Love this channel!")),
                    ("sub_cumulative_months", Variant::Int(12)),
                    ("sub_streak_months", Variant::Int(6)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
