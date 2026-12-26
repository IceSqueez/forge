use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigSpec, DateTimeField, ProducedVariable,
    RunContext, StepCatalogEntry, StepExposure, StepTimer, SubActionCategory, SubActionIo,
    SubActionRunner, TypedField, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};
use time::{Duration, OffsetDateTime};

const INTO_VAR_KEY: &str = "into_var";
const DIFF_VARIABLE: &str = "time.diff_value";

#[derive(Clone, Copy)]
enum DiffUnit {
    Seconds,
    Minutes,
    Hours,
    Days,
}

impl DiffUnit {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Seconds => "seconds",
            Self::Minutes => "minutes",
            Self::Hours => "hours",
            Self::Days => "days",
        }
    }

    const fn span(self) -> Duration {
        match self {
            Self::Seconds => Duration::SECOND,
            Self::Minutes => Duration::MINUTE,
            Self::Hours => Duration::HOUR,
            Self::Days => Duration::DAY,
        }
    }
}

impl ConfigChoice for DiffUnit {
    const ALL: &'static [Self] = &[Self::Seconds, Self::Minutes, Self::Hours, Self::Days];
    const WIRE_NAMES: &'static [&'static str] = &[
        Self::Seconds.as_str(),
        Self::Minutes.as_str(),
        Self::Hours.as_str(),
        Self::Days.as_str(),
    ];

    fn wire_name(self) -> &'static str {
        self.as_str()
    }
}

const FROM: DateTimeField = DateTimeField {
    key: "from",
    label: "From (datetime or %var%)",
    default: "",
};

const TO: DateTimeField = DateTimeField {
    key: "to",
    label: "To (datetime or %var%)",
    default: "",
};

const UNIT: ChoiceField<DiffUnit> = ChoiceField {
    key: "unit",
    label: "Unit",
    default: DiffUnit::Seconds,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: DIFF_VARIABLE,
    default: DIFF_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&FROM, &TO, &UNIT, &INTO_VAR]);

struct DiffConfig {
    from: OffsetDateTime,
    to: OffsetDateTime,
    unit: DiffUnit,
    into_var: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<DiffConfig, ConfigProblem> {
    Ok(DiffConfig {
        from: FROM.read(config, args)?,
        to: TO.read(config, args)?,
        unit: UNIT.read(config, args)?,
        into_var: INTO_VAR.read(config, args)?,
    })
}

pub(crate) struct CoreTimeDiffRunner;

impl StepCatalogEntry for CoreTimeDiffRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Time - Time Difference"
    }
    fn summary(&self) -> &str {
        "Compute `to − from` as a signed float in the given unit (seconds, minutes, hours, or days)"
    }
    fn search_text(&self) -> &str {
        "time diff difference between subtract duration elapsed seconds minutes hours days"
    }
    fn icon_name(&self) -> &str {
        "clock-minus"
    }
}

#[async_trait]
impl SubActionRunner for CoreTimeDiffRunner {
    fn id(&self) -> &str {
        "core.time.diff"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Float),
                label: "Time difference".to_owned(),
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
        let DiffConfig {
            from,
            to,
            unit,
            into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let diff_ns = (to - from).whole_nanoseconds() as f64;
        let diff_value = diff_ns / unit.span().whole_nanoseconds() as f64;

        let new_stack = ctx
            .arg_stack
            .clone()
            .set(into_var, Variant::Float(diff_value));

        (timer.success(), Some(new_stack))
    }
}
