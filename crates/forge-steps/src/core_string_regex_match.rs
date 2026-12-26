use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, Interpolation, ProducedVariable, RunContext, StepCatalogEntry,
    StepExposure, StepTimer, SubActionCategory, SubActionIo, SubActionRunner, TemplateField,
    TextField, TypedField, VariableField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant, VariantKind};
use regex::Regex;

use crate::core_string_shared::{INTO_VAR_KEY, source_field};
use crate::regex_pattern::compiled_pattern;

const CAPTURES_INTO_VAR_KEY: &str = "captures_into_var";
const MATCHED_VARIABLE: &str = "regex.matched";
const CAPTURES_VARIABLE: &str = "regex.captures";

const SOURCE: TextField = source_field("Hello World");

const PATTERN: TemplateField = TemplateField {
    key: "pattern",
    label: "Pattern",
    placeholder: r"(\w+)",
    default: "",
    required: true,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable (bool)",
    placeholder: MATCHED_VARIABLE,
    default: MATCHED_VARIABLE,
};

const CAPTURES_INTO_VAR: VariableField = VariableField {
    key: CAPTURES_INTO_VAR_KEY,
    label: "Captures Variable (array)",
    placeholder: CAPTURES_VARIABLE,
    default: CAPTURES_VARIABLE,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SOURCE, &PATTERN, &INTO_VAR, &CAPTURES_INTO_VAR]);

struct MatchConfig {
    source: String,
    pattern: Regex,
    into_var: String,
    captures_into_var: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<MatchConfig, ConfigProblem> {
    Ok(MatchConfig {
        source: SOURCE.read(config, args)?,
        pattern: compiled_pattern(PATTERN.key, &PATTERN.read(config, args)?)?,
        into_var: INTO_VAR.read(config, args)?,
        captures_into_var: CAPTURES_INTO_VAR.read(config, args)?,
    })
}

pub struct CoreStringRegexMatchRunner;

impl StepCatalogEntry for CoreStringRegexMatchRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "String - Regex Match"
    }
    fn summary(&self) -> &str {
        "Test a string against a regex pattern and optionally capture groups"
    }
    fn search_text(&self) -> &str {
        "string regex match pattern test capture groups"
    }
    fn icon_name(&self) -> &str {
        "regex"
    }
}

#[async_trait]
impl SubActionRunner for CoreStringRegexMatchRunner {
    fn id(&self) -> &str {
        "core.string.regex_match"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        match PATTERN.peek(config, interpolation)? {
            Some(pattern) => compiled_pattern(PATTERN.key, &pattern).map(|_| ()),
            None => Ok(()),
        }
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![
                ProducedVariable {
                    output_name_key: INTO_VAR_KEY.to_owned(),
                    kind: Some(VariantKind::Bool),
                    label: "Match found".to_owned(),
                },
                ProducedVariable {
                    output_name_key: CAPTURES_INTO_VAR_KEY.to_owned(),
                    kind: Some(VariantKind::Array),
                    label: "Capture groups".to_owned(),
                },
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
        let MatchConfig {
            source,
            pattern,
            into_var,
            captures_into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let (matched, captures) = match pattern.captures(&source) {
            None => (false, Vec::new()),
            Some(caps) => {
                let groups = caps
                    .iter()
                    .map(|m| Variant::String(m.map(|m| m.as_str()).unwrap_or("").to_owned()))
                    .collect();
                (true, groups)
            }
        };

        let new_stack = ctx
            .arg_stack
            .clone()
            .set(into_var, Variant::Bool(matched))
            .set(captures_into_var, Variant::Array(captures));

        (timer.success(), Some(new_stack))
    }
}
