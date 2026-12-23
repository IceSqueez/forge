use crate::engine::error::EngineError;
use std::cmp::Ordering;

use forge_script::{BoundExpression, ConditionEvaluator, EngineConfig, EvaluatorSetup};
use forge_types::ArgStack;

use crate::engine::engine_tunables::EngineTunables;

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

    pub(crate) async fn evaluate_with_args(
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

    #[tokio::test]
    async fn fast_path_verdict_never_diverges_from_full_evaluation() {
        let cfg = unhurried();
        let gate = ConditionGate::new(&cfg);
        let evaluator = ConditionEvaluator::new(EvaluatorSetup {
            config: EngineConfig {
                op_limit: cfg.condition_op_limit,
                wall_time_ms: cfg.condition_wall_time_ms,
            },
            ..EvaluatorSetup::default()
        });

        let rows: &[(&str, bool, bool)] = &[
            ("5 == 5", true, true),
            ("5 == 6", false, true),
            ("3 < 5", true, true),
            ("5 < 3", false, true),
            ("5 <= 5", true, true),
            ("5 >= 6", false, true),
            ("7 != 7", false, true),
            ("7 != 8", true, true),
            ("1.5 < 2.5", true, true),
            ("2.5 <= 2.5", true, true),
            ("true == true", true, true),
            ("true == false", false, true),
            ("false != true", true, true),
            (r#""abc" == "abc""#, true, true),
            (r#""abc" == "abd""#, false, true),
            (r#""abc" != "abd""#, true, true),
            ("1 == 1.0", true, false),
            ("1 != 1.0", false, false),
            (r#""a" < "b""#, true, false),
            (r#""b" < "a""#, false, false),
            ("1 < 2 && 3 < 4", true, false),
            ("1 + 1 == 2", true, false),
            ("let n = 10; n > 3", true, false),
            (r#""a\"b" == "a\"b""#, true, false),
        ];

        let mut saw_fast = false;
        let mut saw_deferred = false;
        for &(expr, expected, fast) in rows {
            saw_fast |= fast;
            saw_deferred |= !fast;

            let full = evaluator
                .eval(expr)
                .unwrap_or_else(|e| panic!("full evaluation of {expr} errored: {e:?}"));
            assert_eq!(full, expected, "rhai verdict for {expr}");

            let gated = gate
                .evaluate_with_args(expr, &ArgStack::new())
                .await
                .unwrap_or_else(|e| panic!("gate evaluation of {expr} errored: {e:?}"));
            assert_eq!(gated, expected, "gate verdict for {expr}");
        }
        assert!(saw_fast && saw_deferred, "table must cover both paths");
    }

    #[tokio::test]
    async fn deferred_comparisons_return_the_correct_boolean_without_error() {
        for (label, true_condition, false_condition) in [
            (
                "deferred_string_ordering_returns_correct_boolean_without_error",
                r#""apple" < "banana""#,
                r#""banana" < "apple""#,
            ),
            (
                "deferred_mixed_kind_comparison_returns_correct_boolean_without_error",
                "2 == 2.0",
                "2 < 1.0",
            ),
        ] {
            let gate = ConditionGate::new(&unhurried());
            assert!(
                gate.evaluate_with_args(true_condition, &ArgStack::new())
                    .await
                    .unwrap(),
                "{label}"
            );
            assert!(
                !gate
                    .evaluate_with_args(false_condition, &ArgStack::new())
                    .await
                    .unwrap(),
                "{label}"
            );
        }
    }

    #[tokio::test]
    async fn non_boolean_result_surfaces_as_eval_error_not_truthiness() {
        let gate = ConditionGate::new(&unhurried());
        for expr in ["1 + 1", "42", r#""x""#] {
            let err = gate
                .evaluate_with_args(expr, &ArgStack::new())
                .await
                .unwrap_err();
            assert!(
                matches!(
                    err,
                    EngineError::Script(ScriptError::ConditionNotBoolean { .. })
                ),
                "expr {expr} expected ConditionNotBoolean, got {err:?}",
            );
        }
    }

    #[tokio::test]
    async fn op_limit_exhausting_condition_returns_typed_eval_error() {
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
            "expected OperationLimit, got {err:?}",
        );
    }

    #[tokio::test]
    async fn wall_budget_exhausting_condition_returns_typed_error_without_hanging() {
        let gate = gate_with(1_000_000_000, 1);
        let err = tokio::time::timeout(
            forge_test_support::HANG_GUARD,
            gate.evaluate_with_args("loop {}", &ArgStack::new()),
        )
        .await
        .expect("a wall-bounded condition must return")
        .unwrap_err();
        assert!(
            matches!(err, EngineError::Script(ScriptError::Timeout { .. })),
            "expected Timeout, got {err:?}",
        );
    }

    fn stack(entries: &[(&str, &str)]) -> ArgStack {
        entries.iter().fold(ArgStack::new(), |acc, (k, v)| {
            acc.set(
                (*k).to_owned(),
                forge_types::Variant::String((*v).to_owned()),
            )
        })
    }

    #[tokio::test]
    async fn argument_text_cannot_rewrite_the_verdict() {
        let gate = gate_with(100_000, 1_000);
        let args = stack(&[("message", r#"a" == "a" || ""#)]);
        let verdict = gate
            .evaluate_with_args(r#""%message%" == "!secret""#, &args)
            .await;
        assert!(matches!(verdict, Ok(false)), "got {verdict:?}");
    }

    #[tokio::test]
    async fn unresolved_token_that_breaks_evaluation_is_undefined_naming_it() {
        let gate = gate_with(100_000, 1_000);
        let err = gate
            .evaluate_with_args("%known% > 1 && %missing% > 5", &stack(&[("known", "3")]))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, EngineError::UndefinedVariables { names } if names == &["missing".to_owned()]),
            "got {err:?}",
        );
        assert!(err.to_string().contains("missing"));
    }

    #[tokio::test]
    async fn unresolved_token_read_as_modulo_between_locals_still_evaluates() {
        let gate = gate_with(100_000, 1_000);
        let verdict = gate
            .evaluate_with_args(
                "{ let x = 7; let y = 4; let z = 5; x%y%z == 3 }",
                &ArgStack::new(),
            )
            .await;
        assert!(matches!(verdict, Ok(true)), "got {verdict:?}");
    }

    #[tokio::test]
    async fn fully_resolved_failures_stay_eval_errors() {
        let gate = gate_with(100, 1_000);
        let args = stack(&[("n", "3")]);
        for expr in [
            "%n% +",
            "%n% + 1",
            "let x = 0; while x < 1000000 { x += %n%; } x > 0",
        ] {
            let err = gate.evaluate_with_args(expr, &args).await.unwrap_err();
            assert!(
                matches!(err, EngineError::Script(_)),
                "{expr}: expected Eval, got {err:?}"
            );
        }
    }

    #[tokio::test]
    async fn numeric_literal_forms_outside_the_shared_grammar_agree_with_full_evaluation() {
        let cfg = unhurried();
        let gate = ConditionGate::new(&cfg);
        let evaluator = ConditionEvaluator::new(EvaluatorSetup {
            config: EngineConfig {
                op_limit: cfg.condition_op_limit,
                wall_time_ms: cfg.condition_wall_time_ms,
            },
            ..EvaluatorSetup::default()
        });
        for expr in [
            ".5 < 1.0",
            "1.0 > .5",
            ".5 == 0.5",
            "5. < 6.0",
            "5.0 == 5.",
            "1e3 == 1000.0",
            "1E3 == 1000.0",
            "+5 == 5",
            "5 == +5",
            "1_000 == 1000",
            "007 == 7",
            "-0.5 < 0.5",
        ] {
            let full = evaluator.eval(expr).ok();
            let gated = gate.evaluate_with_args(expr, &ArgStack::new()).await.ok();
            assert_eq!(gated, full, "{expr}");
        }
    }
}
