#![expect(clippy::panic, reason = "test fixtures")]
use forge_events::test_support::NullPublisher;
use forge_registry::{RunContext, SubActionRunner};
use forge_steps::{
    CoreMathEvaluateRunner, CoreStringConcatRunner, CoreStringFormatRunner, CoreStringLengthRunner,
    CoreStringLowercaseRunner, CoreStringRegexMatchRunner, CoreStringReplaceRunner,
    CoreStringSplitRunner, CoreStringSubstringRunner, CoreStringTitlecaseRunner,
    CoreStringTrimRunner, CoreStringUppercaseRunner,
};
use forge_test_support::{code_of, failure_message, verbatim_arg};
use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, Variant};

fn s(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn cfg(entries: &[(&str, Variant)]) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert("into_var".to_owned(), s("out"));
    for (k, v) in entries {
        c.insert((*k).to_owned(), v.clone());
    }
    c
}

fn args(entries: &[(&str, Variant)]) -> ArgStack {
    entries.iter().fold(ArgStack::new(), |acc, (k, v)| {
        acc.set((*k).to_owned(), v.clone())
    })
}

async fn execute(
    runner: &dyn SubActionRunner,
    config: &SubActionConfig,
    stack: &ArgStack,
) -> (SubActionOutcome, Option<ArgStack>) {
    let ctx = RunContext::leaf(stack, 0, EventId::new(), &NullPublisher);
    let (telemetry, out) = runner.execute(config, &ctx).await;
    (telemetry.outcome, out)
}

async fn output(
    runner: &dyn SubActionRunner,
    config: &SubActionConfig,
    stack: &ArgStack,
) -> Variant {
    let (outcome, out) = execute(runner, config, stack).await;
    assert!(
        matches!(outcome, SubActionOutcome::Success),
        "{}: {outcome:?}",
        runner.id()
    );
    out.and_then(|stack| stack.get("out").cloned())
        .unwrap_or_else(|| panic!("{}: no output", runner.id()))
}

fn math_cfg(expression: &str) -> SubActionConfig {
    cfg(&[("expression", s(expression))])
}

mod string_runner {
    use super::*;
    use rstest::rstest;

    fn text_args() -> ArgStack {
        args(&[
            ("name", s("Alice")),
            ("padded", s("  Alice  ")),
            ("greeting", s("hello world")),
            ("csv", s("a,b")),
            ("sep", s("-")),
            ("dot", s(".")),
            ("x", s("X")),
        ])
    }

    #[rstest]
    #[case::format(
        Box::new(CoreStringFormatRunner),
        cfg(&[("template", s("Hi %name%"))]),
        s("Hi Alice")
    )]
    #[case::concat_array_parts(
        Box::new(CoreStringConcatRunner),
        cfg(&[
            ("parts", Variant::Array(vec![s("Hi"), s("%name%")])),
            ("separator", s("%sep%")),
        ]),
        s("Hi-Alice")
    )]
    #[case::concat_text_parts(
        Box::new(CoreStringConcatRunner),
        cfg(&[("parts", s("Hi\n%name%")), ("separator", s(" "))]),
        s("Hi Alice")
    )]
    #[case::uppercase(Box::new(CoreStringUppercaseRunner), cfg(&[("source", s("%name%"))]), s("ALICE"))]
    #[case::lowercase(Box::new(CoreStringLowercaseRunner), cfg(&[("source", s("%name%"))]), s("alice"))]
    #[case::titlecase(
        Box::new(CoreStringTitlecaseRunner),
        cfg(&[("source", s("%greeting%"))]),
        s("Hello World")
    )]
    #[case::trim(Box::new(CoreStringTrimRunner), cfg(&[("source", s("%padded%"))]), s("Alice"))]
    #[case::length(
        Box::new(CoreStringLengthRunner),
        cfg(&[("source", s("%name%"))]),
        Variant::Int(5)
    )]
    #[case::substring(
        Box::new(CoreStringSubstringRunner),
        cfg(&[
            ("source", s("%name%")),
            ("start_index", Variant::Int(0)),
            ("end_index", Variant::Int(2)),
        ]),
        s("Al")
    )]
    #[case::split(
        Box::new(CoreStringSplitRunner),
        cfg(&[("source", s("%csv%")), ("separator", s(","))]),
        Variant::Array(vec![s("a"), s("b")])
    )]
    #[case::replace(
        Box::new(CoreStringReplaceRunner),
        cfg(&[
            ("source", s("%name%.b")),
            ("search", s("%dot%")),
            ("replace_with", s("%x%")),
            ("is_regex", Variant::Bool(false)),
        ]),
        s("AliceXb")
    )]
    #[case::regex_match(
        Box::new(CoreStringRegexMatchRunner),
        cfg(&[("source", s("%name%")), ("pattern", s("^Ali"))]),
        Variant::Bool(true)
    )]
    #[tokio::test]
    async fn resolves_variables_in_text_inputs(
        #[case] runner: Box<dyn SubActionRunner>,
        #[case] config: SubActionConfig,
        #[case] expected: Variant,
    ) {
        assert_eq!(
            output(runner.as_ref(), &config, &text_args()).await,
            expected
        );
    }
}

mod regex_pattern {
    use super::*;

    fn regex_args() -> ArgStack {
        args(&[
            ("msg", s("a.b")),
            ("any", s(".*")),
            ("dot", s(".")),
            ("x", s("X")),
        ])
    }

    #[tokio::test]
    async fn replace_search_matches_argument_text_literally() {
        let regex_replace = cfg(&[
            ("source", s("%msg%")),
            ("search", s("%dot%")),
            ("replace_with", s("%x%")),
            ("is_regex", Variant::Bool(true)),
        ]);

        assert_eq!(
            output(&CoreStringReplaceRunner, &regex_replace, &regex_args()).await,
            s("a.b")
        );
    }

    #[tokio::test]
    async fn match_pattern_matches_argument_text_literally() {
        let regex_match = cfg(&[("source", s("%msg%")), ("pattern", s("%any%"))]);

        assert_eq!(
            output(&CoreStringRegexMatchRunner, &regex_match, &regex_args()).await,
            Variant::Bool(false)
        );
    }
}

mod math {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::integer(Variant::Int(7))]
    #[case::numeric_text(s("7"))]
    #[tokio::test]
    async fn evaluates_over_bound_argument(#[case] value: Variant) {
        let stack = args(&[("count", value)]);

        let got = output(
            &CoreMathEvaluateRunner::new(),
            &math_cfg("%count% * 2"),
            &stack,
        )
        .await;

        assert_eq!(got, Variant::Int(14));
    }

    #[tokio::test]
    async fn undefined_variables_fail_naming_them() {
        let stack = args(&[("known", Variant::Int(1))]);
        let (outcome, out) = execute(
            &CoreMathEvaluateRunner::new(),
            &math_cfg("%known% + %missing% * %gone%"),
            &stack,
        )
        .await;
        let refusal = failure_message(&outcome);
        assert_eq!(code_of(refusal), "core.expression_undefined_variables");
        let named = verbatim_arg(refusal, "variables").unwrap();
        assert!(named.contains("missing") && named.contains("gone") && !named.contains("known"));
        assert!(out.is_none());
    }
}
