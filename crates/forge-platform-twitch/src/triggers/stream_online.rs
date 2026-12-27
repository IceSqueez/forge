use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;
use forge_types::SynthesisHint;

use crate::vocabulary::fields::stream as stream_fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("stream_id", stream_fields::STREAM, stream_fields::STREAM_ID),
    Variable::nested_text(
        "stream_type",
        stream_fields::STREAM,
        stream_fields::STREAM_TYPE,
    ),
    Variable::nested_timestamp(
        "started_at",
        stream_fields::STREAM,
        stream_fields::STARTED_AT,
    ),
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
    id: trigger_ids::STREAM_ONLINE,
    category: TriggerCategory::Streams,
    label: "Stream online",
    summary: "Fires when your stream goes live",
    search_text: "twitch stream online live started broadcast",
    icon: "broadcast",
    kind: event_kinds::STREAM_ONLINE,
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
        fn publishes_stream_with_broadcaster() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "stream": { "id": "stream-1", "type": "live" },
                    "broadcaster": { "id": "100", "login": "host_chan" }
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("stream_id", text("stream-1")),
                    ("stream_type", text("live")),
                    ("broadcaster_login", text("host_chan")),
                    ("broadcaster_id", text("100")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
