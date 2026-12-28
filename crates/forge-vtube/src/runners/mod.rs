pub(crate) mod choices;
mod expression_set;
mod fields;
mod hold_registry;
mod hotkey_trigger;
mod item_load;
mod item_move;
mod item_pin;
mod item_throw;
mod item_unload_all;
mod lookup;
mod model_load;
mod model_move;
mod model_set_physics;
mod model_tint;
mod param_set;
mod reset_to_idle;
mod step_failure;
#[cfg(test)]
pub(crate) mod test_support;

use std::sync::Arc;

use forge_registry::{RegistryError, SubActionRegistry};

use hold_registry::HoldRegistry;

pub(crate) use expression_set::ExpressionSetRunner;
pub(crate) use hotkey_trigger::HotkeyTriggerRunner;
pub(crate) use item_load::ItemLoadRunner;
pub(crate) use item_move::ItemMoveRunner;
pub(crate) use item_pin::ItemPinRunner;
pub(crate) use item_throw::ItemThrowRunner;
pub(crate) use item_unload_all::ItemUnloadAllRunner;
pub(crate) use lookup::{LookupKind, LookupRunner};
pub(crate) use model_load::ModelLoadRunner;
pub(crate) use model_move::ModelMoveRunner;
pub(crate) use model_set_physics::ModelSetPhysicsRunner;
pub(crate) use model_tint::ModelTintRunner;
pub(crate) use param_set::ParamSetRunner;
pub(crate) use reset_to_idle::ResetToIdleRunner;

use crate::sink::VTubeSink;

