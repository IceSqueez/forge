#![expect(clippy::unwrap_used, reason = "helpers outside #[test] functions")]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use forge_types::{
    COMMON_MESSAGES, FiniteFloat, IntegrationId, MAX_UPSTREAM_DETAIL_CHARS, MessageArg,
    MessageCatalog, MessageCode, MessageRef, NamesLanguage, PlatformId, TypesError,
    UPSTREAM_FAILURE, UpstreamDetail, UserText, VariantKind, VerbatimText,
};
use rstest::rstest;
use serde_json::{Value, json};
use time::OffsetDateTime;

const FAKE_TOKEN: &str = "oauth:s3cr3tT0kenValue9981";

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn round_trip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    serde_json::from_value(to_json(value)).unwrap()
}

fn sample_code() -> MessageCode {
    MessageCode::parse("obs.scene_missing").unwrap()
}

mod message_code {
    use super::*;

    #[rstest]
    #[case::shortest("a.b", "a", "b")]
    #[case::underscored_name("obs.scene_missing", "obs", "scene_missing")]
    #[case::digits("x1.y_2", "x1", "y_2")]
    fn parse_splits_well_formed_input(
        #[case] raw: &str,
        #[case] namespace: &str,
        #[case] name: &str,
    ) {
        let code = MessageCode::parse(raw).unwrap();
        assert_eq!(
            (code.namespace(), code.name(), code.is_well_formed()),
            (namespace, name, true)
        );
    }

    #[rstest]
    #[case::empty("")]
    #[case::no_dot("nodot")]
    #[case::empty_namespace(".x")]
    #[case::empty_name("x.")]
    #[case::uppercase_namespace("A.b")]
    #[case::dash_in_namespace("a-b.c")]
    #[case::leading_digit_namespace("1a.b")]
    #[case::dash_in_name("a.b-c")]
    #[case::space_in_namespace("a b.c")]
    #[case::two_dots("a.b.c")]
    #[case::leading_underscore("_a.b")]
    #[case::uppercase_name("a.Ab")]
    fn parse_rejects_malformed_input(#[case] raw: &str) {
        assert!(MessageCode::parse(raw).is_err());
    }

    #[test]
    fn display_writes_dotted_string() {
        assert_eq!(sample_code().to_string(), "obs.scene_missing");
    }

    #[test]
    fn serde_round_trips_through_dotted_string() {
        let code = sample_code();
        assert_eq!(
            (to_json(&code), round_trip(&code)),
            (json!("obs.scene_missing"), code)
        );
    }

    #[rstest]
    #[case::no_dot(json!("nodot"))]
    #[case::uppercase(json!("A.b"))]
    #[case::two_dots(json!("a.b.c"))]
    #[case::empty(json!(""))]
    #[case::non_string(json!(5))]
    fn deserialize_rejects_malformed_value(#[case] raw: Value) {
        assert!(serde_json::from_value::<MessageCode>(raw).is_err());
    }

    #[test]
    fn ftl_key_is_prefixed() {
        assert_eq!(sample_code().ftl_key(), "msg-obs-scene_missing");
    }

    #[test]
    fn ftl_key_is_distinct_per_code() {
        let keys: BTreeSet<_> = [
            "obs.scene_missing",
            "obs.scene_missing_x",
            "obs_scene.missing",
        ]
        .iter()
        .map(|raw| MessageCode::parse(raw).unwrap().ftl_key())
        .collect();
        assert_eq!(keys.len(), 3);
    }

    #[test]
    fn from_static_with_well_formed_segments_is_well_formed() {
        assert!(MessageCode::from_static("a", "b").is_well_formed());
    }

    #[rstest]
    #[case::uppercase_namespace("Bad", "x")]
    #[case::dash_in_name("a", "b-c")]
    #[case::empty_namespace("", "x")]
    #[case::empty_name("a", "")]
    #[case::leading_digit_name("a", "1b")]
    fn from_static_with_malformed_segments_is_not_well_formed(
        #[case] namespace: &'static str,
        #[case] name: &'static str,
    ) {
        assert!(!MessageCode::from_static(namespace, name).is_well_formed());
    }
}

mod finite_float {
    use super::*;

    #[rstest]
    #[case::nan(f64::NAN)]
    #[case::positive_infinity(f64::INFINITY)]
    #[case::negative_infinity(f64::NEG_INFINITY)]
    fn new_rejects_non_finite_value(#[case] value: f64) {
        assert!(FiniteFloat::new(value).is_none());
    }

