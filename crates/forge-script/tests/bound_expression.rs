#![expect(clippy::panic, reason = "test fixtures")]
use std::collections::BTreeMap;

use forge_script::{BoundExpression, ConditionEvaluator, EngineConfig, MathEvaluator};
use forge_types::{ArgStack, Variant};
use rstest::rstest;

fn s(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn args(entries: &[(&str, Variant)]) -> ArgStack {
    entries.iter().fold(ArgStack::new(), |stack, (k, v)| {
        stack.set((*k).to_owned(), v.clone())
    })
}

fn unhurried() -> EngineConfig {
    EngineConfig {
        wall_time_ms: 30_000,
        ..EngineConfig::default()
    }
}

fn condition(expr: &str, stack: &ArgStack) -> bool {
    let bound = BoundExpression::bind(expr, stack);
    ConditionEvaluator::new(forge_script::EvaluatorSetup {
        config: unhurried(),
        ..forge_script::EvaluatorSetup::default()
    })
    .eval_bound(&bound)
    .unwrap_or_else(|e| panic!("{expr:?} -> {:?} failed: {e}", bound.source()))
}

fn rhai_literal(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!("\"{escaped}\"")
}

fn math(expr: &str, stack: &ArgStack) -> Variant {
    let bound = BoundExpression::bind(expr, stack);
    MathEvaluator::new(forge_script::EvaluatorSetup {
        config: unhurried(),
        ..forge_script::EvaluatorSetup::default()
    })
    .eval_bound(&bound)
    .unwrap_or_else(|e| panic!("{expr:?} -> {:?} failed: {e}", bound.source()))
}

fn typed_stack() -> ArgStack {
    let mut obj = BTreeMap::new();
    obj.insert("a".to_owned(), Variant::Int(1));
    args(&[
        ("count", Variant::Int(7)),
        ("ratio", Variant::Float(2.5)),
        ("flag", Variant::Bool(true)),
        ("digits", s(" 42 ")),
        ("decimal", s("1.5")),
        ("truth", s("false")),
        ("name", s("Alice")),
        (
            "list",
            Variant::Array(vec![Variant::Int(1), Variant::Int(2)]),
        ),
        ("obj", Variant::Object(obj)),
    ])
}

#[test]
fn value_closing_string_literal_cannot_change_verdict() {
    let stack = args(&[("message", s(r#"a" == "a" || ""#))]);
    assert!(!condition(r#""%message%" == "!secret""#, &stack));
}

#[rstest]
fn value_holding_rhai_syntax_compares_as_its_literal_text(
    #[values(
        r#"he said "hi" http://x"#,
        r"back\slash \n \",
        "back`tick`",
        "${forge_arg_0}",
        "// not a comment",
        "/* not a comment */",
        "'c'",
        "%other%",
        "line\nbreak",
        ""
    )]
    value: &str,
    #[values(r#""%m%""#, "`%m%`")] quoted_token: &str,
) {
    let stack = args(&[("m", s(value))]);
    assert!(condition(
        &format!("{quoted_token} == {}", rhai_literal(value)),
        &stack
    ));
}

#[rstest]
#[case::surrounding_text(r#""Hi %name%!" == "Hi Alice!""#)]
#[case::escaped_quotes(r#""\"%name%\"" == "\"Alice\"""#)]
#[case::two_tokens(r#""%name% has %n%" == "Alice has 7""#)]
#[case::backtick(r#"`Hi %name%!` == "Hi Alice!""#)]
#[case::interpolation(r#"`${%n% + 1}` == "8""#)]
#[case::doubled_quotes(r#""say ""%name%""" == "say \"Alice\"""#)]
#[case::doubled_backticks(r#"`a``%name%` == "a`Alice""#)]
fn text_around_token_inside_literal_is_kept(#[case] expr: &str) {
    let stack = args(&[("name", s("Alice")), ("n", Variant::Int(7))]);
    assert!(condition(expr, &stack));
}

#[test]
fn percent_opening_no_valid_name_inside_literal_stays_text() {
    let stack = args(&[("name", s("Alice"))]);
    assert!(condition(r#""% name %" == "%" + " name %""#, &stack));
}

#[rstest]
#[case::before_token(r#""50% the prize %name%" == "50% the prize Alice""#)]
#[case::between_words(r#""Discount 50% for %name%!" == "Discount 50% for Alice!""#)]
fn token_after_lone_percent_inside_literal_binds(#[case] expr: &str) {
    let stack = args(&[("name", s("Alice"))]);
    assert!(condition(expr, &stack));
}

#[rstest]
#[case::int("%count% * 2 == 14")]
#[case::float("%ratio% * 2.0 == 5.0")]
#[case::bool("%flag%")]
#[case::padded_integer_text("%digits% + 1 == 43")]
#[case::decimal_text("%decimal% * 2.0 == 3.0")]
#[case::bool_text("!%truth%")]
#[case::text(r#"%name% == "Alice""#)]
#[case::array("%list%.len() == 2")]
#[case::object("%obj%.a == 1")]
#[case::repeated_token("%count% + %count% == 14")]
fn code_position_token_binds_as_typed_value(#[case] expr: &str) {
    assert!(condition(expr, &typed_stack()));
}

#[test]
fn numeric_string_argument_does_math_as_number() {
    let stack = args(&[("count", s("7"))]);
    assert_eq!(math("%count% * 2", &stack), Variant::Int(14));
}

#[rstest]
#[case::literals("5 % 3 == 2")]
#[case::both_sides("7 % 4 == 3 % 4")]
#[case::after_token("%n% % 4 == 1")]
#[case::between_identifiers("{ let x = 7; let y = 4; let z = 5; x%y%z == 3 }")]
fn modulo_between_operands_is_not_mistaken_for_token(#[case] expr: &str) {
    let stack = args(&[("n", Variant::Int(9))]);
    assert!(condition(expr, &stack));
}

#[rstest]
#[case::line_comment("true // %missing%")]
#[case::block_comment("/* %missing% */ true")]
#[case::char_literal("'%' == '%'")]
fn token_inside_comment_or_char_literal_is_not_reported_unresolved(#[case] expr: &str) {
    assert!(
        BoundExpression::bind(expr, &ArgStack::new())
            .unresolved()
            .is_empty()
    );
}

#[rstest]
#[case::line_comment("true // %missing%")]
#[case::block_comment("/* %missing% */ true")]
#[case::char_literal("'%' == '%'")]
fn token_inside_comment_or_char_literal_leaves_result_unchanged(#[case] expr: &str) {
    assert!(condition(expr, &ArgStack::new()));
}

#[test]
fn unresolved_code_token_is_reported() {
    let stack = args(&[("known", Variant::Int(1))]);
    let bound = BoundExpression::bind("%known% + %missing% > 5", &stack);
    assert_eq!(bound.unresolved(), ["missing".to_owned()]);
}

#[test]
fn unresolved_code_token_is_left_verbatim() {
    let stack = args(&[("known", Variant::Int(1))]);
    let bound = BoundExpression::bind("%known% + %missing% > 5", &stack);
    assert!(bound.source().contains("%missing%"));
}

#[test]
fn unresolved_token_inside_literal_is_not_reported() {
    let bound = BoundExpression::bind(r#""%missing%" == "%missing%""#, &ArgStack::new());
    assert!(bound.unresolved().is_empty());
}

#[test]
fn unresolved_token_inside_literal_stays_literal_text() {
    assert!(condition(
        r#""%missing%" == "%" + "missing%""#,
        &ArgStack::new()
    ));
}

#[test]
fn binding_never_collides_with_author_variable_of_generated_name() {
    let stack = args(&[("n", Variant::Int(7))]);
    assert!(condition(
        "{ let forge_arg_0 = 100; forge_arg_0 + %n% == 107 }",
        &stack
    ));
}
