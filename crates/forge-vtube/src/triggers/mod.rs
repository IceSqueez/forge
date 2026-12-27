mod expression_state_changed;
mod face_found;
mod face_lost;
mod families;
mod hotkey_triggered;
mod item_added;
mod item_removed;
mod model_config_changed;
mod model_loaded;
mod model_unloaded;

use forge_registry::EventTriggerSpec;
use forge_registry::{RegistryError, TriggerRegistry};

const TRIGGERS: &[&EventTriggerSpec] = &[
    &model_loaded::MODEL_LOADED,
    &model_unloaded::MODEL_UNLOADED,
    &model_config_changed::MODEL_CONFIG_CHANGED,
    &hotkey_triggered::HOTKEY_TRIGGERED,
    &expression_state_changed::EXPRESSION_STATE_CHANGED,
    &face_found::FACE_FOUND,
    &face_lost::FACE_LOST,
    &item_added::ITEM_ADDED,
    &item_removed::ITEM_REMOVED,
];

pub fn register_vtube_triggers(reg: &mut TriggerRegistry) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::VTUBE_INTEGRATION.id);
    for spec in TRIGGERS {
        reg.register(Box::new((*spec).clone()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::{Event, EventSource};
    use forge_registry::TriggerKindDescriptor;
    use forge_types::{TriggerConfig, Variant};
    use rstest::rstest;
    use serde_json::json;

    fn event(kind: &str, payload: serde_json::Value) -> Event {
        Event::new(EventSource::VTube, kind, payload)
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    mod register_vtube_triggers {
        use super::*;

        #[test]
        fn registers_every_trigger_id() {
            let mut reg = TriggerRegistry::new();
            register_vtube_triggers(&mut reg).expect("registration must succeed");
            for id in [
                "vtube.model.loaded",
                "vtube.model.unloaded",
                "vtube.model.config_changed",
                "vtube.hotkey.triggered",
                "vtube.expression.state_changed",
                "vtube.tracking.face_found",
                "vtube.tracking.face_lost",
                "vtube.item.added",
                "vtube.item.removed",
            ] {
                assert!(reg.get(id).is_some(), "missing trigger: {id}");
            }
        }
    }

    mod matcher {
        use super::*;

        #[rstest]
        #[case::model_loaded(&model_loaded::MODEL_LOADED, "vtube.model.loaded")]
        #[case::model_unloaded(&model_unloaded::MODEL_UNLOADED, "vtube.model.unloaded")]
        #[case::model_config_changed(
            &model_config_changed::MODEL_CONFIG_CHANGED,
            "vtube.model.config_changed"
        )]
        #[case::hotkey_triggered(&hotkey_triggered::HOTKEY_TRIGGERED, "vtube.hotkey.triggered")]
        #[case::expression_state_changed(
            &expression_state_changed::EXPRESSION_STATE_CHANGED,
            "vtube.expression.state_changed"
        )]
        #[case::face_found(&face_found::FACE_FOUND, "vtube.tracking.face_found")]
        #[case::face_lost(&face_lost::FACE_LOST, "vtube.tracking.face_lost")]
        #[case::item_added(&item_added::ITEM_ADDED, "vtube.item.added")]
        #[case::item_removed(&item_removed::ITEM_REMOVED, "vtube.item.removed")]
        fn matches_own_kind(#[case] spec: &EventTriggerSpec, #[case] kind: &str) {
            assert!(spec.matches_trigger(&TriggerConfig::new(), &event(kind, json!({}))));
        }

        #[rstest]
        #[case::model_loaded(&model_loaded::MODEL_LOADED, "vtube.model.unloaded")]
        #[case::model_unloaded(&model_unloaded::MODEL_UNLOADED, "vtube.model.loaded")]
        #[case::model_config_changed(
            &model_config_changed::MODEL_CONFIG_CHANGED,
            "vtube.model.loaded"
        )]
        #[case::hotkey_triggered(&hotkey_triggered::HOTKEY_TRIGGERED, "vtube.model.loaded")]
        #[case::expression_state_changed(
            &expression_state_changed::EXPRESSION_STATE_CHANGED,
            "vtube.expression.other"
        )]
        #[case::face_found(&face_found::FACE_FOUND, "vtube.tracking.face_lost")]
        #[case::face_lost(&face_lost::FACE_LOST, "vtube.tracking.face_found")]
        #[case::item_added(&item_added::ITEM_ADDED, "vtube.item.removed")]
        #[case::item_removed(&item_removed::ITEM_REMOVED, "vtube.item.added")]
        fn ignores_sibling_kind(#[case] spec: &EventTriggerSpec, #[case] kind: &str) {
            assert!(!spec.matches_trigger(&TriggerConfig::new(), &event(kind, json!({}))));
        }
    }

    mod arg_stack {
        use super::*;

        #[rstest]
        #[case::model_loaded(
            &model_loaded::MODEL_LOADED,
            json!({ "model_name": "Aria", "model_id": "m-42" }),
            vec![("vtube.model.name", text("Aria")), ("vtube.model.id", text("m-42"))]
        )]
        #[case::model_unloaded(
            &model_unloaded::MODEL_UNLOADED,
            json!({ "model_name": "Aria", "model_id": "m-42" }),
            vec![("vtube.model.name", text("Aria")), ("vtube.model.id", text("m-42"))]
        )]
        #[case::model_config_changed(
            &model_config_changed::MODEL_CONFIG_CHANGED,
            json!({ "model_name": "Aria", "model_id": "m-42" }),
            vec![("vtube.model.name", text("Aria")), ("vtube.model.id", text("m-42"))]
        )]
        #[case::hotkey_triggered(
            &hotkey_triggered::HOTKEY_TRIGGERED,
            json!({ "hotkey_name": "Wave", "hotkey_id": "hk-7" }),
            vec![("vtube.hotkey.name", text("Wave")), ("vtube.hotkey.id", text("hk-7"))]
        )]
        #[case::expression_state_changed(
            &expression_state_changed::EXPRESSION_STATE_CHANGED,
            json!({ "expression_file": "Smile.exp3.json", "is_active": true }),
            vec![
                ("vtube.expression.file", text("Smile.exp3.json")),
                ("vtube.expression.is_active", Variant::Bool(true)),
            ]
        )]
        #[case::face_found(
            &face_found::FACE_FOUND,
            json!({ "is_left_hand_found": true, "is_right_hand_found": false }),
            vec![
                ("vtube.tracking.is_left_hand_found", Variant::Bool(true)),
                ("vtube.tracking.is_right_hand_found", Variant::Bool(false)),
            ]
        )]
        #[case::face_lost(
            &face_lost::FACE_LOST,
            json!({ "is_left_hand_found": false, "is_right_hand_found": true }),
            vec![
                ("vtube.tracking.is_left_hand_found", Variant::Bool(false)),
                ("vtube.tracking.is_right_hand_found", Variant::Bool(true)),
            ]
        )]
        #[case::item_added(
            &item_added::ITEM_ADDED,
            json!({ "item_instance_id": "inst-7", "item_file_name": "hat.png" }),
            vec![("vtube.item.instance_id", text("inst-7")), ("vtube.item.file_name", text("hat.png"))]
        )]
        #[case::item_removed(
            &item_removed::ITEM_REMOVED,
            json!({ "item_instance_id": "inst-7", "item_file_name": "hat.png" }),
            vec![("vtube.item.instance_id", text("inst-7")), ("vtube.item.file_name", text("hat.png"))]
        )]
        fn binds_payload_fields(
            #[case] spec: &EventTriggerSpec,
            #[case] payload: serde_json::Value,
            #[case] expected: Vec<(&str, Variant)>,
        ) {
            let stack = spec.build_arg_stack(&event(spec.id, payload));
            for (key, value) in expected {
                assert_eq!(stack.get(key), Some(&value), "variable {key}");
            }
        }
    }
}
