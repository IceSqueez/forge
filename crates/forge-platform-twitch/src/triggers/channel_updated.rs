use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;

use crate::vocabulary::fields::channel_update as fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("channel.title", fields::CHANNEL, fields::TITLE),
    Variable::nested_text("channel.category_id", fields::CHANNEL, fields::CATEGORY_ID),
    Variable::nested_text(
        "channel.category_name",
        fields::CHANNEL,
        fields::CATEGORY_NAME,
    ),
    Variable::nested_text("channel.language", fields::CHANNEL, fields::LANGUAGE),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_UPDATE,
    category: TriggerCategory::Streams,
    label: "Channel updated",
    summary: "Fires when the broadcaster updates their channel title, category, or language",
    search_text: "twitch channel update title category game language",
    icon: "broadcast",
    kind: event_kinds::CHANNEL_UPDATE,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_nested_channel_fields() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "channel": {
                        "title": "New title",
                        "language": "en",
                        "category_id": "509658",
                        "category_name": "Just Chatting",
                    },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("channel.title", text("New title")),
                    ("channel.category_id", text("509658")),
                    ("channel.category_name", text("Just Chatting")),
                    ("channel.language", text("en")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