    #[rstest]
    #[case::null(Value::Null)]
    #[case::string(json!("1.0"))]
    fn deserialize_rejects_non_number(#[case] raw: Value) {
        assert!(serde_json::from_value::<FiniteFloat>(raw).is_err());
    }

    #[test]
    fn deserialize_keeps_finite_value() {
        assert_eq!(
            serde_json::from_value::<FiniteFloat>(json!(2.5))
                .unwrap()
                .get(),
            2.5
        );
    }
}

mod message_arg {
    use super::*;

    #[rstest]
    #[case::nan(f64::NAN, "NaN")]
    #[case::negative_infinity(f64::NEG_INFINITY, "-inf")]
    fn from_non_finite_f64_falls_back_to_verbatim_text(#[case] value: f64, #[case] text: &str) {
        assert_eq!(
            MessageArg::from(value),
            MessageArg::Verbatim(VerbatimText::new(text))
        );
    }

    #[test]
    fn from_finite_f64_is_float() {
        assert_eq!(
            MessageArg::from(1.5),
            MessageArg::Float(FiniteFloat::new(1.5).unwrap())
        );
    }

    #[rstest]
    #[case::u64_max(MessageArg::from(u64::MAX))]
    #[case::usize_max(MessageArg::from(usize::MAX))]
    fn from_unsigned_overflow_clamps_to_i64_max(#[case] arg: MessageArg) {
        assert_eq!(arg, MessageArg::Int(i64::MAX));
    }

    #[rstest]
    #[case::u64_at_i64_max(MessageArg::from(i64::MAX as u64), i64::MAX)]
    #[case::small_u64(MessageArg::from(7_u64), 7)]
    #[case::small_usize(MessageArg::from(7_usize), 7)]
    #[case::negative_i32(MessageArg::from(-3_i32), -3)]
    #[case::u32_max(MessageArg::from(u32::MAX), i64::from(u32::MAX))]
    fn from_in_range_integer_keeps_value(#[case] arg: MessageArg, #[case] expected: i64) {
        assert_eq!(arg, MessageArg::Int(expected));
    }

    #[rstest]
    #[case::int(MessageArg::Int(-4), json!({"int": -4}))]
    #[case::float(MessageArg::from(2.5), json!({"float": 2.5}))]
    #[case::datetime(
        MessageArg::Datetime(OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap()),
        json!({"datetime": "2023-11-14T22:13:20Z"})
    )]
    #[case::duration(
        MessageArg::Duration(Duration::new(3, 5)),
        json!({"duration": {"secs": 3, "nanos": 5}})
    )]
    #[case::verbatim(MessageArg::Verbatim(VerbatimText::new("hi")), json!({"verbatim": "hi"}))]
    #[case::integration(
        MessageArg::Integration(IntegrationId::new("obs")),
        json!({"integration": "obs"})
    )]
    #[case::platform(MessageArg::Platform(PlatformId::YouTube), json!({"platform": "youtube"}))]
    #[case::value_kind(MessageArg::from(VariantKind::Datetime), json!({"value_kind": "datetime"}))]
    #[case::step_fields(
        MessageArg::StepFields {
            kind: "core.wait".to_owned(),
            keys: vec!["from".to_owned(), "to".to_owned()],
        },
        json!({"step_fields": {"kind": "core.wait", "keys": ["from", "to"]}})
    )]
    #[case::message(
        MessageArg::from(MessageRef::new(sample_code()).with_arg("n", 2_i64)),
        json!({"message": {"code": "obs.scene_missing", "args": {"n": {"int": 2}}}})
    )]
    fn round_trips_through_tagged_shape(#[case] arg: MessageArg, #[case] expected: Value) {
        assert_eq!((to_json(&arg), round_trip(&arg)), (expected, arg));
    }

    #[rstest]
    #[case::non_finite_float(json!({"float": null}))]
    #[case::unknown_variant(json!({"unknown": 1}))]
    fn deserialize_rejects_invalid_payload(#[case] raw: Value) {
        assert!(serde_json::from_value::<MessageArg>(raw).is_err());
    }
}

mod upstream_detail {
    use super::*;

