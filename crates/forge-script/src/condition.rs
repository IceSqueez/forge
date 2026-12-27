use crate::error::ScriptError;

use rhai::Dynamic;

use crate::arg_binding::BoundExpression;
use crate::engine::{EngineConfig, EvaluatorSetup, budgeted_sandbox, map_eval_error};
use crate::script_thread::on_script_stack;
use crate::wall_budget::SandboxClock;

#[derive(Debug, Clone)]
pub struct ConditionEvaluator {
    config: EngineConfig,
    clock: SandboxClock,
}

impl ConditionEvaluator {
    pub fn new(setup: EvaluatorSetup) -> Self {
        let EvaluatorSetup { config, clock } = setup;
        Self { config, clock }
    }

    pub fn eval(&self, expr: &str) -> Result<bool, ScriptError> {
        self.run(expr, expr, rhai::Scope::new())
    }

    pub fn eval_bound(&self, expr: &BoundExpression) -> Result<bool, ScriptError> {
        self.run(expr.original(), expr.source(), expr.scope())
    }

    fn run(
        &self,
        label: &str,
        source: &str,
        mut scope: rhai::Scope<'static>,
    ) -> Result<bool, ScriptError> {
        on_script_stack(move || {
            let (inner, budget) = budgeted_sandbox(&self.config, self.clock.clone());

            let value = inner
                .eval_with_scope::<Dynamic>(&mut scope, source)
                .map_err(|e| map_eval_error(&self.config, *e, budget.elapsed()))?;

            value
                .as_bool()
                .map_err(|got| ScriptError::ConditionNotBoolean {
                    expr: label.to_owned(),
                    got: got.to_owned(),
                })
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

    fn eval(expr: &str) -> Result<bool, ScriptError> {
        ConditionEvaluator::new(crate::EvaluatorSetup {
            config: EngineConfig::default(),
            ..crate::EvaluatorSetup::default()
        })
        .eval(expr)
    }

    mod eval {
        use super::*;

        #[rstest]
        #[case::true_comparison("5 > 3", true)]
        #[case::false_comparison("5 < 3", false)]
        fn returns_boolean_comparison_computes(#[case] expr: &str, #[case] expected: bool) {
            assert_eq!(eval(expr).unwrap(), expected);
        }

        #[rstest]
        #[case::int("42")]
        #[case::float("3.14")]
        #[case::string(r#""x""#)]
        fn rejects_non_boolean_result_instead_of_coercing_truthiness(#[case] expr: &str) {
            assert!(matches!(
                eval(expr),
                Err(ScriptError::ConditionNotBoolean { .. })
            ));
        }

        #[test]
        fn carries_offending_expression_in_coercion_error() {
            let err = eval("7").unwrap_err();
            match err {
                ScriptError::ConditionNotBoolean { expr, .. } => assert_eq!(expr, "7"),
                other => panic!("expected ConditionNotBoolean, got {other:?}"),
            }
        }

        #[test]
        fn returns_operation_limit_for_runaway_expression() {
            let evaluator = ConditionEvaluator::new(crate::EvaluatorSetup {
                config: EngineConfig {
                    op_limit: 100,
                    wall_time_ms: 30_000,
                },
                ..crate::EvaluatorSetup::default()
            });
            let err = evaluator
                .eval("let x = 0; while x < 1000000 { x += 1; } x > 0")
                .unwrap_err();
            assert!(matches!(err, ScriptError::OperationLimit { .. }), "{err:?}");
        }

        #[test]
        fn returns_timeout_on_its_own_clock() {
            let evaluator = ConditionEvaluator::new(crate::EvaluatorSetup {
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
