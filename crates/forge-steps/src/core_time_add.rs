use crate::step_messages;
use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigSpec, DateTimeField, IntegerEditor,
    IntegerField, ProducedVariable, RunContext, StepCatalogEntry, StepExposure, StepTimer,
    SubActionCategory, SubActionIo, SubActionRunner, TypedField, ValueBounds, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};
use time::{Date, Duration, Month, OffsetDateTime};

const INTO_VAR_KEY: &str = "into_var";
const RESULT_VARIABLE: &str = "time.result";

const MONTHS_PER_YEAR: i64 = 12;

#[derive(Clone, Copy)]
enum TimeUnit {
    Seconds,
    Minutes,
    Hours,
    Days,
    Months,
    Years,
}

impl TimeUnit {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Seconds => "seconds",
            Self::Minutes => "minutes",
            Self::Hours => "hours",
            Self::Days => "days",
            Self::Months => "months",
            Self::Years => "years",
        }
    }

    fn shift(self, base: OffsetDateTime, amount: i64) -> Option<OffsetDateTime> {
        match self {
            Self::Seconds => add_fixed(base, amount, Duration::SECOND),
            Self::Minutes => add_fixed(base, amount, Duration::MINUTE),
            Self::Hours => add_fixed(base, amount, Duration::HOUR),
            Self::Days => add_fixed(base, amount, Duration::DAY),
            Self::Months => add_calendar_months(base, amount),
            Self::Years => amount
                .checked_mul(MONTHS_PER_YEAR)
                .and_then(|months| add_calendar_months(base, months)),
        }
    }
}

impl ConfigChoice for TimeUnit {
    const ALL: &'static [Self] = &[
        Self::Seconds,
        Self::Minutes,
        Self::Hours,
        Self::Days,
        Self::Months,
        Self::Years,
    ];
    const WIRE_NAMES: &'static [&'static str] = &[
        Self::Seconds.as_str(),
        Self::Minutes.as_str(),
        Self::Hours.as_str(),
        Self::Days.as_str(),
        Self::Months.as_str(),
        Self::Years.as_str(),
    ];

    fn wire_name(self) -> &'static str {
        self.as_str()
    }
}

fn add_calendar_months(dt: OffsetDateTime, months: i64) -> Option<OffsetDateTime> {
    let date = dt.date();
    let total = (i64::from(date.year()) * MONTHS_PER_YEAR + (date.month() as i64 - 1))
        .checked_add(months)?;
    let new_year = i32::try_from(total.div_euclid(MONTHS_PER_YEAR)).ok()?;
    let new_month = Month::try_from((total.rem_euclid(MONTHS_PER_YEAR) + 1) as u8).ok()?;
    let new_date = (1..=date.day())
        .rev()
        .find_map(|d| Date::from_calendar_date(new_year, new_month, d).ok())?;
    Some(dt.replace_date(new_date))
}

fn add_fixed(dt: OffsetDateTime, amount: i64, unit: Duration) -> Option<OffsetDateTime> {
    let seconds = amount.checked_mul(unit.whole_seconds())?;
    dt.checked_add(Duration::seconds(seconds))
}

const BASE: DateTimeField = DateTimeField {
    key: "base",
    label: "Base Datetime (or %var%)",
    default: "",
};

const ADD_AMOUNT: IntegerField = IntegerField {
    key: "add_amount",
    label: "Amount (negative to subtract)",
    editor: IntegerEditor::Number,
    default: 0,
    bounds: ValueBounds::UNBOUNDED,
};

const UNIT: ChoiceField<TimeUnit> = ChoiceField {
    key: "unit",
    label: "Unit",
    default: TimeUnit::Seconds,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: RESULT_VARIABLE,
    default: RESULT_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&BASE, &ADD_AMOUNT, &UNIT, &INTO_VAR]);

struct AddConfig {
    base: OffsetDateTime,
    add_amount: i64,
    unit: TimeUnit,
    into_var: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<AddConfig, ConfigProblem> {
    Ok(AddConfig {
        base: BASE.read(config, args)?,
        add_amount: ADD_AMOUNT.read(config, args)?,
        unit: UNIT.read(config, args)?,
        into_var: INTO_VAR.read(config, args)?,
    })
}

pub(crate) struct CoreTimeAddRunner;

impl StepCatalogEntry for CoreTimeAddRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Time - Date/Time Arithmetic"
    }
    fn summary(&self) -> &str {
        "Add or subtract an amount from a UTC datetime; month/year addition clamps to the last valid day on overflow"
    }
    fn search_text(&self) -> &str {
        "time add subtract arithmetic shift date days months years seconds minutes hours"
    }
    fn icon_name(&self) -> &str {
        "clock-plus"
    }
}

#[async_trait]
impl SubActionRunner for CoreTimeAddRunner {
    fn id(&self) -> &str {
        "core.time.add"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Datetime),
                label: "Shifted datetime".to_owned(),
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
        let AddConfig {
            base,
            add_amount,
            unit,
            into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let Some(result) = unit.shift(base, add_amount) else {
            return (
                timer.failed(
                    step_messages::time_out_of_range(add_amount, unit.as_str(), base).into(),
                ),
                None,
            );
        };

        let new_stack = ctx
            .arg_stack
            .clone()
            .set(into_var, Variant::Datetime(result));

        (timer.success(), Some(new_stack))
    }
}
