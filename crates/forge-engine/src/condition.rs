use crate::error::EngineError;
use std::cmp::Ordering;

use forge_script::{BoundExpression, ConditionEvaluator, EngineConfig, EvaluatorSetup};
use forge_types::ArgStack;

use crate::engine_tunables::EngineTunables;

pub struct ConditionGate {
    evaluator: ConditionEvaluator,
}

impl ConditionGate {
    pub fn new(config: &EngineTunables) -> Self {
        let cfg = EngineConfig {
            op_limit: config.condition_op_limit,
            wall_time_ms: config.condition_wall_time_ms,
        };
        Self {
            evaluator: ConditionEvaluator::new(EvaluatorSetup {
                config: cfg,
                ..EvaluatorSetup::default()
            }),
        }
    }

    pub async fn evaluate_with_args(
        &self,
        condition: &str,
        args: &ArgStack,
    ) -> Result<bool, EngineError> {
        let bound = BoundExpression::bind(condition, args);
        if let Some(verdict) = literal_compare(bound.source()) {
            return Ok(verdict);
        }
        let evaluator = self.evaluator.clone();
        let (outcome, unresolved) = tokio::task::spawn_blocking(move || {
            let outcome = evaluator.eval_bound(&bound);
            (outcome, bound.unresolved().to_vec())
        })
        .await
        .map_err(|_| EngineError::ConditionCanceled)?;
        match outcome {
            Ok(verdict) => Ok(verdict),
            Err(_) if !unresolved.is_empty() => {
                Err(EngineError::UndefinedVariables { names: unresolved })
            }
            Err(e) => Err(EngineError::Script(e)),
        }
    }
}

#[derive(Clone, Copy)]
enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CmpOp {
    fn satisfied_by(self, ord: Ordering) -> bool {
        match self {
            CmpOp::Eq => ord == Ordering::Equal,
            CmpOp::Ne => ord != Ordering::Equal,
            CmpOp::Lt => ord == Ordering::Less,
            CmpOp::Le => ord != Ordering::Greater,
            CmpOp::Gt => ord == Ordering::Greater,
            CmpOp::Ge => ord != Ordering::Less,
        }
    }

    fn equality(self, eq: bool) -> Option<bool> {
        match self {
            CmpOp::Eq => Some(eq),
            CmpOp::Ne => Some(!eq),
            _ => None,
        }
    }
}

enum Lit {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

fn literal_compare(expr: &str) -> Option<bool> {
    let (op_start, op_end, op) = find_operator(expr)?;
    let lhs = parse_literal(&expr[..op_start])?;
    let rhs = parse_literal(&expr[op_end..])?;
    match (lhs, rhs) {
        (Lit::Int(a), Lit::Int(b)) => Some(op.satisfied_by(a.cmp(&b))),
        (Lit::Float(a), Lit::Float(b)) => a.partial_cmp(&b).map(|o| op.satisfied_by(o)),
        (Lit::Bool(a), Lit::Bool(b)) => op.equality(a == b),
        (Lit::Str(a), Lit::Str(b)) => op.equality(a == b),
        _ => None,
    }
}

fn find_operator(expr: &str) -> Option<(usize, usize, CmpOp)> {
    let bytes = expr.as_bytes();
    let mut in_str = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_str {
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => in_str = true,
            b'=' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Eq)),
            b'!' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Ne)),
            b'<' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Le)),
            b'>' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Ge)),
            b'<' => return Some((i, i + 1, CmpOp::Lt)),
            b'>' => return Some((i, i + 1, CmpOp::Gt)),
            b'&' | b'|' | b'+' | b'*' | b'/' | b'%' | b'(' | b')' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_literal(s: &str) -> Option<Lit> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s == "true" {
        return Some(Lit::Bool(true));
    }
    if s == "false" {
        return Some(Lit::Bool(false));
    }
    if let Some(inner) = s.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        if !inner.contains('"') && !inner.contains('\\') {
            return Some(Lit::Str(inner.to_owned()));
        }
        return None;
    }
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    match unsigned.split_once('.') {
        None if is_digit_run(unsigned) => s.parse::<i64>().ok().map(Lit::Int),
        Some((whole, fraction)) if is_digit_run(whole) && is_digit_run(fraction) => s
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(Lit::Float),
        _ => None,
    }
}