pub fn register_vtube_sub_actions(
    reg: &mut SubActionRegistry,
    sink: Arc<dyn VTubeSink>,
) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::VTUBE_INTEGRATION.id);
    let holds = Arc::new(HoldRegistry::new());
    reg.register(Box::new(HotkeyTriggerRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ExpressionSetRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ParamSetRunner::new(
        Arc::clone(&sink),
        Arc::clone(&holds),
    )))?;
    reg.register(Box::new(ModelLoadRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ResetToIdleRunner::new(Arc::clone(&sink), holds)))?;
    reg.register(Box::new(ModelMoveRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ItemMoveRunner::new(Arc::clone(&sink))))?;
    for kind in LookupKind::ALL {
        reg.register(Box::new(LookupRunner::new(kind, Arc::clone(&sink))))?;
    }
    reg.register(Box::new(ItemPinRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ItemLoadRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ItemUnloadAllRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ItemThrowRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ModelTintRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(ModelSetPhysicsRunner::new(sink)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_registry::{ConfigProblem, ConfigReason};
    use rstest::rstest;

    use super::*;
    use crate::runners::test_support::{MockSink, make_ctx, rejected_field};
    use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, Variant};

    fn registry_with(sink: &Arc<MockSink>) -> SubActionRegistry {
        let mut reg = SubActionRegistry::new();
        register_vtube_sub_actions(&mut reg, Arc::clone(sink) as Arc<dyn VTubeSink>).unwrap();
        reg
    }

    fn registry() -> SubActionRegistry {
        registry_with(&Arc::new(MockSink::new()))
    }

    fn text_config(pairs: &[(&str, &str)]) -> SubActionConfig {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Variant::String((*v).to_owned())))
            .collect()
    }

    async fn run(
        reg: &SubActionRegistry,
        kind_id: &str,
        config: &SubActionConfig,
        stack: &ArgStack,
    ) -> (SubActionOutcome, Option<ArgStack>) {
        let (telemetry, out) = reg
            .get(kind_id)
            .unwrap_or_else(|| panic!("missing runner: {kind_id}"))
            .execute(config, &make_ctx(stack))
            .await;
        (telemetry.outcome, out)
    }

    mod register_vtube_sub_actions {
        use super::*;

        #[test]
        fn registers_every_runner_id() {
            let reg = registry();
            for id in &[
                "vtube.hotkey.trigger",
                "vtube.expression.set",
                "vtube.param.set",
                "vtube.model.load",
                "vtube.expressions.reset",
                "vtube.model.move",
                "vtube.model.tint",
                "vtube.model.set_physics",
                "vtube.item.move",
                "vtube.item.pin",
                "vtube.item.load",
                "vtube.item.throw",
                "vtube.item.unload_all",
                "vtube.lookup.current_model",
                "vtube.lookup.hotkeys",
                "vtube.lookup.expressions",
                "vtube.lookup.parameters",
                "vtube.lookup.items",
            ] {
                assert!(reg.get(id).is_some(), "missing runner: {id}");
            }
        }
    }

    mod required_fields {
        use super::*;

        #[rstest]
        #[case::item_move("vtube.item.move", &[("item_instance_id", "item-1")])]
        #[case::param_set("vtube.param.set", &[("param_id", "MyParam"), ("value", "0.5")])]
        fn accept_filled_config(#[case] kind_id: &str, #[case] pairs: &[(&str, &str)]) {
            let reg = registry();
            let runner = reg.get(kind_id).unwrap();
            let result = runner.validate_config(&text_config(pairs));
            assert!(result.is_ok(), "{result:?}");
        }

        #[rstest]
        #[case::item_load("vtube.item.load")]
        #[case::item_move("vtube.item.move")]
        #[case::item_pin("vtube.item.pin")]
        #[case::item_throw("vtube.item.throw")]
        #[tokio::test]
        async fn fail_without_sink_call_when_blank(#[case] kind_id: &str) {
            let sink = Arc::new(MockSink::new());
            let reg = registry_with(&sink);
            let config = reg.get(kind_id).unwrap().default_config();

            let (outcome, _) = run(&reg, kind_id, &config, &ArgStack::new()).await;

            assert!(
                matches!(outcome, SubActionOutcome::Failed(_)),
                "{outcome:?}"
            );
            assert!(!sink.was_called());
        }
    }

    mod single_text_runners {
        use super::*;

        #[rstest]
        #[case::hotkey_trigger("vtube.hotkey.trigger", "hotkey_id", "trigger_hotkey")]
        #[case::expression_set("vtube.expression.set", "expression_file", "set_expression")]
        #[case::model_load("vtube.model.load", "model_id", "load_model")]
        #[tokio::test]
        async fn forward_interpolated_value(
            #[case] kind_id: &str,
            #[case] key: &str,
            #[case] method: &str,
        ) {
            let sink = Arc::new(MockSink::new());
            let reg = registry_with(&sink);
            let stack = ArgStack::new().set("v".to_owned(), Variant::String("resolved".to_owned()));

            run(&reg, kind_id, &text_config(&[(key, "%v%")]), &stack).await;

            assert_eq!(
                sink.strings_sent_to(method),
                Some(vec!["resolved".to_owned()])
            );
        }
    }

    mod sink_errors {
        use super::*;

        #[rstest]
        #[case::hotkey_trigger("vtube.hotkey.trigger", &[("hotkey_id", "hk-bad")])]
        #[case::item_load("vtube.item.load", &[("file_name", "crown.png")])]
        #[case::item_move("vtube.item.move", &[("item_instance_id", "item-1"), ("size", "0.3")])]
        #[case::item_pin("vtube.item.pin", &[("item_instance_id", "item-1")])]
        #[case::item_throw("vtube.item.throw", &[("file_name", "crown.png")])]
        #[case::item_unload_all("vtube.item.unload_all", &[])]
        #[case::model_set_physics("vtube.model.set_physics", &[])]
        #[case::model_tint("vtube.model.tint", &[])]
        #[case::expressions_reset("vtube.expressions.reset", &[])]
        #[case::lookup_current_model("vtube.lookup.current_model", &[])]
        #[case::lookup_hotkeys("vtube.lookup.hotkeys", &[])]
        #[case::lookup_expressions("vtube.lookup.expressions", &[])]
        #[case::lookup_parameters("vtube.lookup.parameters", &[])]
        #[case::lookup_items("vtube.lookup.items", &[])]
        #[tokio::test]
        async fn fail_step_without_outputs(#[case] kind_id: &str, #[case] pairs: &[(&str, &str)]) {
            let reg = registry_with(&Arc::new(MockSink::failing()));

            let (outcome, out) = run(&reg, kind_id, &text_config(pairs), &ArgStack::new()).await;

            assert!(
                matches!(outcome, SubActionOutcome::Failed(_)),
                "{outcome:?}"
            );
            assert!(out.is_none());
        }
    }

    mod numeric_fields {
        use super::*;

        struct NumericField {
            kind_id: &'static str,
            base: &'static [(&'static str, &'static str)],
            key: &'static str,
            method: &'static str,
            arg: usize,
        }

        const PARAM_SET_VALUE: NumericField = NumericField {
            kind_id: "vtube.param.set",
            base: &[("param_id", "MouthSmile")],
            key: "value",
            method: "set_param",
            arg: 0,
        };
        const MODEL_MOVE_ROTATION: NumericField = NumericField {
            kind_id: "vtube.model.move",
            base: &[],
            key: "rotation",
            method: "move_model",
            arg: 2,
        };
        const ITEM_MOVE_SIZE: NumericField = NumericField {
            kind_id: "vtube.item.move",
            base: &[("item_instance_id", "inst-1")],
            key: "size",
            method: "move_item",
            arg: 2,
        };
        const ITEM_LOAD_ROTATION: NumericField = NumericField {
            kind_id: "vtube.item.load",
            base: &[("file_name", "crown.png")],
            key: "rotation",
            method: "load_item",
            arg: 3,
        };
        const ITEM_LOAD_ORDER: NumericField = NumericField {
            kind_id: "vtube.item.load",
            base: &[("file_name", "crown.png")],
            key: "order",
            method: "load_item",
            arg: 5,
        };
        const ITEM_THROW_DURATION: NumericField = NumericField {
            kind_id: "vtube.item.throw",
            base: &[("file_name", "crown.png")],
            key: "duration",
            method: "move_item",
            arg: 5,
        };
        const ITEM_PIN_SIZE: NumericField = NumericField {
            kind_id: "vtube.item.pin",
            base: &[("item_instance_id", "inst-1")],
            key: "size",
            method: "pin_item",
            arg: 1,
        };
        const MODEL_SET_PHYSICS_DURATION: NumericField = NumericField {
            kind_id: "vtube.model.set_physics",
            base: &[],
            key: "duration",
            method: "set_physics_override",
            arg: 1,
        };
        const MODEL_TINT_MIX: NumericField = NumericField {
            kind_id: "vtube.model.tint",
            base: &[],
            key: "mix_with_scene_lighting",
            method: "tint_all_art_meshes",
            arg: 4,
        };
        const MODEL_TINT_RED: NumericField = NumericField {
            kind_id: "vtube.model.tint",
            base: &[],
            key: "color_r",
            method: "tint_all_art_meshes",
            arg: 0,
        };

        struct Run {
            outcome: SubActionOutcome,
            sent: Option<Option<f64>>,
            called: bool,
        }

        async fn run_with_text(field: &NumericField, text: &str) -> Run {
            let sink = Arc::new(MockSink::new());
            let reg = registry_with(&sink);
            let mut config = text_config(field.base);
            config.insert(field.key.to_owned(), Variant::String(text.to_owned()));

            let (outcome, _) = run(&reg, field.kind_id, &config, &ArgStack::new()).await;

            Run {
                outcome,
                sent: sink
                    .numbers_sent_to(field.method)
                    .map(|args| args[field.arg]),
                called: sink.was_called(),
            }
        }

        #[rstest]
        #[case::param_set_value(PARAM_SET_VALUE, "0.5", 0.5)]
        #[case::model_move_rotation(MODEL_MOVE_ROTATION, "0.5", 0.5)]
        #[case::item_move_size(ITEM_MOVE_SIZE, "0.5", 0.5)]
        #[case::item_load_rotation(ITEM_LOAD_ROTATION, "0.5", 0.5)]
        #[case::item_load_order(ITEM_LOAD_ORDER, "3", 3.0)]
        #[case::item_throw_duration(ITEM_THROW_DURATION, "0.5", 0.5)]
        #[case::item_pin_size(ITEM_PIN_SIZE, "0.5", 0.5)]
        #[case::model_set_physics_duration(MODEL_SET_PHYSICS_DURATION, "0.5", 0.5)]
        #[case::model_tint_mix(MODEL_TINT_MIX, "0.5", 0.5)]
        #[case::model_tint_red(MODEL_TINT_RED, "128", 128.0)]
        #[tokio::test]
        async fn send_numeric_text_as_number(
            #[case] field: NumericField,
            #[case] text: &str,
            #[case] expected: f64,
        ) {
            let run = run_with_text(&field, text).await;
            assert_eq!(
                (run.outcome, run.sent),
                (SubActionOutcome::Success, Some(Some(expected)))
            );
        }

        #[rstest]
        #[case::param_set_value(PARAM_SET_VALUE)]
        #[case::model_move_rotation(MODEL_MOVE_ROTATION)]
        #[case::item_move_size(ITEM_MOVE_SIZE)]
        #[case::item_load_rotation(ITEM_LOAD_ROTATION)]
        #[case::item_load_order(ITEM_LOAD_ORDER)]
        #[case::item_throw_duration(ITEM_THROW_DURATION)]
        #[case::item_pin_size(ITEM_PIN_SIZE)]
        #[case::model_set_physics_duration(MODEL_SET_PHYSICS_DURATION)]
        #[case::model_tint_mix(MODEL_TINT_MIX)]
        #[case::model_tint_red(MODEL_TINT_RED)]
        #[tokio::test]
        async fn refuse_garbage_on_own_key_without_vts_call(#[case] field: NumericField) {
            let run = run_with_text(&field, "abc").await;
            assert!(
                matches!(&run.outcome, SubActionOutcome::Failed(reason) if rejected_field(reason) == Some(field.key)),
                "{:?}",
                run.outcome
            );
            assert!(!run.called);
        }

        #[rstest]
        #[case::param_set_value(PARAM_SET_VALUE)]
        #[case::model_tint_red(MODEL_TINT_RED)]
        #[tokio::test]
        async fn fail_without_vts_call_when_blank(#[case] field: NumericField) {
            let run = run_with_text(&field, "").await;
            assert!(
                matches!(&run.outcome, SubActionOutcome::Failed(reason) if rejected_field(reason) == Some(field.key)),
                "{:?}",
                run.outcome
            );
            assert!(!run.called);
        }

        #[rstest]
        #[case::model_move_rotation(MODEL_MOVE_ROTATION)]
        #[case::item_move_size(ITEM_MOVE_SIZE)]
        #[tokio::test]
        async fn skip_vts_call_when_blank(#[case] field: NumericField) {
            let run = run_with_text(&field, "").await;
            assert_eq!(
                (run.outcome, run.called),
                (SubActionOutcome::Success, false)
            );
        }

        #[rstest]
        #[case::item_load_rotation(ITEM_LOAD_ROTATION, None)]
        #[case::item_load_order(ITEM_LOAD_ORDER, None)]
        #[case::item_throw_duration(ITEM_THROW_DURATION, Some(0.4))]
        #[case::item_pin_size(ITEM_PIN_SIZE, Some(0.33))]
        #[case::model_set_physics_duration(MODEL_SET_PHYSICS_DURATION, Some(2.0))]
        #[case::model_tint_mix(MODEL_TINT_MIX, None)]
        #[tokio::test]
        async fn send_default_when_blank(
            #[case] field: NumericField,
            #[case] expected: Option<f64>,
        ) {
            let run = run_with_text(&field, "").await;
            assert_eq!(
                (run.outcome, run.sent),
                (SubActionOutcome::Success, Some(expected))
            );
        }
    }

    mod reset_to_idle {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn cancels_running_hold() {
            let sink = Arc::new(MockSink::new());
            let reg = registry_with(&sink);
            let stack = ArgStack::new();
            let hold: SubActionConfig = [
                ("param_id", Variant::String("P".to_owned())),
                ("value", Variant::Float(1.0)),
                ("hold_secs", Variant::Float(10.0)),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();

            run(&reg, "vtube.param.set", &hold, &stack).await;
            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
            run(
                &reg,
                "vtube.expressions.reset",
                &SubActionConfig::new(),
                &stack,
            )
            .await;
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;

            assert_eq!(
                sink.methods_called(),
                [vec!["set_param"; 3], vec!["deactivate_all_expressions"]].concat(),
                "the hold kept injecting after the reset"
            );
        }
    }

    mod stack_runners {
        use super::*;

        async fn returned_stacks() -> BTreeMap<String, ArgStack> {
            let reg = registry();
            let seed =
                ArgStack::new().set("earlier".to_owned(), Variant::String("kept".to_owned()));
            let mut stacks = BTreeMap::new();
            for runner in reg.all() {
                let mut config = runner.default_config();
                config.insert(
                    "file_name".to_owned(),
                    Variant::String("prop.png".to_owned()),
                );
                let (_, stack) = runner.execute(&config, &make_ctx(&seed)).await;
                if let Some(stack) = stack {
                    stacks.insert(runner.id().to_owned(), stack);
                }
            }
            stacks
        }

        #[tokio::test]
        async fn keep_earlier_variables() {
            for (id, stack) in returned_stacks().await {
                assert_eq!(
                    stack.get("earlier"),
                    Some(&Variant::String("kept".to_owned())),
                    "{id} dropped an earlier variable",
                );
            }
        }

        #[tokio::test]
        async fn add_outputs() {
            for (id, stack) in returned_stacks().await {
                assert!(stack.snapshot().len() > 1, "{id} returned no outputs");
            }
        }

        #[tokio::test]
        async fn are_lookup_item_load_item_throw() {
            let ids: BTreeSet<String> = returned_stacks().await.into_keys().collect();
            assert_eq!(
                ids,
                [
                    "vtube.lookup.parameters",
                    "vtube.lookup.items",
                    "vtube.item.throw",
                    "vtube.item.load",
                    "vtube.lookup.current_model",
                    "vtube.lookup.expressions",
                    "vtube.lookup.hotkeys",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect::<BTreeSet<String>>(),
            );
        }
    }

    mod default_config {
        use super::*;

        #[test]
        fn matches_stored_format_for_every_runner() {
            let reg = registry();
            let actual: BTreeMap<String, serde_json::Value> = reg
                .all()
                .map(|runner| {
                    (
                        runner.id().to_owned(),
                        serde_json::to_value(runner.default_config()).unwrap(),
                    )
                })
                .collect();
            let expected: BTreeMap<String, serde_json::Value> = [
                (
            "vtube.expression.set",
            r#"{"active":{"type":"bool","value":true},"expression_file":{"type":"string","value":""}}"#
        ),
                (
            "vtube.hotkey.trigger",
            r#"{"hotkey_id":{"type":"string","value":""}}"#
        ),
                (
            "vtube.item.load",
            r#"{"file_name":{"type":"string","value":""},"unload_on_disconnect":{"type":"bool","value":true}}"#
        ),
                (
            "vtube.item.move",
            r#"{"fade_mode":{"type":"string","value":"linear"},"item_instance_id":{"type":"string","value":""}}"#
        ),
                (
            "vtube.item.pin",
            r#"{"angle_relative_to":{"type":"string","value":"RelativeToModel"},"item_instance_id":{"type":"string","value":""},"pin":{"type":"bool","value":true},"size_relative_to":{"type":"string","value":"RelativeToWorld"},"vertex_pin_type":{"type":"string","value":"Center"}}"#
        ),
                ("vtube.item.throw", r#"{"file_name":{"type":"string","value":""}}"#),
                ("vtube.item.unload_all", r#"{}"#),
                ("vtube.lookup.current_model", r#"{}"#),
                ("vtube.lookup.expressions", r#"{}"#),
                ("vtube.lookup.hotkeys", r#"{}"#),
                ("vtube.lookup.items", r#"{}"#),
                ("vtube.lookup.parameters", r#"{}"#),
                ("vtube.model.load", r#"{"model_id":{"type":"string","value":""}}"#),
                ("vtube.model.move", r#"{}"#),
                (
            "vtube.model.set_physics",
            r#"{"enabled":{"type":"bool","value":true}}"#
        ),
                (
            "vtube.model.tint",
            r#"{"color_a":{"type":"int","value":255},"color_b":{"type":"int","value":255},"color_g":{"type":"int","value":255},"color_r":{"type":"int","value":255}}"#
        ),
                (
            "vtube.param.set",
            r#"{"hold_secs":{"type":"float","value":0.0},"param_id":{"type":"string","value":""},"value":{"type":"float","value":0.0}}"#
        ),
                ("vtube.expressions.reset", r#"{}"#),
            ]
            .into_iter()
            .map(|(kind_id, stored): (&str, &str)| {
                (kind_id.to_owned(), serde_json::from_str(stored).unwrap())
            })
            .collect();

            assert_eq!(actual, expected);
        }

        #[test]
        fn fails_validation_only_on_blank_required_name() {
            let reg = registry();
            let incomplete: BTreeMap<String, String> = reg
                .all()
                .filter_map(|runner| {
                    let problem = runner.validate_config(&runner.default_config()).err()?;
                    Some((
                        runner.id().to_owned(),
                        problem.into_config_problem().to_string(),
                    ))
                })
                .collect();
            let expected: BTreeMap<String, String> = [
                ("vtube.expression.set", "expression_file"),
                ("vtube.hotkey.trigger", "hotkey_id"),
                ("vtube.item.load", "file_name"),
                ("vtube.item.move", "item_instance_id"),
                ("vtube.item.pin", "item_instance_id"),
                ("vtube.item.throw", "file_name"),
                ("vtube.model.load", "model_id"),
                ("vtube.param.set", "param_id"),
            ]
            .into_iter()
            .map(|(id, key)| {
                (
                    id.to_owned(),
                    ConfigProblem::field(key, ConfigReason::Required).to_string(),
                )
            })
            .collect();
            assert_eq!(incomplete, expected);
        }
    }
}
