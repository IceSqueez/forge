use std::collections::BTreeMap;

use forge_platform_core::{
    QuickAction, QuickActionAccent, QuickActionField, QuickActionGroup, QuickActions,
};
use forge_types::{MessageCode, Variant};

use crate::client::VTubeClient;
use crate::vocabulary::option_lists::{
    EXPRESSION_LIST, HOTKEY_LIST, ITEM_FILE_LIST, ITEM_INSTANCE_LIST, MODEL_LIST,
};
use crate::vocabulary::{config_keys, labels, sub_action_ids};

const EXPRESSION_FIELD: &str = config_keys::EXPRESSION_FILE;
const HOTKEY_FIELD: &str = config_keys::HOTKEY_ID;
const ITEM_FILE_FIELD: &str = config_keys::FILE_NAME;
const ITEM_INSTANCE_FIELD: &str = config_keys::ITEM_INSTANCE_ID;
const MODEL_FIELD: &str = config_keys::MODEL_ID;

fn config(pairs: impl IntoIterator<Item = (&'static str, Variant)>) -> BTreeMap<String, Variant> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

#[derive(Clone, Copy)]
enum Group {
    Expressions,
    HotkeysAnimation,
    Items,
    ModelScene,
}

impl Group {
    fn badge(self) -> QuickActionGroup {
        let (label, icon, accent) = match self {
            Self::Expressions => (
                labels::EXPRESSIONS,
                "mood-smile",
                QuickActionAccent::AccentPinkLight,
            ),
            Self::HotkeysAnimation => (
                labels::HOTKEYS_ANIMATION,
                "keyboard",
                QuickActionAccent::Brand,
            ),
            Self::Items => (labels::ITEMS, "confetti", QuickActionAccent::Info),
            Self::ModelScene => (labels::MODEL_SCENE, "user-square", QuickActionAccent::Bits),
        };
        QuickActionGroup::new(label, icon, accent)
    }

    fn action(
        self,
        label: MessageCode,
        icon: &str,
        accent: QuickActionAccent,
        kind_id: &str,
    ) -> QuickAction {
        QuickAction::new(label, icon, accent, kind_id).in_group(self.badge())
    }
}

impl QuickActions for VTubeClient {
    fn actions(&self) -> Vec<QuickAction> {
        let connected = self.connection_state().is_connected();

        vec![
            Group::Expressions
                .action(
                    labels::SET_EXPRESSION,
                    "mood-smile",
                    QuickActionAccent::AccentPinkLight,
                    sub_action_ids::EXPRESSION_SET,
                )
                .enabled_if(connected)
                .with_fields(vec![
                    QuickActionField::option_list(
                        EXPRESSION_FIELD,
                        labels::EXPRESSION,
                        EXPRESSION_LIST,
                    )
                    .required(),
                ]),
            Group::Expressions
                .action(
                    labels::TOGGLE_EXPRESSION,
                    "toggle-left",
                    QuickActionAccent::Warning,
                    sub_action_ids::EXPRESSION_SET,
                )
                .enabled_if(connected)
                .with_config(config([(config_keys::ACTIVE, Variant::Bool(false))]))
                .with_fields(vec![
                    QuickActionField::option_list(
                        EXPRESSION_FIELD,
                        labels::EXPRESSION,
                        EXPRESSION_LIST,
                    )
                    .required(),
                ]),
            Group::Expressions
                .action(
                    labels::RESET_TO_IDLE,
                    "refresh",
                    QuickActionAccent::Info,
                    sub_action_ids::RESET_TO_IDLE,
                )
                .enabled_if(connected),
            Group::HotkeysAnimation
                .action(
                    labels::TRIGGER_HOTKEY,
                    "keyboard",
                    QuickActionAccent::Brand,
                    sub_action_ids::HOTKEY_TRIGGER,
                )
                .enabled_if(connected)
                .with_fields(vec![
                    QuickActionField::option_list(HOTKEY_FIELD, labels::HOTKEY, HOTKEY_LIST)
                        .required(),
                ]),
            Group::HotkeysAnimation
                .action(
                    labels::PLAY_ANIMATION,
                    "run",
                    QuickActionAccent::Success,
                    sub_action_ids::HOTKEY_TRIGGER,
                )
                .enabled_if(connected)
                .with_fields(vec![
                    QuickActionField::option_list(HOTKEY_FIELD, labels::HOTKEY, HOTKEY_LIST)
                        .required(),
                ]),
            Group::Items
                .action(
                    labels::THROW_ITEM,
                    "photo",
                    QuickActionAccent::Info,
                    sub_action_ids::ITEM_THROW,
                )
                .enabled_if(connected)
                .with_fields(vec![
                    QuickActionField::option_list(
                        ITEM_FILE_FIELD,
                        labels::ITEM_FILE,
                        ITEM_FILE_LIST,
                    )
                    .required(),
                ]),
            Group::Items
                .action(
                    labels::PIN_ITEM_TO_MODEL,
                    "pin",
                    QuickActionAccent::Warning,
                    sub_action_ids::ITEM_PIN,
                )
                .enabled_if(connected)
                .with_fields(vec![
                    QuickActionField::option_list(
                        ITEM_INSTANCE_FIELD,
                        labels::ITEM,
                        ITEM_INSTANCE_LIST,
                    )
                    .required(),
                ]),
            Group::Items
                .action(
                    labels::LOAD_ITEM,
                    "plus",
                    QuickActionAccent::Success,
                    sub_action_ids::ITEM_LOAD,
                )
                .enabled_if(connected)
                .with_fields(vec![
                    QuickActionField::option_list(
                        ITEM_FILE_FIELD,
                        labels::ITEM_FILE,
                        ITEM_FILE_LIST,
                    )
                    .required(),
                ]),
            Group::Items
                .action(
                    labels::REMOVE_ALL_ITEMS,
                    "trash",
                    QuickActionAccent::Danger,
                    sub_action_ids::ITEM_UNLOAD_ALL,
                )
                .enabled_if(connected)
                .destructive_if(true),
            Group::ModelScene
                .action(
                    labels::LOAD_MODEL,
                    "user-square",
                    QuickActionAccent::Bits,
                    sub_action_ids::MODEL_LOAD,
                )
                .enabled_if(connected)
                .with_fields(vec![
                    QuickActionField::option_list(MODEL_FIELD, labels::MODEL, MODEL_LIST)
                        .required(),
                ]),
            Group::ModelScene
                .action(
                    labels::MOVE_SCALE_MODEL,
                    "arrows-move",
                    QuickActionAccent::Info,
                    sub_action_ids::MODEL_MOVE,
                )
                .enabled_if(connected)
                .with_config(config([
                    (config_keys::X, Variant::Float(0.0)),
                    (config_keys::Y, Variant::Float(0.0)),
                    (config_keys::ROTATION, Variant::Float(0.0)),
                    (config_keys::SIZE, Variant::Float(0.0)),
                    (config_keys::DURATION, Variant::Float(0.3)),
                ])),
            Group::ModelScene
                .action(
                    labels::COLOR_TINT_OVERLAY,
                    "color-swatch",
                    QuickActionAccent::Warning,
                    sub_action_ids::MODEL_TINT,
                )
                .enabled_if(connected)
                .with_config(config([
                    (config_keys::COLOR_R, Variant::Int(203)),
                    (config_keys::COLOR_G, Variant::Int(166)),
                    (config_keys::COLOR_B, Variant::Int(247)),
                ])),
            Group::ModelScene
                .action(
                    labels::TOGGLE_PHYSICS,
                    "wind",
                    QuickActionAccent::Success,
                    sub_action_ids::MODEL_SET_PHYSICS,
                )
                .enabled_if(connected)
                .with_fields(vec![QuickActionField::toggle(
                    config_keys::ENABLED,
                    labels::ENABLED,
                    true,
                )]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use forge_platform_core::BuiltinOptionSource;
    use forge_registry::SubActionRegistry;

    use super::*;
    use crate::client::tests::stopped_client;
    use crate::runners::register_vtube_sub_actions;
    use crate::runners::test_support::MockSink;
    use crate::sink::VTubeSink;
    use forge_platform_core::{
        QuickActionChoiceSource, QuickActionFieldKind, QuickActionFieldValue,
    };
    use forge_types::UserText;

    async fn roster() -> Vec<QuickAction> {
        stopped_client().await.actions()
    }

    async fn row(label: MessageCode) -> QuickAction {
        roster()
            .await
            .into_iter()
            .find(|a| a.label == UserText::from(label.clone()))
            .unwrap_or_else(|| panic!("roster is missing the '{label}' row"))
    }

    fn starts_blank(field: &QuickActionField) -> bool {
        match &field.default {
            None => true,
            Some(QuickActionFieldValue::Text(text)) => text.is_empty(),
            Some(_) => false,
        }
    }

    fn supplied_values(action: &QuickAction) -> BTreeMap<String, QuickActionFieldValue> {
        action
            .fields
            .iter()
            .filter(|field| starts_blank(field))
            .map(|field| {
                (
                    field.key.clone(),
                    QuickActionFieldValue::Text("supplied".to_owned()),
                )
            })
            .collect()
    }

    fn option_list_fields(action: &QuickAction) -> Vec<(String, String, bool)> {
        action
            .fields
            .iter()
            .filter_map(|f| match &f.kind {
                QuickActionFieldKind::Choice(QuickActionChoiceSource::OptionList(list)) => {
                    Some((f.key.clone(), list.as_str().to_owned(), f.required))
                }
                _ => None,
            })
            .collect()
    }

    fn registry() -> SubActionRegistry {
        let mut reg = SubActionRegistry::new();
        register_vtube_sub_actions(&mut reg, Arc::new(MockSink::new()) as Arc<dyn VTubeSink>)
            .unwrap();
        reg
    }

    mod roster {
        use super::*;

        #[tokio::test]
        async fn presets_active_off_only_on_toggle_expression() {
            let set = row(labels::SET_EXPRESSION).await;
            let toggle = row(labels::TOGGLE_EXPRESSION).await;

            assert_eq!(
                set.subaction_template.kind_id,
                toggle.subaction_template.kind_id
            );
            assert_eq!(set.subaction_template.config.get("active"), None);
            assert_eq!(
                toggle.subaction_template.config.get("active"),
                Some(&Variant::Bool(false))
            );
        }

        #[tokio::test]
        async fn marks_only_remove_all_items_destructive() {
            let destructive: BTreeSet<String> = roster()
                .await
                .into_iter()
                .filter(|a| a.destructive)
                .map(|a| a.label.code_or_text())
                .collect();

            assert_eq!(
                destructive,
                BTreeSet::from([labels::REMOVE_ALL_ITEMS.to_string()])
            );
        }

        #[tokio::test]
        async fn disables_every_action_when_disconnected() {
            for action in roster().await {
                assert!(
                    !action.enabled,
                    "{} must be disabled when disconnected",
                    action.label.code_or_text()
                );
            }
        }

        #[tokio::test]
        async fn shows_only_catalogued_codes() {
            use crate::vocabulary::messages::VTUBE_MESSAGES;
            use forge_platform_core::BuiltinContent;
            use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

            let client = stopped_client().await;
            let emitted = emitted_codes(&serde_json::json!((client.actions(), client.sections())));

            assert!(!emitted.is_empty());
            assert_eq!(
                uncatalogued(&emitted, &[VTUBE_MESSAGES, forge_types::COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }

    mod merged_config {
        use super::*;

        #[tokio::test]
        async fn passes_runner_validation_once_blank_fields_filled() {
            let reg = registry();
            for action in &roster().await {
                let runner = reg.get(&action.subaction_template.kind_id).unwrap();
                let step = action.merge_config(&supplied_values(action));
                let verdict = runner.validate_config(&step.config);
                assert!(
                    verdict.is_ok(),
                    "{} merges a config its runner rejects: {verdict:?}",
                    action.label.code_or_text(),
                );
            }
        }

        #[tokio::test]
        async fn rejects_blank_required_field_on_its_own_key() {
            let reg = registry();
            for action in &roster().await {
                let runner = reg.get(&action.subaction_template.kind_id).unwrap();
                for field in action
                    .fields
                    .iter()
                    .filter(|f| f.required && starts_blank(f))
                {
                    let mut values = supplied_values(action);
                    values.remove(&field.key);
                    let rejected = runner
                        .validate_config(&action.merge_config(&values).config)
                        .err()
                        .and_then(|error| error.into_config_problem().field);
                    assert_eq!(
                        rejected.as_deref(),
                        Some(field.key.as_str()),
                        "{}: blank {:?} was not rejected",
                        action.label.code_or_text(),
                        field.key,
                    );
                }
            }
        }

        #[tokio::test]
        async fn uses_only_keys_target_runner_reads() {
            let reg = registry();
            for action in &roster().await {
                let kind_id = &action.subaction_template.kind_id;
                let runner = reg.get(kind_id).unwrap_or_else(|| {
                    panic!(
                        "{} targets unregistered {kind_id}",
                        action.label.code_or_text()
                    )
                });
                let known: BTreeSet<String> = runner
                    .default_config()
                    .into_keys()
                    .chain(runner.config_fields().iter().map(|f| f.key().to_owned()))
                    .collect();
                let keys = action
                    .subaction_template
                    .config
                    .keys()
                    .chain(action.fields.iter().map(|f| &f.key));
                for key in keys {
                    assert!(
                        known.contains(key),
                        "{}: key {key:?} is not read by {kind_id}",
                        action.label.code_or_text(),
                    );
                }
            }
        }
    }

    mod picker_fields {
        use super::*;

        #[tokio::test]
        async fn read_option_list_matching_runner_key() {
            let expected = [
                (labels::SET_EXPRESSION, "expression_file", EXPRESSION_LIST),
                (
                    labels::TOGGLE_EXPRESSION,
                    "expression_file",
                    EXPRESSION_LIST,
                ),
                (labels::TRIGGER_HOTKEY, "hotkey_id", HOTKEY_LIST),
                (labels::PLAY_ANIMATION, "hotkey_id", HOTKEY_LIST),
                (labels::THROW_ITEM, "file_name", ITEM_FILE_LIST),
                (
                    labels::PIN_ITEM_TO_MODEL,
                    "item_instance_id",
                    ITEM_INSTANCE_LIST,
                ),
                (labels::LOAD_ITEM, "file_name", ITEM_FILE_LIST),
                (labels::LOAD_MODEL, "model_id", MODEL_LIST),
            ];
            let actual: BTreeMap<String, Vec<(String, String, bool)>> = roster()
                .await
                .iter()
                .map(|a| (a.label.code_or_text(), option_list_fields(a)))
                .filter(|(_, fields)| !fields.is_empty())
                .collect();
            let expected: BTreeMap<String, Vec<(String, String, bool)>> = expected
                .into_iter()
                .map(|(label, key, list)| {
                    (
                        label.to_string(),
                        vec![(key.to_owned(), list.to_owned(), true)],
                    )
                })
                .collect();
            assert_eq!(actual, expected);
        }

        #[tokio::test]
        async fn read_only_declared_option_lists() {
            let client = stopped_client().await;
            let declared: BTreeSet<String> = client
                .option_lists()
                .into_iter()
                .map(|m| m.id.as_str().to_owned())
                .collect();
            for action in &client.actions() {
                for (key, list, _) in option_list_fields(action) {
                    assert!(
                        declared.contains(&list),
                        "{}: field {key:?} reads undeclared list {list:?}",
                        action.label.code_or_text(),
                    );
                }
            }
        }
    }
}