fn is_digit_run(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_script::ScriptError;
    use rstest::rstest;

    fn unhurried() -> EngineTunables {
        EngineTunables {
            condition_wall_time_ms: 30_000,
            ..EngineTunables::default()
        }
    }

    fn gate_with(op_limit: u64, wall_time_ms: u64) -> ConditionGate {
        ConditionGate::new(&EngineTunables {
            max_nesting_depth: 32,
            condition_op_limit: op_limit,
            condition_wall_time_ms: wall_time_ms,
            ..Default::default()
        })
    }

    fn full_evaluator() -> ConditionEvaluator {
        let cfg = unhurried();
        ConditionEvaluator::new(EvaluatorSetup {
            config: EngineConfig {
                op_limit: cfg.condition_op_limit,
                wall_time_ms: cfg.condition_wall_time_ms,
            },
            ..EvaluatorSetup::default()
        })
    }

    async fn gate_and_full_verdicts(expr: &str) -> (bool, bool) {
        let gated = ConditionGate::new(&unhurried())
            .evaluate_with_args(expr, &ArgStack::new())
            .await
            .unwrap();
        (gated, full_evaluator().eval(expr).unwrap())
    }

    fn stack(entries: &[(&str, &str)]) -> ArgStack {
        entries.iter().fold(ArgStack::new(), |acc, (k, v)| {
            acc.set(
                (*k).to_owned(),
                forge_types::Variant::String((*v).to_owned()),
            )
        })
    }

    mod fast_path {
        use super::*;

        #[rstest]
        #[case::int_equal("5 == 5", true)]
        #[case::int_unequal("5 == 6", false)]
        #[case::int_less("3 < 5", true)]
        #[case::int_not_less("5 < 3", false)]
        #[case::int_not_less_than_itself("5 < 5", false)]
        #[case::int_greater("5 > 3", true)]
        #[case::int_not_greater_than_itself("5 > 5", false)]
        #[case::int_greater_equal("6 >= 5", true)]
        #[case::wide_operands_unequal("100 == 10100", false)]
        #[case::int_less_equal("5 <= 5", true)]
        #[case::int_not_greater_equal("5 >= 6", false)]
        #[case::int_not_unequal("7 != 7", false)]
        #[case::int_unequal_operator("7 != 8", true)]
        #[case::float_less("1.5 < 2.5", true)]
        #[case::float_less_equal("2.5 <= 2.5", true)]
        #[case::bool_equal("true == true", true)]
        #[case::bool_unequal("true == false", false)]
        #[case::bool_unequal_operator("false != true", true)]
        #[case::string_equal(r#""abc" == "abc""#, true)]
        #[case::string_unequal(r#""abc" == "abd""#, false)]
        #[case::string_unequal_operator(r#""abc" != "abd""#, true)]
        #[tokio::test]
        async fn agrees_with_full_evaluation(#[case] expr: &str, #[case] expected: bool) {
            assert_eq!(gate_and_full_verdicts(expr).await, (expected, expected));
        }
    }

    mod deferred_path {
        use super::*;

        #[rstest]
        #[case::mixed_kind_equal("1 == 1.0", true)]
        #[case::mixed_kind_unequal("1 != 1.0", false)]
        #[case::string_ordering(r#""a" < "b""#, true)]
        #[case::string_reverse_ordering(r#""b" < "a""#, false)]
        #[case::conjunction("1 < 2 && 3 < 4", true)]
        #[case::arithmetic("1 + 1 == 2", true)]
        #[case::statement("let n = 10; n > 3", true)]
        #[case::escaped_quote(r#""a\"b" == "a\"b""#, true)]
        #[case::distinct_escapes_of_same_char(r#""\t" == "\u0009""#, true)]
        #[tokio::test]
        async fn agrees_with_full_evaluation(#[case] expr: &str, #[case] expected: bool) {
            assert_eq!(gate_and_full_verdicts(expr).await, (expected, expected));
        }

        #[rstest]
        #[case::leading_dot_left(".5 < 1.0")]
        #[case::leading_dot_right("1.0 > .5")]
        #[case::leading_dot_equal(".5 == 0.5")]
        #[case::trailing_dot_left("5. < 6.0")]
        #[case::trailing_dot_right("5.0 == 5.")]
        #[case::lower_exponent("1e3 == 1000.0")]
        #[case::upper_exponent("1E3 == 1000.0")]
        #[case::plus_sign_left("+5 == 5")]
        #[case::plus_sign_right("5 == +5")]
        #[case::digit_separator("1_000 == 1000")]
        #[case::leading_zeros("007 == 7")]
        #[case::negative_float("-0.5 < 0.5")]
        #[tokio::test]
        async fn numeric_literal_outside_shared_grammar_agrees_with_full_evaluation(
            #[case] expr: &str,
        ) {
            let full = full_evaluator().eval(expr).ok();

            let gated = ConditionGate::new(&unhurried())
                .evaluate_with_args(expr, &ArgStack::new())
                .await
                .ok();

            assert_eq!(gated, full);
        }
    }

    mod evaluate_with_args {
        use super::*;

        #[rstest]
        #[case::single_equals("5 = 5")]
        #[case::bang_tilde("5 !~ 5")]
        #[tokio::test]
        async fn rejects_non_comparison_operator_between_literals(#[case] expr: &str) {
            let verdict = ConditionGate::new(&unhurried())
                .evaluate_with_args(expr, &ArgStack::new())
                .await;

            assert!(verdict.is_err(), "got {verdict:?}");
        }

        #[rstest]
        #[case::sum("1 + 1")]
        #[case::int("42")]
        #[case::string(r#""x""#)]
        #[tokio::test]
        async fn rejects_non_boolean_result_as_condition_not_boolean(#[case] expr: &str) {
            let err = ConditionGate::new(&unhurried())
                .evaluate_with_args(expr, &ArgStack::new())
                .await
                .unwrap_err();

            assert!(
                matches!(
                    err,
                    EngineError::Script(ScriptError::ConditionNotBoolean { .. })
                ),
                "{err:?}",
            );
        }

        #[tokio::test]
        async fn returns_operation_limit_error_when_ops_run_out() {
            let gate = gate_with(100, 5_000);

            let err = gate
                .evaluate_with_args(
                    "let x = 0; while x < 1000000 { x += 1; } x > 0",
                    &ArgStack::new(),
                )
                .await
                .unwrap_err();

            assert!(
                matches!(err, EngineError::Script(ScriptError::OperationLimit { .. })),
                "{err:?}",
            );
        }

        #[tokio::test]
        async fn returns_timeout_error_when_wall_budget_runs_out() {
            let gate = gate_with(1_000_000_000, 1);

            let err = tokio::time::timeout(
                forge_test_support::HANG_GUARD,
                gate.evaluate_with_args("loop {}", &ArgStack::new()),
            )
            .await
            .unwrap()
            .unwrap_err();

            assert!(
                matches!(err, EngineError::Script(ScriptError::Timeout { .. })),
                "{err:?}",
            );
        }

        #[tokio::test]
        async fn argument_text_cannot_rewrite_verdict() {
            let gate = gate_with(100_000, 1_000);
            let args = stack(&[("message", r#"a" == "a" || ""#)]);

            let verdict = gate
                .evaluate_with_args(r#""%message%" == "!secret""#, &args)
                .await;

            assert!(matches!(verdict, Ok(false)), "got {verdict:?}");
        }

        async fn undefined_token_error() -> EngineError {
            gate_with(100_000, 1_000)
                .evaluate_with_args("%known% > 1 && %missing% > 5", &stack(&[("known", "3")]))
                .await
                .unwrap_err()
        }

        #[tokio::test]
        async fn reports_breaking_unresolved_token_as_undefined_variable() {
            let err = undefined_token_error().await;

            assert!(
                matches!(&err, EngineError::UndefinedVariables { names } if names == &["missing".to_owned()]),
                "got {err:?}",
            );
        }

        #[tokio::test]
        async fn undefined_variable_message_names_token() {
            assert!(
                undefined_token_error()
                    .await
                    .to_string()
                    .contains("missing")
            );
        }

        #[tokio::test]
        async fn evaluates_modulo_between_locals_read_as_token() {
            let gate = gate_with(100_000, 1_000);

            let verdict = gate
                .evaluate_with_args(
                    "{ let x = 7; let y = 4; let z = 5; x%y%z == 3 }",
                    &ArgStack::new(),
                )
                .await;

            assert!(matches!(verdict, Ok(true)), "got {verdict:?}");
        }

        #[rstest]
        #[case::syntax_error("%n% +")]
        #[case::type_error("%n% + 1")]
        #[case::operation_limit("let x = 0; while x < 1000000 { x += %n%; } x > 0")]
        #[tokio::test]
        async fn keeps_fully_resolved_failure_as_script_error(#[case] expr: &str) {
            let gate = gate_with(100, 1_000);

            let err = gate
                .evaluate_with_args(expr, &stack(&[("n", "3")]))
                .await
                .unwrap_err();

            assert!(matches!(err, EngineError::Script(_)), "{err:?}");
        }
    }
}
