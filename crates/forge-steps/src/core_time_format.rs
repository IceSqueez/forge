use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, DateTimeField, Interpolation, ProducedVariable, RunContext,
    StepCatalogEntry, StepExposure, StepTimer, SubActionCategory, SubActionIo, SubActionRunner,
    TemplateField, ToggleField, TypedField, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};
use time::OffsetDateTime;

use crate::time_pattern::{
    DEFAULT_TIME_PATTERN, FORMAT_PATTERN_KEY, ResolvedTimePattern, TIME_FORMAT_KIND_ID, UTC_KEY,
    checked_time_pattern, stored_utc,
};

const INTO_VAR_KEY: &str = "into_var";
const FORMATTED_VARIABLE: &str = "time.formatted";

const SOURCE: DateTimeField = DateTimeField {
    key: "source",
    label: "Source (datetime or %var%)",
    default: "",
};

const PATTERN: TemplateField = TemplateField {
    key: FORMAT_PATTERN_KEY,
    label: "Date pattern (e.g. HH:mm dd.MM.yyyy, d MMMM yyyy, EEEE)",
    placeholder: DEFAULT_TIME_PATTERN,
    default: DEFAULT_TIME_PATTERN,
    required: false,
};

const UTC: ToggleField = ToggleField {
    key: UTC_KEY,
    label: "Use UTC instead of local time",
    default: false,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: FORMATTED_VARIABLE,
    default: FORMATTED_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SOURCE, &PATTERN, &UTC, &INTO_VAR]);

struct FormatConfig {
    source: OffsetDateTime,
    pattern: ResolvedTimePattern,
    into_var: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<FormatConfig, ConfigProblem> {
    Ok(FormatConfig {
        source: SOURCE.read(config, args)?,
        pattern: checked_time_pattern(
            PATTERN.key,
            &PATTERN.read(config, args)?,
            stored_utc(&UTC, config, args)?,
        )?,
        into_var: INTO_VAR.read(config, args)?,
    })
}

pub struct CoreTimeFormatRunner;

impl StepCatalogEntry for CoreTimeFormatRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Time - Format Datetime"
    }
    fn summary(&self) -> &str {
        "Format a datetime as text with a date pattern (e.g. HH:mm dd.MM.yyyy or d MMMM yyyy) in local time, or in UTC when the toggle is on"
    }
    fn search_text(&self) -> &str {
        "time format datetime string timestamp display pattern date"
    }
    fn icon_name(&self) -> &str {
        "clock-check"
    }
}

#[async_trait]
impl SubActionRunner for CoreTimeFormatRunner {
    fn id(&self) -> &str {
        TIME_FORMAT_KIND_ID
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
                kind: Some(VariantKind::String),
                label: "Formatted datetime".to_owned(),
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
        let FormatConfig {
            source,
            pattern: resolved,
            into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let formatted = match resolved.runnable_pattern() {
            Ok(pattern) => pattern.format(source, resolved.zone, ctx.arg_stack.names_language()),
            Err(e) => return (timer.failed(e.into()), None),
        };

        let new_stack = ctx
            .arg_stack
            .clone()
            .set(into_var, Variant::String(formatted));

        (timer.success(), Some(new_stack))
    }
}
