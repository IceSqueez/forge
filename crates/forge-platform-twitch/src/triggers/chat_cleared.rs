use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;
use forge_types::SynthesisHint;

use crate::vocabulary::fields::chat_mod as chat_mod_fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text(
        "broadcaster_login",
        chat_mod_fields::BROADCASTER,
        chat_mod_fields::BROADCASTER_LOGIN,
    )
    .synthesis(SynthesisHint::Username),
    Variable::nested_text(
        "broadcaster_id",
        chat_mod_fields::BROADCASTER,
        chat_mod_fields::BROADCASTER_ID,
    ),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHAT_CLEARED,
    category: TriggerCategory::Chat,
    label: "Chat Cleared",
    summary: "Fires when all messages are cleared from the chat room",
    search_text: "twitch chat clear purge moderation all messages",
    icon: "eraser",
    kind: event_kinds::CHANNEL_CHAT_CLEAR,
    variables,
    ..TwitchTriggerSpec::BASE
};
