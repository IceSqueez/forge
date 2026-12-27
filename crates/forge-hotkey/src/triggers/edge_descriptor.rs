use forge_events::{Event, EventSource};
use forge_registry::{
    EventFilter, FormField, KindPlatformContract, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor,
};
use forge_types::{
    ArgStack, DeclaredVariable, TriggerConfig, UserText, VariableSchema, Variant, VariantKind,
};

use super::{combo_condition, config_accepts_combo};
use crate::bindings::row::HotkeyEdge;
use crate::vocabulary::{event_kinds, fields, trigger_ids, variables};

pub(crate) struct HotkeyEdgeDescriptor {
    edge: HotkeyEdge,
}

impl HotkeyEdgeDescriptor {
    pub(crate) fn new(edge: HotkeyEdge) -> Self {
        Self { edge }
    }
}

fn integer_variable(stack: ArgStack, event: &Event, field: &str, name: &str) -> ArgStack {
    match event.payload.get(field).and_then(|v| v.as_u64()) {
        Some(value) => stack.set(
            name.to_owned(),
            Variant::Int(i64::try_from(value).unwrap_or(i64::MAX)),
        ),
        None => stack,
    }
}

fn declared(name: &str, kind: VariantKind) -> DeclaredVariable {
    DeclaredVariable {
        name: name.to_owned(),
        kind,
        synthesis: None,
    }
}

impl TriggerCatalogEntry for HotkeyEdgeDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Integration
    }

    fn label(&self) -> &str {
        match self.edge {
            HotkeyEdge::Press => "Hotkey Pressed",
            HotkeyEdge::Release => "Hotkey Released",
        }
    }

    fn summary(&self) -> &str {
        match self.edge {
            HotkeyEdge::Press => "Fires when a registered global hotkey combo is pressed.",
            HotkeyEdge::Release => "Fires when a held global hotkey combo is released.",
        }
    }

    fn search_text(&self) -> &str {
        match self.edge {
            HotkeyEdge::Press => "hotkey global shortcut combo keyboard pressed",
            HotkeyEdge::Release => {
                "hotkey global shortcut combo keyboard released hold push to talk"
            }
        }
    }

    fn icon_name(&self) -> &str {
        "keyboard"
    }
}

impl TriggerKindDescriptor for HotkeyEdgeDescriptor {
    fn id(&self) -> &str {
        match self.edge {
            HotkeyEdge::Press => trigger_ids::GLOBAL_PRESSED,
            HotkeyEdge::Release => trigger_ids::GLOBAL_RELEASED,
        }
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::Universal
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![FormField::Text {
            key: crate::COMBO_FIELD,
            label: "Hotkey combo",
            placeholder: "e.g. Ctrl+Shift+1",
        }]
    }

