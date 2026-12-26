use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, IntegerEditor, IntegerField, ProducedVariable, RunContext,
    StepCatalogEntry, StepExposure, StepTimer, SubActionCategory, SubActionIo, SubActionRunner,
    TextField, TypedField, ValueBounds,
};
use forge_types::{
    ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant, VariantKind,
};

use crate::core_string_shared::{INTO_RESULT, INTO_VAR_KEY, source_field};
use crate::step_messages;

const TO_END_INDEX: i64 = -1;

const SOURCE: TextField = source_field("Hello World");

const START_INDEX: IntegerField = IntegerField {
    key: "start_index",
    label: "Start Index (0-based, chars)",
    editor: IntegerEditor::Number,
    default: 0,
    bounds: ValueBounds {
        min: Some(0),
        max: None,
    },
};

const END_INDEX: IntegerField = IntegerField {
    key: "end_index",
    label: "End Index (-1 = to end, exclusive)",
    editor: IntegerEditor::Number,
    default: TO_END_INDEX,
    bounds: ValueBounds {
        min: Some(TO_END_INDEX),
        max: None,
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SOURCE, &START_INDEX, &END_INDEX, &INTO_RESULT]);

struct SubstringConfig {
    source: String,
    start: usize,
    end: Option<usize>,
    into_var: String,
}

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<SubstringConfig, ConfigProblem> {
    Ok(SubstringConfig {
        source: SOURCE.read(config, args)?,
        start: usize::try_from(START_INDEX.read(config, args)?).unwrap_or(usize::MAX),
        end: usize::try_from(END_INDEX.read(config, args)?).ok(),
        into_var: INTO_RESULT.read(config, args)?,
    })
}

pub struct CoreStringSubstringRunner;

impl StepCatalogEntry for CoreStringSubstringRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "String - Substring"
    }
    fn summary(&self) -> &str {
        "Extract a slice of a string by char index range"
    }
    fn search_text(&self) -> &str {
        "string substring slice extract range index"
    }
    fn icon_name(&self) -> &str {
        "text-recognition"
    }
}

#[async_trait]
impl SubActionRunner for CoreStringSubstringRunner {
    fn id(&self) -> &str {
        "core.string.substring"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::String),
                label: "Substring".to_owned(),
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
        let SubstringConfig {
            source,
            start,
            end,
            into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let chars: Vec<char> = source.chars().collect();
        let char_count = chars.len();
        let end = end.unwrap_or(char_count);

        let outcome = if start > char_count {
            SubActionOutcome::Failed(
                step_messages::substring_start_out_of_range(start, char_count).into(),
            )
        } else if end > char_count {
            SubActionOutcome::Failed(
                step_messages::substring_end_out_of_range(end, char_count).into(),
            )
        } else if start > end {
            SubActionOutcome::Failed(step_messages::substring_start_after_end(start, end).into())
        } else {
            let slice: String = chars[start..end].iter().collect();
            let new_stack = ctx.arg_stack.clone().set(into_var, Variant::String(slice));
            return (timer.success(), Some(new_stack));
        };

        (timer.finish(outcome), None)
    }
}
