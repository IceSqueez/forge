use forge_events::{Event, EventSource};
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerKindDescriptor, TriggerMatcher,
    TriggerVariables, event_variables, no_config_fields,
};
use forge_types::{MessageCode, TriggerConfig, Variant};
use rstest::rstest;
use serde_json::{Value, json};

const KIND: &str = "stub.thing.changed";
const TEXT: &str = "stub.text";
const FLAG: &str = "stub.flag";
const INT: &str = "stub.int";
const FLOAT: &str = "stub.float";
const LIST: &str = "stub.list";

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(TEXT, "text"),
    EventVariable::flag(FLAG, "flag"),
    EventVariable::int(INT, "int"),
    EventVariable::float(FLOAT, "float"),
    EventVariable::text_list(LIST, "list"),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

fn spec(matcher: TriggerMatcher) -> EventTriggerSpec {
    EventTriggerSpec {
        id: "stub.thing_changed",
        source: EventSource::Core,
        label: "Thing changed",
        summary: "Fires when a thing changes.",
        search_text: "thing changed",
        icon: "bolt",
        prefix: "stub.thing.",
        matcher,
        condition: TriggerCondition::Fixed(MessageCode::from_static("stub", "condition_any")),
        config_fields: no_config_fields,
        variables,
    }
}

fn event(kind: &str, payload: Value) -> Event {
    Event::new(EventSource::Core, kind, payload)
}

fn read(payload: Value, name: &str) -> Option<Variant> {
    spec(TriggerMatcher::Kind(KIND))
        .build_arg_stack(&event(KIND, payload))
        .get(name)
        .cloned()
}

mod variables {
    use super::*;

    #[rstest]
    #[case::text(json!({ "text": "Gameplay" }), TEXT, Variant::String("Gameplay".to_owned()))]
    #[case::flag(json!({ "flag": true }), FLAG, Variant::Bool(true))]
    #[case::int(json!({ "int": 42 }), INT, Variant::Int(42))]
    #[case::float(json!({ "float": 0.5 }), FLOAT, Variant::Float(0.5))]
    #[case::text_list(
        json!({ "list": ["a", "b"] }),
        LIST,
        Variant::Array(vec![Variant::String("a".to_owned()), Variant::String("b".to_owned())])
    )]
    fn reads_payload_field_as_declared_kind(
        #[case] payload: Value,
        #[case] name: &str,
        #[case] expected: Variant,
    ) {
        assert_eq!(read(payload, name), Some(expected));
    }

    #[rstest]
    #[case::text(TEXT)]
    #[case::flag(FLAG)]
    #[case::int(INT)]
    #[case::float(FLOAT)]
    #[case::text_list(LIST)]
    fn omits_variable_when_payload_field_absent(#[case] name: &str) {
        assert_eq!(read(json!({}), name), None);
    }

    #[rstest]
    #[case::text(json!({ "text": 7 }), TEXT)]
    #[case::flag(json!({ "flag": "true" }), FLAG)]
    #[case::int(json!({ "int": "42" }), INT)]
    #[case::int_from_fraction(json!({ "int": 4.5 }), INT)]
    #[case::float(json!({ "float": "0.5" }), FLOAT)]
    #[case::text_list(json!({ "list": "a" }), LIST)]
    fn omits_variable_when_payload_field_mistyped(#[case] payload: Value, #[case] name: &str) {
        assert_eq!(read(payload, name), None);
    }

    #[test]
    fn keeps_false_flag_distinct_from_absent() {
        assert_eq!(
            read(json!({ "flag": false }), FLAG),
            Some(Variant::Bool(false))
        );
    }

    #[test]
    fn text_list_skips_non_string_entries() {
        assert_eq!(
            read(json!({ "list": ["a", 1, null, "b"] }), LIST),
            Some(Variant::Array(vec![
                Variant::String("a".to_owned()),
                Variant::String("b".to_owned()),
            ]))
        );
    }

    #[test]
    fn text_list_of_only_non_strings_reads_as_empty_list() {
        assert_eq!(
            read(json!({ "list": [1, true] }), LIST),
            Some(Variant::Array(Vec::new()))
        );
    }
}

mod matching {
    use super::*;

    fn admits_only_flagged(_: &TriggerConfig, event: &Event) -> bool {
        event.payload["flag"].as_bool() == Some(true)
    }

    #[test]
    fn kind_matcher_matches_its_own_kind() {
        let matched = spec(TriggerMatcher::Kind(KIND))
            .matches_trigger(&TriggerConfig::new(), &event(KIND, json!({})));

        assert!(matched);
    }

    #[test]
    fn kind_matcher_rejects_foreign_kind() {
        let matched = spec(TriggerMatcher::Kind(KIND)).matches_trigger(
            &TriggerConfig::new(),
            &event("stub.thing.removed", json!({})),
        );

        assert!(!matched);
    }

    #[rstest]
    #[case::admitted_own_kind(KIND, true, true)]
    #[case::refused_own_kind(KIND, false, false)]
    #[case::admitted_foreign_kind("stub.thing.removed", true, false)]
    fn kind_where_matcher_requires_kind_and_predicate(
        #[case] kind: &str,
        #[case] flag: bool,
        #[case] expected: bool,
    ) {
        let matched = spec(TriggerMatcher::KindWhere(KIND, admits_only_flagged))
            .matches_trigger(&TriggerConfig::new(), &event(kind, json!({ "flag": flag })));

        assert_eq!(matched, expected);
    }
}
