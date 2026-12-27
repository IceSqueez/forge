use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};

use crate::vocabulary::fields::source as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::source::NAME_OLD, fields::SOURCE_NAME_OLD),
    EventVariable::text(variables::source::NAME_NEW, fields::SOURCE_NAME_NEW),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SOURCE_INPUT_RENAMED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SOURCE_INPUT_RENAMED,
    source: EventSource::Obs,
    label: "OBS input source renamed",
    summary: "Fires when an input source is renamed in OBS.",
    search_text: "obs input source renamed name changed",
    icon: "pencil",
    prefix: event_kinds::SOURCE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SOURCE_INPUT_RENAMED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_INPUT_RENAMED),
    config_fields: no_config_fields,
    variables,
};