    #[rstest]
    #[case::padded("  boom \n", "boom")]
    #[case::empty("", "")]
    #[case::blank("   ", "")]
    fn from_redacted_trims_whitespace(#[case] raw: &str, #[case] expected: &str) {
        assert_eq!(UpstreamDetail::from_redacted(raw).as_str(), expected);
    }

    #[rstest]
    #[case::at_limit(MAX_UPSTREAM_DETAIL_CHARS, "a".repeat(MAX_UPSTREAM_DETAIL_CHARS))]
    #[case::one_over(
        MAX_UPSTREAM_DETAIL_CHARS + 1,
        format!("{}...", "a".repeat(MAX_UPSTREAM_DETAIL_CHARS))
    )]
    fn from_redacted_truncates_past_limit_with_marker(
        #[case] len: usize,
        #[case] expected: String,
    ) {
        assert_eq!(
            UpstreamDetail::from_redacted("a".repeat(len)).as_str(),
            expected
        );
    }

    #[test]
    fn truncation_counts_chars_on_multibyte_boundaries() {
        let input = "я".repeat(MAX_UPSTREAM_DETAIL_CHARS + 10);
        assert_eq!(
            UpstreamDetail::from_redacted(input).as_str(),
            format!("{}...", "я".repeat(MAX_UPSTREAM_DETAIL_CHARS))
        );
    }

    #[test]
    fn trims_before_measuring_length() {
        let padded = format!("  {}  ", "b".repeat(MAX_UPSTREAM_DETAIL_CHARS));
        assert_eq!(
            UpstreamDetail::from_redacted(padded).as_str(),
            "b".repeat(MAX_UPSTREAM_DETAIL_CHARS)
        );
    }

    #[test]
    fn deserialize_caps_overlong_input() {
        let raw = "z".repeat(MAX_UPSTREAM_DETAIL_CHARS * 3);
        let detail: UpstreamDetail = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(
            detail.as_str(),
            format!("{}...", "z".repeat(MAX_UPSTREAM_DETAIL_CHARS))
        );
    }

    #[test]
    fn debug_shows_only_length() {
        assert_eq!(
            format!("{:?}", UpstreamDetail::from_redacted(FAKE_TOKEN)),
            format!(
                "UpstreamDetail(<redacted len={}>)",
                FAKE_TOKEN.chars().count()
            )
        );
    }
}

mod verbatim_text {
    use super::*;

    #[test]
    fn debug_is_redacted() {
        assert_eq!(
            format!("{:?}", VerbatimText::new(FAKE_TOKEN)),
            format!(
                "VerbatimText(<redacted len={}>)",
                FAKE_TOKEN.chars().count()
            )
        );
    }

    #[test]
    fn serializes_transparently() {
        let text = VerbatimText::new(FAKE_TOKEN);
        assert_eq!(
            (to_json(&text), round_trip(&text)),
            (json!(FAKE_TOKEN), text)
        );
    }
}

mod message_ref {
    use super::*;

    #[test]
    fn full_ref_round_trips_through_wire_shape() {
        let message = MessageRef::new(sample_code())
            .with_arg("count", 3_i64)
            .with_arg("who", VerbatimText::new("neo"))
            .with_detail(UpstreamDetail::from_redacted("boom"));
        assert_eq!(
            (to_json(&message), round_trip(&message)),
            (
                json!({
                    "code": "obs.scene_missing",
                    "args": {"count": {"int": 3}, "who": {"verbatim": "neo"}},
                    "detail": "boom",
                }),
                message
            )
        );
    }

    #[test]
    fn omits_empty_optional_fields() {
        assert_eq!(
            to_json(&MessageRef::new(sample_code())),
            json!({"code": "obs.scene_missing"})
        );
    }

    #[test]
    fn defaults_missing_optional_fields() {
        let back: MessageRef =
            serde_json::from_value(json!({"code": "obs.scene_missing"})).unwrap();
        assert_eq!(back, MessageRef::new(sample_code()));
    }

    #[test]
    fn with_arg_replaces_existing_value_for_same_name() {
        let message = MessageRef::new(sample_code())
            .with_arg("n", 1_i64)
            .with_arg("n", 2_i64);
        assert_eq!(
            (message.arg("n"), message.args().count()),
            (Some(&MessageArg::Int(2)), 1)
        );
    }

