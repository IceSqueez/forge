use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;
use forge_types::SynthesisHint;

use crate::vocabulary::fields::stream as stream_fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text(
        "broadcaster_login",
        stream_fields::BROADCASTER,
        stream_fields::BROADCASTER_LOGIN,
    )
    .synthesis(SynthesisHint::Username),
    Variable::nested_text(
        "broadcaster_id",
        stream_fields::BROADCASTER,
        stream_fields::BROADCASTER_ID,
    ),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::STREAM_OFFLINE,
    category: TriggerCategory::Streams,
    label: "Stream offline",
    summary: "Fires when your stream ends",
    search_text: "twitch stream offline ended stopped broadcast",
    icon: "broadcast",
    kind: event_kinds::STREAM_OFFLINE,
    variables,
    ..TwitchTriggerSpec::BASE
};
