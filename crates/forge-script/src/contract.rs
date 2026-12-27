use crate::error::ScriptError;
use std::collections::BTreeMap;

use forge_types::{
    ArgStack, COMMAND_ARGS_VARIABLE, COMMAND_NAME_VARIABLE, COMMAND_TAIL_VARIABLE, ScriptContract,
    ScriptInput, Variant, VariantKind,
};

use crate::convert::variant_to_dynamic;

const COMMAND_SCRIPT_VARIABLE: &str = "command";
const COMMAND_MEMBERS: [(&str, &str); 3] = [
    ("name", COMMAND_NAME_VARIABLE),
    ("args", COMMAND_ARGS_VARIABLE),
    ("tail", COMMAND_TAIL_VARIABLE),
];
const ARGUMENTS_INPUT: &str = "args";

pub fn inert_annotation_lines(source: &str) -> Vec<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, raw)| {
            let trimmed = raw.trim();
            trimmed.strip_prefix("//").is_some_and(|rest| {
                let directive = rest.trim_start_matches('/').trim_start();
                directive.starts_with("@input") || directive.starts_with("@return")
            })
        })
        .map(|(index, _)| index)
        .collect()
}

pub(crate) fn build_scope_for_contract(
    contract: &ScriptContract,
    arg_stack: &ArgStack,
) -> Result<rhai::Scope<'static>, ScriptError> {
    let mut scope = rhai::Scope::new();
    if let Some(command) = command_of(arg_stack) {
        scope.push_dynamic(COMMAND_SCRIPT_VARIABLE, variant_to_dynamic(command));
    }
    for input in &contract.inputs {
        let value = arg_stack
            .get(&input.name)
            .or_else(|| command_arguments_for(input, arg_stack))
            .ok_or_else(|| ScriptError::MissingInput {
                name: input.name.clone(),
            })?;
        let actual_kind = VariantKind::from_variant(value);
        if actual_kind != input.kind {
            return Err(ScriptError::InputTypeMismatch {
                name: input.name.clone(),
                expected: input.kind,
                got: actual_kind,
            });
        }
        scope.push_dynamic(input.name.clone(), variant_to_dynamic(value.clone()));
    }
    Ok(scope)
}

fn command_of(arg_stack: &ArgStack) -> Option<Variant> {
    let members: BTreeMap<String, Variant> = COMMAND_MEMBERS
        .into_iter()
        .filter_map(|(member, variable)| {
            Some((member.to_owned(), arg_stack.get(variable)?.clone()))
        })
        .collect();
    (!members.is_empty()).then_some(Variant::Object(members))
}

