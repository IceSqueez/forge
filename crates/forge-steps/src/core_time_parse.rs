use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, Interpolation, ProducedVariable, RunContext, StepCatalogEntry,
    StepExposure, StepTimer, SubActionCategory, SubActionIo, SubActionRunner, TemplateField,
    TextEditor, TextField, ToggleField, TypedField, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};

use crate::step_messages;
use crate::time_pattern::{
    DEFAULT_TIME_PATTERN, PARSE_PATTERN_KEY, ResolvedTimePattern, TIME_PARSE_KIND_ID, UTC_KEY,
    checked_time_pattern, stored_utc,
};

const INTO_VAR_KEY: &str = "into_var";
const PARSED_VARIABLE: &str = "time.parsed";

const SOURCE: TextField = TextField {
    key: "source",
    label: "Source String",
    editor: TextEditor::Line {
        placeholder: "2024-01-15 12:00:00",
    },
    default: "",
    required: false,
};

const PATTERN: TemplateField = TemplateField {
    key: PARSE_PATTERN_KEY,
    label: "Date pattern (e.g. dd.MM.yyyy HH:mm, yyyy-MM-dd'T'HH:mm:ssxxx)",
    placeholder: DEFAULT_TIME_PATTERN,
    default: DEFAULT_TIME_PATTERN,
    required: false,
};

const UTC: ToggleField = ToggleField {
    key: UTC_KEY,
    label: "Read text without an offset as UTC instead of local time",
    default: false,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: PARSED_VARIABLE,
    default: PARSED_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SOURCE, &PATTERN, &UTC, &INTO_VAR]);

struct ParseConfig {
    source: String,
    pattern: ResolvedTimePattern,
    into_var: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<ParseConfig, ConfigProblem> {
    Ok(ParseConfig {
        source: SOURCE.read(config, args)?,
        pattern: checked_time_pattern(
            PATTERN.key,
            &PATTERN.read(config, args)?,
            stored_utc(&UTC, config, args)?,
        )?,
        into_var: INTO_VAR.read(config, args)?,
    })
}

pub struct CoreTimeParseRunner;

impl StepCatalogEntry for CoreTimeParseRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Time - Parse Time String"
    }
    fn summary(&self) -> &str {
        "Read text into a datetime with a date pattern (e.g. dd.MM.yyyy HH:mm); text without an offset is read as local time, or as UTC when the toggle is on"
    }
    fn search_text(&self) -> &str {
        "time parse string datetime format convert pattern date"
    }
    fn icon_name(&self) -> &str {
        "clock-edit"
    }
}

#[async_trait]
impl SubActionRunner for CoreTimeParseRunner {
    fn id(&self) -> &str {
        TIME_PARSE_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        match (
            PATTERN.peek(config, interpolation)?,
            UTC.peek(config, interpolation)?.map(Some),
        ) {
            (Some(pattern), Some(utc)) => {
                checked_time_pattern(PATTERN.key, &pattern, utc).map(|_| ())
            }
            _ => Ok(()),
        }
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Datetime),
                label: "Parsed datetime".to_owned(),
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
        let ParseConfig {
            source,
            pattern: resolved,
            into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let pattern = match resolved.runnable_pattern() {
            Ok(pattern) => pattern,
            Err(e) => return (timer.failed(e.into()), None),
        };

        let dt = match pattern.parse_text(&source, resolved.zone, ctx.arg_stack.names_language()) {
            Ok(dt) => dt,
            Err(e) => {
                return (
                    timer.failed(
                        step_messages::time_text_unreadable(&source, resolved.text(), e).into(),
                    ),
                    None,
                );
            }
        };

        let new_stack = ctx.arg_stack.clone().set(into_var, Variant::Datetime(dt));
        (timer.success(), Some(new_stack))
    }
}
