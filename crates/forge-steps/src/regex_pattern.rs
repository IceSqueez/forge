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

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn problem(key: &str, pattern: &str) -> ConfigProblem {
        compiled_pattern(key, pattern).unwrap_err()
    }

    #[test]
    fn valid_pattern_compiles() {
        assert!(
            compiled_pattern("search", r"^\w+$")
                .unwrap()
                .is_match("abc")
        );
    }

    mod syntax_error {
        use super::*;

        #[test]
        fn is_reduced_to_one_line_reason_on_given_field() {
            assert_eq!(
                problem("search", "(ab"),
                ConfigProblem::field(
                    "search",
                    ConfigReason::Coded(step_messages::regex_invalid("unclosed group"))
                )
            );
        }

        #[rstest]
        #[case::unclosed_group("(ab")]
        #[case::unclosed_class("[a-")]
        #[case::inverted_repetition("a{2,1}")]
        #[case::unclosed_name("(?P<x")]
        fn detail_drops_parse_banner_with_echoed_pattern(#[case] pattern: &str) {
            let ConfigReason::Coded(message) = problem("pattern", pattern).reason else {
                panic!("not a coded problem");
            };
            let detail = message.detail().unwrap().as_str();
            assert!(
                !detail.contains('\n')
                    && !detail.contains("regex parse error")
                    && !detail.starts_with(SYNTAX_DETAIL_PREFIX)
                    && !detail.is_empty(),
                "{detail:?}"
            );
        }
    }

    #[test]
    fn size_limit_error_keeps_its_own_message() {
        let error = regex::Error::CompiledTooBig(10);

        assert_eq!(one_line_summary(&error), error.to_string());
    }
}
