use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;

use crate::vocabulary::fields::guest_star as guest_star_fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_int(
        "guest_star.slot_count",
        guest_star_fields::SETTINGS,
        guest_star_fields::SLOT_COUNT,
    )
    .bounded(0, 6),
    Variable::nested_text(
        "guest_star.group_layout",
        guest_star_fields::SETTINGS,
        guest_star_fields::GROUP_LAYOUT,
    ),
    Variable::nested_flag(
        "guest_star.is_moderator_send_live_enabled",
        guest_star_fields::SETTINGS,
        guest_star_fields::IS_MODERATOR_SEND_LIVE_ENABLED,
    ),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::GUEST_STAR_SETTINGS_UPDATED,
    category: TriggerCategory::Streams,
    label: "Guest Star settings updated",
    summary: "Fires when the broadcaster's Guest Star preferences change",
    search_text: "twitch guest star settings preferences layout slots moderator audio",
    icon: "settings",
    kind: event_kinds::CHANNEL_GUEST_STAR_SETTINGS_UPDATE,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};
    use forge_types::Variant;

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_typed_settings() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "settings": {
                        "slot_count": 5,
                        "group_layout": "TILED_LAYOUT",
                        "is_moderator_send_live_enabled": true,
                    },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("guest_star.slot_count", Variant::Int(5)),
                    ("guest_star.group_layout", text("TILED_LAYOUT")),
                    (
                        "guest_star.is_moderator_send_live_enabled",
                        Variant::Bool(true),
                    ),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
