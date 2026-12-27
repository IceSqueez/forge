mod edge_descriptor;

use edge_descriptor::HotkeyEdgeDescriptor;

use forge_events::Event;
use forge_registry::{RegistryError, TriggerRegistry};
use forge_types::{TriggerConfig, UserText, Variant, VerbatimText};

use crate::bindings::row::HotkeyEdge;
use crate::combo::HotkeyCombo;
use crate::vocabulary::{fields, messages};

pub fn register_hotkey_triggers(reg: &mut TriggerRegistry) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::HOTKEY_INTEGRATION.id);
    reg.register(Box::new(HotkeyEdgeDescriptor::new(HotkeyEdge::Press)))?;
    reg.register(Box::new(HotkeyEdgeDescriptor::new(HotkeyEdge::Release)))?;
    Ok(())
}

fn combo_condition(config: &TriggerConfig) -> UserText {
    match config.get(fields::COMBO) {
        Some(Variant::String(combo)) if combo.trim().is_empty() => {
            messages::CONDITION_NO_HOTKEY.into()
        }
        Some(Variant::String(combo)) => VerbatimText::new(combo.as_str()).into(),
        _ => messages::CONDITION_ANY_HOTKEY.into(),
    }
}

fn config_accepts_combo(config: &TriggerConfig, event: &Event) -> bool {
    let Some(Variant::String(configured)) = config.get(fields::COMBO) else {
        return true;
    };
    let event_combo = event
        .payload
        .get(fields::COMBO)
        .and_then(|v| v.as_str())
        .unwrap_or("");
    HotkeyCombo::parse(configured).is_ok_and(|combo| combo.as_str() == event_combo)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn pressed(combo: &str) -> Event {
        Event::new(
            forge_events::EventSource::Hotkey,
            "hotkey.global.pressed",
            serde_json::json!({ "combo": combo }),
        )
    }

    fn configured(combo: &str) -> TriggerConfig {
        TriggerConfig::from([(fields::COMBO.to_owned(), Variant::String(combo.to_owned()))])
    }

    mod registration {
        use super::*;

        #[test]
        fn adds_both_edge_triggers() {
            let mut reg = TriggerRegistry::new();
            register_hotkey_triggers(&mut reg).unwrap();
            for id in ["hotkey.global.pressed", "hotkey.global.released"] {
                assert!(reg.get(id).is_some(), "missing trigger: {id}");
            }
        }
    }

    mod config_accepts_combo {
        use super::*;

        #[rstest]
        #[case::same_spelling("F5", "F5")]
        #[case::lower_case("f5", "F5")]
        #[case::modifier_order("shift+ctrl+1", "Ctrl+Shift+1")]
        #[case::padded(" Ctrl + F5 ", "Ctrl+F5")]
        #[case::modifier_aliases("control+option+a", "Ctrl+Alt+A")]
        fn matches_hand_typed_combo(#[case] config: &str, #[case] event_combo: &str) {
            assert!(config_accepts_combo(
                &configured(config),
                &pressed(event_combo)
            ));
        }

        #[rstest]
        #[case::other_key("f5", "F6")]
        #[case::missing_modifier("Ctrl+F5", "F5")]
        #[case::unparseable("Ctrl+XYZ", "Ctrl+XYZ")]
        #[case::empty("", "")]
        fn rejects_combo(#[case] config: &str, #[case] event_combo: &str) {
            assert!(!config_accepts_combo(
                &configured(config),
                &pressed(event_combo)
            ));
        }
    }
}