    #[test]
    fn args_iterate_sorted_by_name() {
        let message = MessageRef::new(sample_code())
            .with_arg("zeta", 1_i64)
            .with_arg("alpha", 2_i64)
            .with_arg("mid", 3_i64);
        let names: Vec<_> = message.args().map(|(name, _)| name).collect();
        assert_eq!(names, ["alpha", "mid", "zeta"]);
    }

    #[test]
    fn arg_returns_none_for_missing_name() {
        let message = MessageRef::new(sample_code()).with_arg("present", 1_i64);
        assert!(message.arg("missing").is_none());
    }

    #[test]
    fn upstream_failure_uses_common_code_with_detail() {
        let message = MessageRef::upstream_failure(UpstreamDetail::from_redacted("502"));
        assert_eq!(
            (
                message.code(),
                message.detail().map(UpstreamDetail::as_str),
                message.args().count()
            ),
            (&UPSTREAM_FAILURE, Some("502"), 0)
        );
    }

    #[rstest]
    #[case::malformed_code(json!({"code": "NoDot"}))]
    #[case::missing_code(json!({}))]
    fn deserialize_rejects_invalid_code(#[case] raw: Value) {
        assert!(serde_json::from_value::<MessageRef>(raw).is_err());
    }

    #[rstest]
    #[case::verbatim_arg("s3cr3t")]
    #[case::detail("denied")]
    fn debug_leaks_no_sensitive_text(#[case] planted: &str) {
        let message = MessageRef::new(sample_code())
            .with_arg("who", VerbatimText::new(FAKE_TOKEN))
            .with_detail(UpstreamDetail::from_redacted(format!(
                "denied {FAKE_TOKEN}"
            )));
        assert!(!format!("{message:?}").contains(planted));
    }
}

#[rstest]
#[case::message(
    UserText::from(MessageRef::new(sample_code())),
    json!({"message": {"code": "obs.scene_missing"}})
)]
#[case::verbatim(UserText::from(VerbatimText::new("hello")), json!({"verbatim": "hello"}))]
fn user_text_serializes_as_externally_tagged_variant(
    #[case] text: UserText,
    #[case] expected: Value,
) {
    assert_eq!((to_json(&text), round_trip(&text)), (expected, text));
}

mod message_catalog {
    use super::*;

    const DUPLICATED: &[MessageCode] = &[
        MessageCode::from_static("ns", "one"),
        MessageCode::from_static("ns", "one"),
    ];
    const FOREIGN: &[MessageCode] = &[MessageCode::from_static("other", "one")];
    const BAD_CODE: &[MessageCode] = &[MessageCode::from_static("ns", "Bad-Name")];
    const GOOD: &[MessageCode] = &[
        MessageCode::from_static("ns", "one"),
        MessageCode::from_static("ns", "two"),
    ];

    fn catalog(namespace: &'static str, codes: &'static [MessageCode]) -> MessageCatalog {
        MessageCatalog {
            namespace,
            codes,
            en_ftl: "",
            uk_ftl: "",
        }
    }

    #[rstest]
    #[case::with_codes(GOOD)]
    #[case::empty(&[])]
    fn check_accepts_valid_catalog(#[case] codes: &'static [MessageCode]) {
        assert_eq!(catalog("ns", codes).check(), Ok(()));
    }

