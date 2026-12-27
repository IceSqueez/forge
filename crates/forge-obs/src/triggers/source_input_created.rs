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
    EventVariable::text(variables::source::NAME, fields::SOURCE_NAME),
    EventVariable::text(variables::source::KIND, fields::SOURCE_KIND),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SOURCE_INPUT_CREATED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SOURCE_INPUT_CREATED,
    source: EventSource::Obs,
    label: "OBS input source created",
    summary: "Fires when a new input source is added to OBS.",
    search_text: "obs input source created added new",
    icon: "plus-circle",
    prefix: event_kinds::SOURCE_PREFIX,
    matcher: TriggerMatcher::Kind(event_kinds::SOURCE_INPUT_CREATED),
    condition: TriggerCondition::Fixed(messages::CONDITION_ANY_INPUT_CREATED),
    config_fields: no_config_fields,
    variables,
};
