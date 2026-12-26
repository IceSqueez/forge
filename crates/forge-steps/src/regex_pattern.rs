use forge_registry::{ConfigProblem, ConfigReason};
use regex::Regex;

use crate::step_messages;

const SYNTAX_DETAIL_PREFIX: &str = "error: ";

pub(super) fn compiled_pattern(key: &str, pattern: &str) -> Result<Regex, ConfigProblem> {
    Regex::new(pattern).map_err(|error| {
        ConfigProblem::field(
            key,
            ConfigReason::Coded(step_messages::regex_invalid(one_line_summary(&error))),
        )
    })
}

fn one_line_summary(error: &regex::Error) -> String {
    let rendered = error.to_string();
    rendered
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map(|line| {
            line.strip_prefix(SYNTAX_DETAIL_PREFIX)
                .unwrap_or(line)
                .to_owned()
        })
        .unwrap_or(rendered)
}
