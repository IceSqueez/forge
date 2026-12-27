use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;

use crate::vocabulary::fields::chat_mod as chat_mod_fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_flag(
        "settings.emote_mode",
        chat_mod_fields::SETTINGS,
        chat_mod_fields::EMOTE_MODE,
    ),
    Variable::nested_flag(
        "settings.follower_mode",
        chat_mod_fields::SETTINGS,
        chat_mod_fields::FOLLOWER_MODE,
    ),
    Variable::nested_flag(
        "settings.slow_mode",
        chat_mod_fields::SETTINGS,
        chat_mod_fields::SLOW_MODE,
    ),
    Variable::nested_flag(
        "settings.subscriber_mode",
        chat_mod_fields::SETTINGS,
        chat_mod_fields::SUBSCRIBER_MODE,
    ),
    Variable::nested_flag(
        "settings.unique_chat_mode",
        chat_mod_fields::SETTINGS,
        chat_mod_fields::UNIQUE_CHAT_MODE,
    ),
    Variable::nested_int(
        "settings.slow_mode_wait_time_seconds",
        chat_mod_fields::SETTINGS,
        chat_mod_fields::SLOW_MODE_WAIT_TIME_SECONDS,
    )
    .bounded(0, 120),
    Variable::nested_int(
        "settings.follower_mode_duration_minutes",
        chat_mod_fields::SETTINGS,
        chat_mod_fields::FOLLOWER_MODE_DURATION_MINUTES,
    )
    .bounded(0, 10080),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_CHAT_SETTINGS_UPDATED,
    category: TriggerCategory::Chat,
    label: "Chat settings updated",
    summary: "Fires when a broadcaster's chat settings change (emote-only, follower-only, slow mode, sub-only, unique-chat)",
    search_text: "twitch chat settings emote follower slow subscriber unique mode updated",
    icon: "settings",
    kind: event_kinds::CHANNEL_CHAT_SETTINGS_UPDATE,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of};
    use forge_types::Variant;

    mod arg_stack {
        use super::*;

        fn settings_stack() -> forge_types::ArgStack {
            stack_of(
                &SPEC,
                serde_json::json!({
                    "settings": {
                        "emote_mode": true,
                        "follower_mode": false,
                        "slow_mode": true,
                        "subscriber_mode": false,
                        "unique_chat_mode": true,
                        "slow_mode_wait_time_seconds": 30,
                        "follower_mode_duration_minutes": 10,
                    },
                }),
            )
        }

        #[test]
        fn types_mode_flags_as_bool() {
            let (actual, wanted) = published(
                &settings_stack(),
                &[
                    ("settings.emote_mode", Variant::Bool(true)),
                    ("settings.follower_mode", Variant::Bool(false)),
                    ("settings.slow_mode", Variant::Bool(true)),
                    ("settings.subscriber_mode", Variant::Bool(false)),
                    ("settings.unique_chat_mode", Variant::Bool(true)),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[test]
        fn types_mode_durations_as_int() {
            let (actual, wanted) = published(
                &settings_stack(),
                &[
                    ("settings.slow_mode_wait_time_seconds", Variant::Int(30)),
                    ("settings.follower_mode_duration_minutes", Variant::Int(10)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
