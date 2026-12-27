use forge_events::Event;
use forge_registry::{CanonicalCount, CanonicalVariable, VariableStanding};
use forge_registry::{
    EventFilter, FormField, KindPlatformContract, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor, TriggerVariables, declared_variables,
};
use forge_types::{
    DeclaredVariable, PlatformId, TriggerConfig, VariableSchema, Variant, VariantKind,
};
use rstest::rstest;

struct StubTrigger {
    id: &'static str,
    variables: Option<fn() -> TriggerVariables>,
    schema: Option<VariableSchema>,
}

impl StubTrigger {
    fn declaring(id: &'static str, variables: fn() -> TriggerVariables) -> Self {
        StubTrigger {
            id,
            variables: Some(variables),
            schema: None,
        }
    }

    fn hand_written(id: &'static str, schema: VariableSchema) -> Self {
        StubTrigger {
            id,
            variables: None,
            schema: Some(schema),
        }
    }

    fn silent(id: &'static str) -> Self {
        StubTrigger {
            id,
            variables: None,
            schema: None,
        }
    }
}

impl TriggerCatalogEntry for StubTrigger {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        self.id
    }

    fn summary(&self) -> &str {
        self.id
    }

    fn search_text(&self) -> &str {
        self.id
    }

    fn icon_name(&self) -> &str {
        "chat"
    }
}

impl TriggerKindDescriptor for StubTrigger {
    fn id(&self) -> &str {
        self.id
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn default_config(&self) -> TriggerConfig {
        TriggerConfig::new()
    }

    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: None,
            kind_prefix: None,
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        self.variables.map(|build| build())
    }

    fn output_schema(&self) -> Option<VariableSchema> {
        self.schema
            .clone()
            .or_else(|| self.variables().map(|variables| variables.schema()))
    }
}

fn declared(name: &str, kind: VariantKind) -> DeclaredVariable {
    DeclaredVariable {
        name: name.to_owned(),
        kind,
        synthesis: None,
    }
}

fn listed(descriptor: &dyn TriggerKindDescriptor) -> Vec<(String, VariableStanding)> {
    declared_variables(descriptor)
        .unwrap_or_default()
        .into_iter()
        .map(|variable| (variable.declared.name, variable.standing))
        .collect()
}

fn one_of_each_standing() -> TriggerVariables {
    TriggerVariables::new()
        .legacy(
            "months",
            CanonicalVariable::Count(CanonicalCount::SubCumulativeMonths),
        )
        .event_specific(declared("share_streak", VariantKind::Bool), |_| {
            Variant::Bool(true)
        })
        .sub_tier(|_| String::new())
        .message_text(|_| String::new())
        .count(CanonicalCount::ViewerCount, |_| 0)
}

fn plain_and_optional() -> TriggerVariables {
    TriggerVariables::new()
        .event_specific(declared("reason", VariantKind::String), |event| {
            Variant::String(
                event.payload["reason"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .event_specific_optional(declared("ends_at", VariantKind::Datetime), |event| {
            event
                .payload
                .get("ends_at")
                .map(|_| Variant::Datetime(time::OffsetDateTime::UNIX_EPOCH))
        })
}

fn event_with(payload: serde_json::Value) -> Event {
    Event::new(forge_events::EventSource::Core, "test.event", payload)
}

mod declared_listing {
    use super::*;

    #[test]
    fn declaring_descriptor_lists_each_entry_with_its_standing_in_declaration_order() {
        assert_eq!(
            listed(&StubTrigger::declaring("stub.mixed", one_of_each_standing)),
            vec![
                (
                    "message_text".to_owned(),
                    VariableStanding::Canonical(CanonicalVariable::MessageText),
                ),
                (
                    "viewer_count".to_owned(),
                    VariableStanding::Canonical(CanonicalVariable::Count(
                        CanonicalCount::ViewerCount,
                    )),
                ),
                (
                    "sub_tier".to_owned(),
                    VariableStanding::Canonical(CanonicalVariable::SubTier),
                ),
                ("share_streak".to_owned(), VariableStanding::EventSpecific),
                (
                    "months".to_owned(),
                    VariableStanding::Legacy(CanonicalVariable::Count(
                        CanonicalCount::SubCumulativeMonths,
                    )),
                ),
            ],
        );
    }

    #[test]
    fn hand_written_schema_lists_every_name_as_event_specific() {
        let schema = VariableSchema {
            variables: vec![
                declared("scene_name", VariantKind::String),
                declared("is_studio_mode", VariantKind::Bool),
            ],
        };

        assert_eq!(
            listed(&StubTrigger::hand_written("stub.obs", schema)),
            vec![
                ("scene_name".to_owned(), VariableStanding::EventSpecific),
                ("is_studio_mode".to_owned(), VariableStanding::EventSpecific),
            ],
        );
    }

    #[test]
    fn is_empty_list_when_descriptor_declares_empty_variables() {
        assert_eq!(
            declared_variables(&StubTrigger::declaring("stub.empty", TriggerVariables::new))
                .map(|variables| variables.len()),
            Some(0),
        );
    }

    #[test]
    fn is_none_when_descriptor_declares_nothing() {
        assert!(declared_variables(&StubTrigger::silent("stub.silent")).is_none());
    }

    #[test]
    fn optional_variable_is_listed_as_event_specific_beside_plain_one() {
        assert_eq!(
            listed(&StubTrigger::declaring("stub.optional", plain_and_optional)),
            vec![
                ("reason".to_owned(), VariableStanding::EventSpecific),
                ("ends_at".to_owned(), VariableStanding::EventSpecific),
            ],
        );
    }
}

mod count_floor {
    use super::*;

    #[rstest]
    #[case::gift_count_zero(CanonicalCount::GiftCount, 0, 1)]
    #[case::gift_count_negative(CanonicalCount::GiftCount, -3, 1)]
    #[case::gift_count_above_floor(CanonicalCount::GiftCount, 5, 5)]
    #[case::viewer_count_zero(CanonicalCount::ViewerCount, 0, 0)]
    #[case::sub_months_zero(CanonicalCount::SubCumulativeMonths, 0, 0)]
    fn publishes_wire_count_floored_per_count(
        #[case] count: CanonicalCount,
        #[case] wire: i64,
        #[case] expected: i64,
    ) {
        let stack = TriggerVariables::new()
            .count(count, move |_| wire)
            .arg_stack(&event_with(serde_json::json!({ "n": 0 })));

        assert_eq!(
            stack.get(CanonicalVariable::Count(count).name()),
            Some(&Variant::Int(expected))
        );
    }
}

mod optional_variable {
    use super::*;

    #[test]
    fn is_published_when_reader_finds_value() {
        let stack =
            plain_and_optional().arg_stack(&event_with(serde_json::json!({ "ends_at": "soon" })));

        assert_eq!(
            stack.get("ends_at"),
            Some(&Variant::Datetime(time::OffsetDateTime::UNIX_EPOCH))
        );
    }

    #[test]
    fn is_left_off_arg_stack_when_reader_finds_nothing() {
        let stack = plain_and_optional().arg_stack(&event_with(serde_json::json!({})));

        assert_eq!(stack.get("ends_at"), None);
    }

    #[test]
    fn plain_variable_beside_it_is_published_even_when_empty() {
        let stack = plain_and_optional().arg_stack(&event_with(serde_json::json!({})));

        assert_eq!(stack.get("reason"), Some(&Variant::String(String::new())));
    }
}
