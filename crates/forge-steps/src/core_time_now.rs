use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigSpec, Interpolation, ProducedVariable,
    RunContext, StepCatalogEntry, StepExposure, StepTimer, SubActionCategory, SubActionIo,
    SubActionRunner, TemplateField, ToggleField, TypedField, VariableField,
};
use forge_types::{
    ArgStack, MessageRef, NamesLanguage, SubActionConfig, SubActionTelemetry, Variant, VariantKind,
    datetime_to_text,
};
use time::OffsetDateTime;

use crate::time_pattern::{
    CUSTOM_NOW_PATTERN_KEY, DEFAULT_TIME_PATTERN, ResolvedTimePattern, TIME_NOW_KIND_ID, UTC_KEY,
    checked_time_pattern, stored_utc,
};

const TIME_FORMATTED_VAR: &str = "time.formatted";
const TIME_UNIX_SECONDS_VAR: &str = "time.unix_seconds";
const INTO_VAR_KEY: &str = "into_var";
const NOW_VARIABLE: &str = "now";
const MILLIS_PER_SECOND: i64 = 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NowFormat {
    Iso8601,
    UnixSeconds,
    UnixMillis,
    Custom,
}

impl NowFormat {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Iso8601 => "iso8601",
            Self::UnixSeconds => "unix_seconds",
            Self::UnixMillis => "unix_millis",
            Self::Custom => "custom",
        }
    }
}

impl ConfigChoice for NowFormat {
    const ALL: &'static [Self] = &[
        Self::Iso8601,
        Self::UnixSeconds,
        Self::UnixMillis,
        Self::Custom,
    ];
    const WIRE_NAMES: &'static [&'static str] = &[
        Self::Iso8601.as_str(),
        Self::UnixSeconds.as_str(),
        Self::UnixMillis.as_str(),
        Self::Custom.as_str(),
    ];

    fn wire_name(self) -> &'static str {
        self.as_str()
    }
}

const FORMAT: ChoiceField<NowFormat> = ChoiceField {
    key: "format",
    label: "Format",
    default: NowFormat::Iso8601,
};

const CUSTOM_PATTERN: TemplateField = TemplateField {
    key: CUSTOM_NOW_PATTERN_KEY,
    label: "Custom date pattern (e.g. HH:mm dd.MM.yyyy, d MMMM yyyy, EEEE)",
    placeholder: DEFAULT_TIME_PATTERN,
    default: "",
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
    placeholder: NOW_VARIABLE,
    default: NOW_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&FORMAT, &CUSTOM_PATTERN, &UTC, &INTO_VAR]);

enum NowText {
    Iso8601,
    UnixSeconds,
    UnixMillis,
    Custom(ResolvedTimePattern),
}

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(NowText, String), ConfigProblem> {
    let text = match FORMAT.read(config, args)? {
        NowFormat::Iso8601 => NowText::Iso8601,
        NowFormat::UnixSeconds => NowText::UnixSeconds,
        NowFormat::UnixMillis => NowText::UnixMillis,
        NowFormat::Custom => NowText::Custom(checked_time_pattern(
            CUSTOM_PATTERN.key,
            &CUSTOM_PATTERN.read(config, args)?,
            stored_utc(&UTC, config, args)?,
        )?),
    };
    Ok((text, INTO_VAR.read(config, args)?))
}

fn formatted(
    now: OffsetDateTime,
    text: &NowText,
    language: NamesLanguage,
) -> Result<String, MessageRef> {
    Ok(match text {
        NowText::UnixSeconds => now.unix_timestamp().to_string(),
        NowText::UnixMillis => {
            let ms = now.unix_timestamp() * MILLIS_PER_SECOND + i64::from(now.millisecond());
            ms.to_string()
        }
        NowText::Custom(resolved) => {
            resolved
                .runnable_pattern()?
                .format(now, resolved.zone, language)
        }
        NowText::Iso8601 => datetime_to_text(&now),
    })
}

pub struct CoreTimeNowRunner;

impl StepCatalogEntry for CoreTimeNowRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Time - Get Current Time"
    }
    fn summary(&self) -> &str {
        "Capture the current time; writes the datetime to `into_var`, a formatted string to `time.formatted` (custom: a date pattern such as HH:mm dd.MM.yyyy, local time or UTC), and unix seconds to `time.unix_seconds`"
    }
    fn search_text(&self) -> &str {
        "time now current datetime timestamp unix clock pattern date"
    }
    fn icon_name(&self) -> &str {
        "clock"
    }
}

#[async_trait]
impl SubActionRunner for CoreTimeNowRunner {
    fn id(&self) -> &str {
        TIME_NOW_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        if FORMAT.peek(config, interpolation)? != Some(NowFormat::Custom) {
            return Ok(());
        }
        match (
            CUSTOM_PATTERN.peek(config, interpolation)?,
            UTC.peek(config, interpolation)?.map(Some),
        ) {
            (Some(pattern), Some(utc)) => {
                checked_time_pattern(CUSTOM_PATTERN.key, &pattern, utc).map(|_| ())
            }
            _ => Ok(()),
        }
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Datetime),
                label: "Current time".to_owned(),
            }],
            fixed_outputs: vec![
                TIME_FORMATTED_VAR.to_owned(),
                TIME_UNIX_SECONDS_VAR.to_owned(),
            ],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let now: OffsetDateTime = timer.started_at();
        let (text, into_var) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let formatted = match formatted(now, &text, ctx.arg_stack.names_language()) {
            Ok(formatted) => formatted,
            Err(e) => return (timer.failed(e.into()), None),
        };

        let new_stack = ctx
            .arg_stack
            .clone()
            .set(into_var, Variant::Datetime(now))
            .set(TIME_FORMATTED_VAR.to_owned(), Variant::String(formatted))
            .set(
                TIME_UNIX_SECONDS_VAR.to_owned(),
                Variant::Int(now.unix_timestamp()),
            );

        (timer.success(), Some(new_stack))
    }
}
