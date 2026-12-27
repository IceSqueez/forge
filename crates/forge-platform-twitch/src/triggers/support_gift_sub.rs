use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::ChatEventKind;
use forge_registry::{ActorIdentity, ActorRole, CanonicalCount, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::support as fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), gifter_identity)
            .actor(twitch_actor(ActorRole::Gifter), gifter_identity)
            .count(CanonicalCount::GiftCount, |event| {
                payload_read::number(event, fields::GIFT_TOTAL)
            })
            .sub_tier(|event| payload_read::text(event, fields::TIER))
            .event_specific(
                DeclaredVariable {
                    name: "gifter_is_anonymous".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| Variant::Bool(payload_read::flag(event, fields::IS_ANONYMOUS)),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_GIFT_SUB,
    category: TriggerCategory::Subscriptions,
    label: "Gift subscription",
    summary: "Fires when a user gifts one or more subscriptions",
    search_text: "twitch gift sub gift sub gifted gifting subscription gifter",
    icon: "gift",
    kind: event_kinds::CHANNEL_SUBSCRIPTION_GIFT,
    variables,
    chat_event: Some(ChatEventKind::GiftSubscription),
    ..TwitchTriggerSpec::BASE
};

fn gifter_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(fields::GIFTER),
        fields::GIFTER_ID,
        fields::GIFTER_LOGIN,
        fields::GIFTER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn gift_payload(gift_total: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "tier": "1000",
            "is_anonymous": false,
            "gift_total": gift_total,
            "gifter": { "id": "333", "login": "generous_viewer", "display_name": "GenerousViewer" },
        })
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_gifter_as_principal_and_gifter_role() {
            let stack = stack_of(&SPEC, gift_payload(serde_json::json!(5)));
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_id", text("333")),
                    ("user_name", text("GenerousViewer")),
                    ("user_login", text("generous_viewer")),
                    ("user_platform", text("twitch")),
                    ("gifter_id", text("333")),
                    ("gifter_name", text("GenerousViewer")),
                    ("gifter_login", text("generous_viewer")),
                    ("gifter_platform", text("twitch")),
                    ("sub_tier", text("1000")),
                    ("gifter_is_anonymous", Variant::Bool(false)),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[rstest]
        #[case::reported(serde_json::json!(5), 5)]
        #[case::silent(serde_json::json!(null), 1)]
        fn counts_gifts_from_wire_total(#[case] wire_total: serde_json::Value, #[case] gifts: i64) {
            assert_eq!(
                stack_of(&SPEC, gift_payload(wire_total)).get("gift_count"),
                Some(&Variant::Int(gifts))
            );
        }
    }

    mod schema {
        use super::*;

        #[test]
        fn declares_no_recipient_variables() {
            let recipients: Vec<String> = SPEC
                .variables()
                .unwrap()
                .declarations()
                .into_iter()
                .map(|variable| variable.declared.name)
                .filter(|name| name.starts_with("recipient_"))
                .collect();
            assert_eq!(recipients, Vec::<String>::new());
        }
    }
}
