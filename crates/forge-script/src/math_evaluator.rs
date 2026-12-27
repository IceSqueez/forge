use crate::error::ScriptError;

use forge_types::Variant;
use rhai::Dynamic;

use crate::arg_binding::BoundExpression;
use crate::engine::{EngineConfig, EvaluatorSetup, budgeted_sandbox, map_eval_error};
use crate::script_thread::on_script_stack;
use crate::wall_budget::SandboxClock;

#[derive(Debug, Clone)]
pub struct MathEvaluator {
    config: EngineConfig,
    clock: SandboxClock,
}

impl MathEvaluator {
    pub fn new(setup: EvaluatorSetup) -> Self {
        let EvaluatorSetup { config, clock } = setup;
        Self { config, clock }
    }

    pub fn eval(&self, expr: &str) -> Result<Variant, ScriptError> {
        self.run(expr, rhai::Scope::new())
    }

    pub fn eval_bound(&self, expr: &BoundExpression) -> Result<Variant, ScriptError> {
        self.run(expr.source(), expr.scope())
    }

    fn run(&self, source: &str, mut scope: rhai::Scope<'static>) -> Result<Variant, ScriptError> {
        on_script_stack(move || {
            let (inner, budget) = budgeted_sandbox(&self.config, self.clock.clone());

            let value = inner
                .eval_with_scope::<Dynamic>(&mut scope, source)
                .map_err(|e| map_eval_error(&self.config, *e, budget.elapsed()))?;

            if let Ok(n) = value.as_int() {
                Ok(Variant::Int(n))
            } else if let Ok(f) = value.as_float() {
                Variant::float(f).map_err(|_| ScriptError::Runtime {
                    reason: "non-finite result".to_owned(),
                })
            } else {
                Err(ScriptError::Runtime {
                    reason: format!("expected numeric result, got {}", value.type_name()),
                })
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::ScriptedClock;
    use rstest::rstest;
    use std::time::Duration;

    const WALL_LIMIT_MS: u64 = 1_000;
    const WALL_LIMIT: Duration = Duration::from_millis(WALL_LIMIT_MS);

    fn eval(expr: &str) -> Result<Variant, ScriptError> {
        MathEvaluator::new(crate::EvaluatorSetup {
            config: EngineConfig::default(),
            ..crate::EvaluatorSetup::default()
        })
        .eval(expr)
    }

    mod eval {
        use super::*;

        #[rstest]
        #[case::integer("10 / 4", Variant::Int(2))]
        #[case::float("10.0 / 4.0", Variant::Float(2.5))]
        fn returns_result_as_its_numeric_variant(#[case] expr: &str, #[case] expected: Variant) {
            assert_eq!(eval(expr).unwrap(), expected);
        }

        #[rstest]
        #[case::nan("0.0 / 0.0")]
        #[case::infinity("1.0 / 0.0")]
        fn rejects_non_finite_result(#[case] expr: &str) {
            let err = eval(expr).unwrap_err();
            assert!(err.to_string().contains("non-finite"), "{err}");
        }

        #[test]
        fn rejects_non_numeric_result() {
            let err = eval("\"hello\"").unwrap_err();
            assert!(
                err.to_string().contains("expected numeric result"),
                "got: {err}"
            );
        }

        #[test]
        fn treats_percent_tokens_literally_without_re_interpolating() {
            assert!(matches!(eval("%kills%"), Err(ScriptError::Compile { .. })));
        }

        #[test]
        fn returns_operation_limit_for_runaway_expression() {
            const OP_LIMIT: u64 = 500;
            let evaluator = MathEvaluator::new(crate::EvaluatorSetup {
                config: EngineConfig {
                    op_limit: OP_LIMIT,
                    wall_time_ms: 30_000,
                },
                ..crate::EvaluatorSetup::default()
            });
            let err = evaluator
                .eval("let x = 0; while x < 100000000 { x += 1; } x")
                .unwrap_err();
            assert!(
                matches!(err, ScriptError::OperationLimit { ops: OP_LIMIT }),
                "{err:?}"
            );
        }

        #[test]
        fn returns_timeout_on_its_own_clock() {
            let evaluator = MathEvaluator::new(crate::EvaluatorSetup {
                config: EngineConfig {
                    op_limit: 10_000,
                    wall_time_ms: WALL_LIMIT_MS,
                },
                clock: ScriptedClock::ticking(WALL_LIMIT).sandbox(),
            });
            let err = evaluator.eval("loop {}").unwrap_err();
            assert!(
                matches!(
                    err,
                    ScriptError::Timeout {
                        limit_ms: WALL_LIMIT_MS,
                        ..
                    }
                ),
                "{err:?}"
            );
        }
    }
}