    fn condition_display(&self, config: &TriggerConfig) -> UserText {
        combo_condition(config)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Hotkey),
            kind_prefix: Some(event_kinds::PREFIX.to_owned()),
        }
    }

    fn matches_trigger(&self, config: &TriggerConfig, event: &Event) -> bool {
        if event.kind != self.edge.kind_id() {
            return false;
        }
        if event.source != EventSource::Hotkey {
            return false;
        }
        config_accepts_combo(config, event)
    }

    fn build_arg_stack(&self, event: &Event) -> ArgStack {
        let mut stack = ArgStack::new();
        if let Some(combo) = event.payload.get(fields::COMBO).and_then(|v| v.as_str()) {
            stack = stack.set(
                variables::COMBO.to_owned(),
                Variant::String(combo.to_owned()),
            );
        }
        stack = integer_variable(stack, event, fields::ID, variables::ID);
        stack = integer_variable(stack, event, fields::TIMESTAMP_US, variables::TIMESTAMP_US);
        if self.edge == HotkeyEdge::Release {
            stack = integer_variable(stack, event, fields::HOLD_MS, variables::HOLD_MS);
        }
        stack
    }

    fn output_schema(&self) -> Option<VariableSchema> {
        let mut variables = vec![
            declared(variables::COMBO, VariantKind::String),
            declared(variables::ID, VariantKind::Int),
            declared(variables::TIMESTAMP_US, VariantKind::Int),
        ];
        if self.edge == HotkeyEdge::Release {
            variables.push(declared(variables::HOLD_MS, VariantKind::Int));
        }
        Some(VariableSchema { variables })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::VerbatimText;
    use rstest::rstest;
    use serde_json::json;

    use super::*;
    use crate::vocabulary::messages;

    type Scenario = (BTreeMap<String, Variant>, Event);

    fn event_of(edge: HotkeyEdge, combo: &str) -> Event {
        Event::new(
            EventSource::Hotkey,
            edge.kind_id(),
            json!({
                "combo": combo,
                "id": 1u32,
                "timestamp_us": 0u64,
                "hold_ms": 1250u64,
            }),
        )
    }

    fn combo_config(combo: &str) -> BTreeMap<String, Variant> {
        BTreeMap::from([("combo".to_owned(), Variant::String(combo.to_owned()))])
    }

    fn empty_config_any_combo(edge: HotkeyEdge) -> Scenario {
        (BTreeMap::new(), event_of(edge, "Ctrl+F1"))
    }

    fn configured_combo(edge: HotkeyEdge) -> Scenario {
        (combo_config("Ctrl+Shift+1"), event_of(edge, "Ctrl+Shift+1"))
    }

    fn hand_typed_combo(edge: HotkeyEdge) -> Scenario {
        (combo_config("shift+ctrl+1"), event_of(edge, "Ctrl+Shift+1"))
    }

    fn other_combo(edge: HotkeyEdge) -> Scenario {
        (combo_config("Ctrl+Shift+1"), event_of(edge, "Ctrl+Shift+2"))
    }

    fn other_kind(_edge: HotkeyEdge) -> Scenario {
        (
            BTreeMap::new(),
            Event::new(
                EventSource::Hotkey,
                event_kinds::REGISTERED,
                json!({ "combo": "Ctrl+A", "id": 1u32 }),
            ),
        )
    }

    fn opposite_edge(edge: HotkeyEdge) -> Scenario {
        (BTreeMap::new(), event_of(edge.opposite(), "Ctrl+F1"))
    }

    fn forged_source(edge: HotkeyEdge) -> Scenario {
        (
            BTreeMap::new(),
            Event::new(
                EventSource::Midi,
                edge.kind_id(),
                json!({ "combo": "Ctrl+A" }),
            ),
        )
    }

    mod matches_trigger {
        use super::*;

        #[rstest]
        #[case::empty_config_any_combo(empty_config_any_combo)]
        #[case::configured_combo(configured_combo)]
        #[case::hand_typed_combo(hand_typed_combo)]
        fn admits_event(
            #[values(HotkeyEdge::Press, HotkeyEdge::Release)] edge: HotkeyEdge,
            #[case] scenario: fn(HotkeyEdge) -> Scenario,
        ) {
            let (config, event) = scenario(edge);

            assert!(HotkeyEdgeDescriptor::new(edge).matches_trigger(&config, &event));
        }

        #[rstest]
        #[case::other_combo(other_combo)]
        #[case::other_kind(other_kind)]
        #[case::opposite_edge(opposite_edge)]
        #[case::forged_source(forged_source)]
        fn rejects_event(
            #[values(HotkeyEdge::Press, HotkeyEdge::Release)] edge: HotkeyEdge,
            #[case] scenario: fn(HotkeyEdge) -> Scenario,
        ) {
            let (config, event) = scenario(edge);

            assert!(!HotkeyEdgeDescriptor::new(edge).matches_trigger(&config, &event));
        }
    }

    mod arg_stack {
        use super::*;

        #[rstest]
        #[case::press(HotkeyEdge::Press)]
        #[case::release(HotkeyEdge::Release)]
        fn exposes_combo_with_id(#[case] edge: HotkeyEdge) {
            let stack = HotkeyEdgeDescriptor::new(edge).build_arg_stack(&event_of(edge, "Ctrl+F5"));

            assert_eq!(
                (stack.get("hotkey.combo"), stack.get("hotkey.id")),
                (
                    Some(&Variant::String("Ctrl+F5".to_owned())),
                    Some(&Variant::Int(1))
                )
            );
        }

        #[rstest]
        #[case::press_absent(HotkeyEdge::Press, None)]
        #[case::release_present(HotkeyEdge::Release, Some(Variant::Int(1250)))]
        fn exposes_hold_ms_only_on_release(
            #[case] edge: HotkeyEdge,
            #[case] hold: Option<Variant>,
        ) {
            let stack = HotkeyEdgeDescriptor::new(edge).build_arg_stack(&event_of(edge, "Ctrl+F5"));

            assert_eq!(stack.get("hotkey.hold_ms"), hold.as_ref());
        }
    }

    mod output_schema {
        use super::*;

        #[rstest]
        #[case::press_omits(HotkeyEdge::Press, false)]
        #[case::release_declares(HotkeyEdge::Release, true)]
        fn declares_hold_ms_only_on_release(#[case] edge: HotkeyEdge, #[case] declared: bool) {
            let schema = HotkeyEdgeDescriptor::new(edge).output_schema().unwrap();

            assert_eq!(
                schema.variables.iter().any(|v| v.name == "hotkey.hold_ms"),
                declared
            );
        }
    }

    mod condition_display {
        use super::*;

        #[test]
        fn shows_configured_combo() {
            let descriptor = HotkeyEdgeDescriptor::new(HotkeyEdge::Press);

            assert_eq!(
                descriptor.condition_display(&combo_config("Ctrl+Shift+A")),
                UserText::from(VerbatimText::new("Ctrl+Shift+A"))
            );
        }

        #[test]
        fn shows_any_hotkey_when_combo_is_unset() {
            let descriptor = HotkeyEdgeDescriptor::new(HotkeyEdge::Press);

            assert_eq!(
                descriptor.condition_display(&BTreeMap::new()),
                messages::CONDITION_ANY_HOTKEY.into()
            );
        }
    }
}