fn command_arguments_for<'s>(input: &ScriptInput, arg_stack: &'s ArgStack) -> Option<&'s Variant> {
    if input.name != ARGUMENTS_INPUT {
        return None;
    }
    match input.kind {
        VariantKind::Array => arg_stack.get(COMMAND_ARGS_VARIABLE),
        VariantKind::String => arg_stack.get(COMMAND_TAIL_VARIABLE),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{ArgStack, ScriptInput, Variant, VariantKind};
    use rstest::rstest;

    use super::*;

    mod inert_annotation_lines {
        use super::*;

        #[rstest]
        #[case::empty_source("", vec![])]
        #[case::plain_code("let x = 1;", vec![])]
        #[case::input_directive("// @input n: Int", vec![0])]
        #[case::return_directive("// @return String", vec![0])]
        #[case::doc_comment_with_extra_space("///  @input n: Int", vec![0])]
        #[case::no_space_after_slashes("//@return String", vec![0])]
        #[case::indented_comment("\t    // @input n: Int", vec![0])]
        #[case::directive_mid_comment("// see @input docs", vec![])]
        #[case::directive_inside_string_literal("let y = \"// @input n: Int\";", vec![])]
        #[case::block_comment("/* @input n: Int */", vec![])]
        #[case::mixed_lines(
            "let a = 1;\n// @input n: Int\n// plain note\nlet b = 2;\n/// @return String",
            vec![1, 4]
        )]
        fn selects_only_comments_whose_body_opens_with_directive(
            #[case] source: &str,
            #[case] expected: Vec<usize>,
        ) {
            assert_eq!(inert_annotation_lines(source), expected);
        }

        #[test]
        fn scans_past_fiftieth_line() {
            let source = format!("{}// @input late: Int", "let x = 1;\n".repeat(80));
            assert_eq!(inert_annotation_lines(&source), vec![80]);
        }
    }

    fn command_stack() -> ArgStack {
        ArgStack::new()
            .set(
                COMMAND_ARGS_VARIABLE.to_owned(),
                Variant::Array(vec![
                    Variant::String("alice".into()),
                    Variant::String("bob".into()),
                ]),
            )
            .set(
                COMMAND_TAIL_VARIABLE.to_owned(),
                Variant::String("alice bob".into()),
            )
            .set(
                COMMAND_NAME_VARIABLE.to_owned(),
                Variant::String("so".into()),
            )
    }

    fn evaluated(contract: &ScriptContract, stack: &ArgStack, body: &str) -> Option<Variant> {
        let engine = crate::Engine::new(crate::EngineSetup {
            config: crate::EngineConfig {
                wall_time_ms: 30_000,
                ..crate::EngineConfig::default()
            },
            ..crate::EngineSetup::default()
        });
        let mut scope = build_scope_for_contract(contract, stack).unwrap();
        engine
            .eval_script_with_scope_as_variant(body, &mut scope)
            .unwrap()
    }

    fn arguments_input(kind: VariantKind) -> ScriptContract {
        ScriptContract {
            inputs: vec![ScriptInput {
                name: ARGUMENTS_INPUT.to_owned(),
                kind,
            }],
            returns: None,
        }
    }

    fn single_input(name: &str, kind: VariantKind) -> ScriptContract {
        ScriptContract {
            inputs: vec![ScriptInput {
                name: name.into(),
                kind,
            }],
            returns: None,
        }
    }

    mod build_scope {
        use super::*;

        #[test]
        fn adds_matching_string_input() {
            let stack = ArgStack::new().set("user".into(), Variant::String("alice".into()));
            let scope =
                build_scope_for_contract(&single_input("user", VariantKind::String), &stack)
                    .unwrap();
            let val = scope.get_value::<rhai::ImmutableString>("user").unwrap();
            assert_eq!(val.as_str(), "alice");
        }

        #[test]
        fn rejects_input_of_wrong_kind() {
            let stack = ArgStack::new().set("count".into(), Variant::String("not-an-int".into()));
            let err = build_scope_for_contract(&single_input("count", VariantKind::Int), &stack)
                .unwrap_err();
            assert!(matches!(
                err,
                ScriptError::InputTypeMismatch {
                    ref name,
                    expected: VariantKind::Int,
                    got: VariantKind::String,
                } if name == "count"
            ));
        }

        #[test]
        fn rejects_missing_input() {
            let err = build_scope_for_contract(
                &single_input("missing", VariantKind::Int),
                &ArgStack::new(),
            )
            .unwrap_err();
            assert!(matches!(
                err,
                ScriptError::MissingInput { ref name } if name == "missing"
            ));
        }

        #[test]
        fn adds_nothing_when_stack_has_no_command() {
            let stack = ArgStack::new().set("user".into(), Variant::String("alice".into()));

            let scope = build_scope_for_contract(&ScriptContract::default(), &stack).unwrap();

            assert!(scope.is_empty());
        }

        #[rstest]
        #[case::tail("command.tail", Variant::String("alice bob".into()))]
        #[case::name("command.name", Variant::String("so".into()))]
        #[case::indexed_arg("command.args[1]", Variant::String("bob".into()))]
        #[case::arg_count("command.args.len()", Variant::Int(2))]
        fn exposes_command_members_without_declared_input(
            #[case] body: &str,
            #[case] expected: Variant,
        ) {
            assert_eq!(
                evaluated(&ScriptContract::default(), &command_stack(), body),
                Some(expected)
            );
        }

        #[rstest]
        #[case::string(VariantKind::String, "args", Variant::String("alice bob".into()))]
        #[case::array(VariantKind::Array, "args[0]", Variant::String("alice".into()))]
        fn arguments_input_reads_command_value_of_its_declared_kind(
            #[case] kind: VariantKind,
            #[case] body: &str,
            #[case] expected: Variant,
        ) {
            assert_eq!(
                evaluated(&arguments_input(kind), &command_stack(), body),
                Some(expected)
            );
        }

        #[test]
        fn arguments_input_prefers_variable_of_that_exact_name() {
            let stack = command_stack().set(
                ARGUMENTS_INPUT.to_owned(),
                Variant::String("own value".into()),
            );

            assert_eq!(
                evaluated(&arguments_input(VariantKind::String), &stack, "args"),
                Some(Variant::String("own value".into()))
            );
        }

        #[rstest]
        #[case::other_kind(arguments_input(VariantKind::Int))]
        #[case::other_name(single_input("tail", VariantKind::String))]
        fn arguments_input_stays_missing_when_contract_does_not_match_it(
            #[case] contract: ScriptContract,
        ) {
            assert!(matches!(
                build_scope_for_contract(&contract, &command_stack()),
                Err(ScriptError::MissingInput { .. })
            ));
        }
    }
}
