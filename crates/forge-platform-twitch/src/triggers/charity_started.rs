use super::families;
use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_CHARITY_STARTED,
    category: TriggerCategory::Charity,
    label: "Charity campaign started",
    summary: "Fires when the broadcaster starts a charity campaign",
    search_text: "twitch charity campaign start begin",
    icon: "heart",
    kind: event_kinds::CHANNEL_CHARITY_CAMPAIGN_START,
    variables: families::charity_variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_campaign_with_amount_precision() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "charity": {
                        "id": "camp-9",
                        "name": "Rivers Fund",
                        "current_amount_cents": 12_000,
                        "target_amount_cents": 50_000,
                        "currency_code": "KWD",
                        "decimal_places": 3,
                    },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    (
                        "charity.current_amount_cents",
                        forge_types::Variant::Int(12_000),
                    ),
                    (
                        "charity.target_amount_cents",
                        forge_types::Variant::Int(50_000),
                    ),
                    ("charity.decimal_places", forge_types::Variant::Int(3)),
                    ("charity.id", text("camp-9")),
                    ("charity.name", text("Rivers Fund")),
                    ("charity.currency_code", text("KWD")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