    #[rstest]
    #[case::malformed_namespace("Bad-Ns", GOOD, TypesError::MalformedNamespace("Bad-Ns"))]
    #[case::empty_namespace("", GOOD, TypesError::MalformedNamespace(""))]
    #[case::malformed_code("ns", BAD_CODE, TypesError::MalformedCode(BAD_CODE[0].clone()))]
    #[case::foreign_code(
        "ns",
        FOREIGN,
        TypesError::ForeignCode { namespace: "ns", code: FOREIGN[0].clone() }
    )]
    #[case::duplicate_code("ns", DUPLICATED, TypesError::DuplicateCode(DUPLICATED[0].clone()))]
    fn check_reports_error_variant(
        #[case] namespace: &'static str,
        #[case] codes: &'static [MessageCode],
        #[case] expected: TypesError,
    ) {
        assert_eq!(catalog(namespace, codes).check(), Err(expected));
    }

    #[test]
    fn ftl_keys_follow_code_order() {
        let keys: Vec<_> = catalog("ns", GOOD).ftl_keys().collect();
        assert_eq!(keys, ["msg-ns-one", "msg-ns-two"]);
    }

    mod plain_text {
        use super::*;

        const ONE: MessageCode = MessageCode::from_static("ns", "one");

        fn with_ftl(en_ftl: &'static str, uk_ftl: &'static str) -> MessageCatalog {
            MessageCatalog {
                namespace: "ns",
                codes: GOOD,
                en_ftl,
                uk_ftl,
            }
        }

        #[rstest]
        #[case::english(NamesLanguage::En, "One")]
        #[case::ukrainian(NamesLanguage::Uk, "Один")]
        fn reads_value_from_language_ftl(#[case] language: NamesLanguage, #[case] expected: &str) {
            let catalog = with_ftl("msg-ns-one = One", "msg-ns-one = Один");

            assert_eq!(
                catalog.plain_text(&ONE, language).as_deref(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::padded("msg-ns-zero = Zero\nmsg-ns-one   =   One  ")]
        #[case::unspaced("msg-ns-one=One")]
        fn trims_whitespace_around_value(#[case] en_ftl: &'static str) {
            let catalog = with_ftl(en_ftl, "");

            assert_eq!(
                catalog.plain_text(&ONE, NamesLanguage::En).as_deref(),
                Some("One")
            );
        }

        #[rstest]
        #[case::missing_key("msg-ns-two = Two")]
        #[case::empty_value("msg-ns-one =")]
        #[case::longer_key_sharing_prefix("msg-ns-one_more = More")]
        #[case::commented_out("# msg-ns-one = One")]
        fn returns_none_when_no_single_line_value_exists(#[case] en_ftl: &'static str) {
            let catalog = with_ftl(en_ftl, "msg-ns-one = Один");

            assert_eq!(catalog.plain_text(&ONE, NamesLanguage::En), None);
        }
    }
}

mod common_catalog {
    use super::*;

    fn ftl_entries(source: &str) -> BTreeMap<String, String> {
        source
            .lines()
            .filter(|line| !line.starts_with(char::is_whitespace) && !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .map(|(id, value)| (id.trim().to_owned(), value.trim().to_owned()))
            .filter(|(id, _)| !id.is_empty())
            .collect()
    }

    fn catalog_keys() -> BTreeSet<String> {
        COMMON_MESSAGES.ftl_keys().collect()
    }

    #[test]
    fn is_valid() {
        assert_eq!(COMMON_MESSAGES.check(), Ok(()));
    }

    #[rstest]
    #[case::english(COMMON_MESSAGES.en_ftl)]
    #[case::ukrainian(COMMON_MESSAGES.uk_ftl)]
    fn locale_defines_exactly_catalog_keys(#[case] source: &str) {
        let defined: BTreeSet<String> = ftl_entries(source).into_keys().collect();
        assert_eq!(defined, catalog_keys());
    }

    #[rstest]
    #[case::upstream_failure(UPSTREAM_FAILURE)]
    #[case::integration_disabled(forge_types::INTEGRATION_DISABLED)]
    #[case::no_chat_platform_enabled(forge_types::NO_CHAT_PLATFORM_ENABLED)]
    #[case::no_whisper_platform_enabled(forge_types::NO_WHISPER_PLATFORM_ENABLED)]
    #[case::whispers_unsupported(forge_types::WHISPERS_UNSUPPORTED)]
    #[case::unknown_chat_target(forge_types::UNKNOWN_CHAT_TARGET)]
    fn lists_code(#[case] code: MessageCode) {
        assert!(catalog_keys().contains(&code.ftl_key()));
    }

    #[rstest]
    #[case::english(COMMON_MESSAGES.en_ftl)]
    #[case::ukrainian(COMMON_MESSAGES.uk_ftl)]
    fn every_translation_is_non_empty(#[case] source: &str) {
        let empty: Vec<String> = ftl_entries(source)
            .into_iter()
            .filter(|(_, value)| value.is_empty())
            .map(|(id, _)| id)
            .collect();
        assert_eq!(empty, Vec::<String>::new());
    }

    #[test]
    fn every_translation_differs_between_locales() {
        let english = ftl_entries(COMMON_MESSAGES.en_ftl);
        let ukrainian = ftl_entries(COMMON_MESSAGES.uk_ftl);
        let untranslated: Vec<&String> = english
            .iter()
            .filter(|(id, value)| ukrainian.get(*id) == Some(*value))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(untranslated, Vec::<&String>::new());
    }
}
