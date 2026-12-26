use crate::step_messages;
use async_trait::async_trait;
use forge_registry::{
    ChoiceField, CodeField, CodeKind, CodeLanguage, ConfigChoice, ConfigProblem, ConfigSpec,
    ProducedVariable, RunContext, StepCatalogEntry, StepExposure, StepTimer, SubActionCategory,
    SubActionIo, SubActionRunner, TypedField, VariableField,
};
use forge_script::{BoundExpression, EngineConfig, EvaluatorSetup, MathEvaluator};
use forge_types::{
    ArgStack, MessageRef, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant,
};

const INTO_VAR_KEY: &str = "into_var";
const RESULT_VARIABLE: &str = "result";
const EXPRESSION_OP_LIMIT: u64 = 50_000;
const EXPRESSION_WALL_TIME_MS: u64 = 100;
const I64_RANGE: std::ops::Range<f64> = -(i64::MAX as f64)..(i64::MAX as f64);

#[derive(Clone, Copy)]
enum ResultType {
    Auto,
    Int,
    Float,
}

impl ResultType {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Int => "int",
            Self::Float => "float",
        }
    }

    fn coerce(self, value: Variant) -> Result<Variant, MessageRef> {
        match (self, value) {
            (Self::Int, Variant::Float(f)) if I64_RANGE.contains(&f) => Ok(Variant::Int(f as i64)),
            (Self::Int, Variant::Float(f)) => Err(step_messages::output_not_convertible(f)),
            (Self::Float, Variant::Int(n)) => Ok(Variant::Float(n as f64)),
            (_, other) => Ok(other),
        }
    }
}

impl ConfigChoice for ResultType {
    const ALL: &'static [Self] = &[Self::Auto, Self::Int, Self::Float];
    const WIRE_NAMES: &'static [&'static str] = &[
        Self::Auto.as_str(),
        Self::Int.as_str(),
        Self::Float.as_str(),
    ];

    fn wire_name(self) -> &'static str {
        self.as_str()
    }
}

const EXPRESSION: CodeField = CodeField {
    key: "expression",
    label: "Expression",
    language: CodeLanguage::Rhai,
    kind: CodeKind::Expression,
    default: "",
    required: true,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: RESULT_VARIABLE,
    default: RESULT_VARIABLE,
};

const RESULT_TYPE: ChoiceField<ResultType> = ChoiceField {
    key: "result_type",
    label: "Result Type",
    default: ResultType::Auto,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&EXPRESSION, &INTO_VAR, &RESULT_TYPE]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String, ResultType), ConfigProblem> {
    Ok((
        EXPRESSION.read(config, args)?,
        INTO_VAR.read(config, args)?,
        RESULT_TYPE.read(config, args)?,
    ))
}

pub struct CoreMathEvaluateRunner {
    evaluator: MathEvaluator,
}

impl Default for CoreMathEvaluateRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreMathEvaluateRunner {
    pub fn new() -> Self {
        Self {
            evaluator: MathEvaluator::new(EvaluatorSetup {
                config: EngineConfig {
                    op_limit: EXPRESSION_OP_LIMIT,
                    wall_time_ms: EXPRESSION_WALL_TIME_MS,
                },
                ..EvaluatorSetup::default()
            }),
        }
    }
}

impl StepCatalogEntry for CoreMathEvaluateRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Math Expression"
    }
    fn summary(&self) -> &str {
        "Evaluate an arithmetic expression and store the result as an argument"
    }
    fn search_text(&self) -> &str {
        "math expression calculate arithmetic formula evaluate number compute"
    }
    fn icon_name(&self) -> &str {
        "calculator"
    }
}

#[async_trait]
impl SubActionRunner for CoreMathEvaluateRunner {
    fn id(&self) -> &str {
        "core.math.evaluate"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: None,
                label: "Result".to_owned(),
            }],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (expression, into_var, result_type) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let bound = BoundExpression::bind(&expression, ctx.arg_stack);
        let evaluator = self.evaluator.clone();
        let evaluated = tokio::task::spawn_blocking(move || {
            let result = evaluator.eval_bound(&bound);
            match result {
                Err(_) if !bound.unresolved().is_empty() => Err(
                    step_messages::expression_undefined_variables(bound.unresolved()),
                ),
                other => other.map_err(step_messages::expression_failed),
            }
        })
        .await
        .unwrap_or_else(|e| Err(step_messages::task_failed(e)));

        let (outcome, updated_stack) = match evaluated.and_then(|v| result_type.coerce(v)) {
            Ok(variant) => {
                let new_stack = ctx.arg_stack.clone().set(into_var, variant);
                (SubActionOutcome::Success, Some(new_stack))
            }
            Err(reason) => (SubActionOutcome::Failed(reason.into()), None),
        };

        (timer.finish(outcome), updated_stack)
    }
}
