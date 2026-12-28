#![expect(clippy::unwrap_used, reason = "helpers outside #[test] functions")]

use std::collections::BTreeMap;
use std::time::Duration;

use forge_registry::{
    AmountUnit, BlankableSelectField, ChainLayout, CodeField, CodeKind, CodeLanguage,
    ConfigProblem, ConfigReason, ConfigSpec, DateTimeField, DeclaredField, DependentSelectField,
    DurationBounds, DurationField, DynamicSelectField, EncodedTextField, FormField, Interpolation,
    JsonObjectField, LinesField, ListedChoiceField, OptionalField, OptionalSwitch, StepChainField,
    TemplateEncoding, TemplateField, TextEditor, TextField, TypedField, UnitAmountBounds,
    UnitAmountField, ValueBounds, ValueField,
};
use forge_types::{ActionId, ArgStack, MessageCode, MessageRef, SubActionConfig, Variant};
use rstest::rstest;
use serde_json::json;
use time::OffsetDateTime;

const SCRIPT: CodeField = CodeField {
    key: "script",
    label: "Script",
    language: CodeLanguage::Rhai,
    kind: CodeKind::Script,
    default: "1 + 1",
    required: true,
};
const NOTES: CodeField = CodeField {
    key: "notes",
    label: "Notes",
    language: CodeLanguage::Json,
    kind: CodeKind::Expression,
    default: "",
    required: false,
};
const ACTION: DynamicSelectField<ActionId> =
    DynamicSelectField::new("action_id", "Action", "action.ids");
const MAYBE_ACTION: BlankableSelectField<ActionId> =
    BlankableSelectField::new("fallback_id", "Fallback", "action.ids");
const SOURCE: DependentSelectField = DependentSelectField {
    key: "source",
    label: "Source",
    options_prefix: "obs.sources.",
    depends_on: "scene",
};
const HOLD: DurationField = DurationField {
    key: "hold",
    label: "Hold",
    default: 5,
    bounds: DurationBounds::in_seconds(1, 60),
};
const GRACE: DurationField = DurationField {
    key: "grace",
    label: "Grace",
    default: 2,
    bounds: DurationBounds::in_minutes(1, 10),
};
const WHEN: DateTimeField = DateTimeField {
    key: "when",
    label: "When",
    default: "",
};
const BODY: StepChainField = StepChainField {
    key: "body",
    label: "Body",
    layout: ChainLayout::Steps,
    seeds_empty_list: true,
};
const CASES: StepChainField = StepChainField {
    key: "cases",
    label: "Cases",
    layout: ChainLayout::Cases,
    seeds_empty_list: false,
};
const PAYLOAD: JsonObjectField = JsonObjectField {
    key: "payload",
    label: "Payload",
    default: "{}",
};
const GREETING: TemplateField = TemplateField {
    key: "greeting",
    label: "Greeting",
    placeholder: "",
    default: "hi %who%",
    required: true,
};
const VALUE: ValueField = ValueField {
    key: "value",
    label: "Value",
    placeholder: "",
    default: "",
};
const ITEMS: LinesField = LinesField {
    key: "items",
    label: "Items",
};
const SLOT: ListedChoiceField = ListedChoiceField {
    key: "slot",
    label: "Slot",
    default: "donation",
    options: slots,
};
const MINUTES: AmountUnit = AmountUnit {
    value: "minutes",
    base_units: 60,
};
const HOURS: AmountUnit = AmountUnit {
    value: "hours",
    base_units: 3_600,
};
const DELAY_BOUNDS: UnitAmountBounds = UnitAmountBounds {
    min: 1,
    max_base_units: 7_200,
    units: &[MINUTES, HOURS],
};
const DELAY: UnitAmountField = UnitAmountField {
    key: "delay_amount",
    unit_key: "delay_unit",
    label: "Run after",
    bounds: DELAY_BOUNDS,
    default_amount: 10,
    default_unit: "minutes",
};
const LATE: OptionalField<DurationField> = OptionalField {
    field: GRACE,
    switch: OptionalSwitch::Toggle {
        key: "skip_late",
        label: "Skip when late",
        default_on: false,
    },
};
const CAPTION: OptionalField<TextField> = OptionalField {
    field: TextField {
        key: "caption",
        label: "Caption",
        editor: TextEditor::Line { placeholder: "" },
        default: "none",
        required: true,
    },
    switch: OptionalSwitch::Toggle {
        key: "show_caption",
        label: "Show a caption",
        default_on: true,
    },
};
const EVERY_KIND: ConfigSpec = ConfigSpec::new(&[
    &SCRIPT,
    &ACTION,
    &MAYBE_ACTION,
    &SOURCE,
    &HOLD,
    &WHEN,
    &BODY,
    &CASES,
    &PAYLOAD,
    &GREETING,
    &VALUE,
    &ITEMS,
    &SLOT,
    &DELAY,
    &LATE,
    &CAPTION,
]);

fn slots() -> &'static [&'static str] {
    &["donation", "now_playing"]
}

const ACTION_ULID: &str = "01JBZ8Q4T5N7W3K2M9X6V1R0AA";
const UNIX_SECS: i64 = 1_790_000_000;

fn instant() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(UNIX_SECS).unwrap()
}

fn action() -> ActionId {
    ACTION_ULID.parse().unwrap()
}

fn args() -> ArgStack {
    ArgStack::new()
        .set("who".to_owned(), text("ann"))
        .set("n".to_owned(), Variant::Int(7))
        .set("picked".to_owned(), text(ACTION_ULID))
        .set("nothing".to_owned(), text(""))
        .set("at".to_owned(), Variant::Datetime(instant()))
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn stored(key: &str, value: Variant) -> SubActionConfig {
    SubActionConfig::from([(key.to_owned(), value)])
}

fn read<F: TypedField>(field: &F, value: Variant) -> Result<F::Value, ConfigProblem> {
    field.read(&stored(field.key(), value), &args())
}

fn deferred<F: TypedField>(field: &F, value: Variant) -> Result<Option<F::Value>, ConfigProblem> {
    field.peek(&stored(field.key(), value), Interpolation::Deferred)
}

fn rejected<T>(key: &str, reason: ConfigReason) -> Result<T, ConfigProblem> {
    Err(ConfigProblem::field(key, reason))
}

fn config_code(name: &'static str) -> ConfigReason {
    ConfigReason::Coded(MessageRef::new(MessageCode::from_static("config", name)))
}

fn not_a_known_entry() -> ConfigReason {
    config_code("unknown_entry")
}

const AWKWARD_MESSAGE: &str = "say \"hi\" to C:\\temp\nnext line";

fn json_args() -> ArgStack {
    args()
        .set("msg".to_owned(), text(AWKWARD_MESSAGE))
        .set("ratio".to_owned(), Variant::Float(1.5))
        .set("on".to_owned(), Variant::Bool(true))
        .set(
            "obj".to_owned(),
            Variant::Object(BTreeMap::from([("k".to_owned(), Variant::Int(1))])),
        )
        .set(
            "list".to_owned(),
            Variant::Array(vec![text("a"), Variant::Int(2)]),
        )
}

fn json_map(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    value.as_object().unwrap().clone()
}

fn read_json(template: &str) -> Result<serde_json::Map<String, serde_json::Value>, ConfigProblem> {
    PAYLOAD.read(&stored("payload", text(template)), &json_args())
}

fn json_problem_named(result: &Result<impl std::fmt::Debug, ConfigProblem>, name: &str) -> bool {
    matches!(
        result,
        Err(ConfigProblem {
            reason: ConfigReason::Coded(message),
            ..
        }) if message.code().name() == name
    )
}

fn late_config(on: Variant, grace: Variant) -> SubActionConfig {
    SubActionConfig::from([("skip_late".to_owned(), on), ("grace".to_owned(), grace)])
}

fn delay_config(amount: Variant, unit: Option<Variant>) -> SubActionConfig {
    let mut config = stored("delay_amount", amount);
    if let Some(unit) = unit {
        config.insert("delay_unit".to_owned(), unit);
    }
    config
}

mod every_field_kind {
    use super::*;

    #[test]
    fn seeds_its_stored_default_shape() {
        let expected = SubActionConfig::from([
            ("script".to_owned(), text("1 + 1")),
            ("action_id".to_owned(), text("")),
            ("fallback_id".to_owned(), text("")),
            ("source".to_owned(), text("")),
            ("hold".to_owned(), Variant::Int(5)),
            ("when".to_owned(), text("")),
            ("body".to_owned(), Variant::Array(Vec::new())),
            ("payload".to_owned(), text("{}")),
            ("greeting".to_owned(), text("hi %who%")),
            ("value".to_owned(), text("")),
            ("items".to_owned(), text("")),
            ("slot".to_owned(), text("donation")),
            ("delay_amount".to_owned(), Variant::Int(10)),
            ("delay_unit".to_owned(), text("minutes")),
            ("skip_late".to_owned(), Variant::Bool(false)),
            ("grace".to_owned(), Variant::Int(2)),
            ("show_caption".to_owned(), Variant::Bool(true)),
            ("caption".to_owned(), text("none")),
        ]);

        assert_eq!(EVERY_KIND.default_config(), expected);
    }

    #[rstest]
    #[case::code("script", |field| matches!(
        field,
        FormField::Code { language: CodeLanguage::Rhai, kind: CodeKind::Script, .. }
    ))]
    #[case::dynamic_select("action_id", |field| matches!(
        field,
        FormField::DynamicSelect { options_key: "action.ids", .. }
    ))]
    #[case::blankable_select("fallback_id", |field| matches!(
        field,
        FormField::DynamicSelect { options_key: "action.ids", .. }
    ))]
    #[case::dependent_select("source", |field| matches!(
        field,
        FormField::DependentSelect { options_prefix: "obs.sources.", depends_on: "scene", .. }
    ))]
    #[case::duration("hold", |field| matches!(
        field,
        FormField::Duration { bounds, .. } if bounds == HOLD.bounds
    ))]
    #[case::date_time("when", |field| matches!(field, FormField::DateTime { .. }))]
    #[case::step_chain("body", |field| matches!(field, FormField::SubChain { .. }))]
    #[case::case_chain("cases", |field| matches!(field, FormField::CaseList { .. }))]
    #[case::json_object("payload", |field| matches!(field, FormField::TextArea { .. }))]
    #[case::template("greeting", |field| matches!(field, FormField::Text { .. }))]
    #[case::lines("items", |field| matches!(field, FormField::TextArea { .. }))]
    #[case::listed_choice("slot", |field| matches!(
        field,
        FormField::Select { options: ["donation", "now_playing"], .. }
    ))]
    #[case::unit_amount("delay_amount", |field| matches!(
        field,
        FormField::UnitAmount { unit_key: "delay_unit", bounds, .. } if bounds == DELAY_BOUNDS
    ))]
    fn offers_its_own_editor(#[case] key: &str, #[case] is_expected: fn(FormField) -> bool) {
        let fields = EVERY_KIND.form_fields();

        let offered = fields
            .iter()
            .find(|field| field.key() == key)
            .unwrap_or_else(|| panic!("no form field for {key}"))
            .clone();

        assert!(is_expected(offered));
    }

    #[test]
    fn default_config_validates_once_required_selections_are_filled() {
        let mut config = EVERY_KIND.default_config();
        config.insert("action_id".to_owned(), text(ACTION_ULID));
        config.insert("source".to_owned(), text("Camera"));
        config.insert("when".to_owned(), text("2026-10-29T12:00:00Z"));

        assert_eq!(
            EVERY_KIND.validate(&config, Interpolation::Deferred),
            Ok(())
        );
    }
}

mod code_field {
    use super::*;

    #[rstest]
    #[case::reference("%who% + 1")]
    #[case::padded_lines("  let x = 1;\n")]
    #[case::lone_percent("100%")]
    fn returns_text_raw_without_interpolating(#[case] value: &str) {
        assert_eq!(read(&SCRIPT, text(value)), Ok(value.to_owned()));
    }

    #[test]
    fn required_refuses_blank() {
        assert_eq!(
            read(&SCRIPT, text(" \n ")),
            rejected("script", ConfigReason::Required)
        );
    }

    #[test]
    fn optional_keeps_blank_text() {
        assert_eq!(read(&NOTES, text(" \n ")), Ok(" \n ".to_owned()));
    }

    #[rstest]
    #[case::required_int(&SCRIPT, Variant::Int(1))]
    #[case::optional_bool(&NOTES, Variant::Bool(true))]
    fn refuses_non_text(#[case] field: &CodeField, #[case] value: Variant) {
        assert_eq!(
            read(field, value),
            rejected(field.key, ConfigReason::NotText)
        );
    }
}

mod dynamic_select {
    use super::*;

    #[rstest]
    #[case::literal(text(ACTION_ULID))]
    #[case::padded_literal(text(&format!(" {ACTION_ULID}\t")))]
    #[case::reference(text("%picked%"))]
    fn reads_entry(#[case] value: Variant) {
        assert_eq!(read(&ACTION, value), Ok(action()));
    }

    #[rstest]
    #[case::empty(text(""), ConfigReason::Required)]
    #[case::blank(text("   "), ConfigReason::Required)]
    #[case::reference_to_blank(text("%nothing%"), ConfigReason::Required)]
    #[case::unknown_literal(text("not-an-action-typed-by-a-viewer"), not_a_known_entry())]
    #[case::unknown_reference(text("%missing%"), not_a_known_entry())]
    #[case::non_text(Variant::Int(3), ConfigReason::NotText)]
    fn refuses_unusable_value(#[case] value: Variant, #[case] reason: ConfigReason) {
        assert_eq!(read(&ACTION, value), rejected("action_id", reason));
    }

    #[test]
    fn refusal_does_not_echo_typed_value() {
        let problem = read(&ACTION, text("not-an-action-typed-by-a-viewer")).unwrap_err();

        assert!(!problem.to_string().contains("viewer"));
    }

    #[test]
    fn deferred_peek_skips_reference() {
        assert_eq!(deferred(&ACTION, text("%picked%")), Ok(None));
    }

    #[test]
    fn deferred_peek_refuses_unknown_literal() {
        assert_eq!(
            deferred(&ACTION, text("nope")),
            rejected("action_id", not_a_known_entry())
        );
    }

    #[test]
    fn with_default_reads_it_when_key_is_absent() {
        let with_default = ACTION.with_default(ACTION_ULID);

        assert_eq!(
            with_default.read(&SubActionConfig::new(), &args()),
            Ok(action())
        );
    }
}

mod blankable_select {
    use super::*;

    #[rstest]
    #[case::empty("")]
    #[case::blank("  ")]
    #[case::reference_to_blank("%nothing%")]
    fn reads_blank_as_none(#[case] value: &str) {
        assert_eq!(read(&MAYBE_ACTION, text(value)), Ok(None));
    }

    #[rstest]
    #[case::literal(ACTION_ULID)]
    #[case::reference("%picked%")]
    fn reads_known_entry_as_some(#[case] value: &str) {
        assert_eq!(read(&MAYBE_ACTION, text(value)), Ok(Some(action())));
    }

    #[rstest]
    #[case::unknown_entry(text("nope"), not_a_known_entry())]
    #[case::non_text(Variant::Bool(false), ConfigReason::NotText)]
    fn refuses_unusable_value(#[case] value: Variant, #[case] reason: ConfigReason) {
        assert_eq!(read(&MAYBE_ACTION, value), rejected("fallback_id", reason));
    }
}

mod dependent_select {
    use super::*;

    #[rstest]
    #[case::padded_literal(" Camera ", "Camera")]
    #[case::template("%who% cam", "ann cam")]
    fn reads_trimmed_text(#[case] value: &str, #[case] expected: &str) {
        assert_eq!(read(&SOURCE, text(value)), Ok(expected.to_owned()));
    }

    #[rstest]
    #[case::empty(text(""), ConfigReason::Required)]
    #[case::reference_to_blank(text("%nothing%"), ConfigReason::Required)]
    #[case::non_text(Variant::Int(2), ConfigReason::NotText)]
    fn refuses_unusable_value(#[case] value: Variant, #[case] reason: ConfigReason) {
        assert_eq!(read(&SOURCE, value), rejected("source", reason));
    }
}

mod duration_field {
    use super::*;

    #[rstest]
    #[case::padded_text(&HOLD, text(" 30 "), 30)]
    #[case::reference(&HOLD, text("%n%"), 7)]
    #[case::minutes(&GRACE, Variant::Int(2), 120)]
    fn converts_amount_from_its_base_unit(
        #[case] field: &DurationField,
        #[case] value: Variant,
        #[case] secs: u64,
    ) {
        assert_eq!(read(field, value), Ok(Duration::from_secs(secs)));
    }

    #[rstest]
    #[case::seconds_minimum(&HOLD, 1, 1)]
    #[case::seconds_maximum(&HOLD, 60, 60)]
    #[case::minutes_maximum(&GRACE, 10, 600)]
    fn admits_bound(#[case] field: &DurationField, #[case] amount: i64, #[case] secs: u64) {
        assert_eq!(
            read(field, Variant::Int(amount)),
            Ok(Duration::from_secs(secs))
        );
    }

    #[rstest]
    #[case::one_below_minimum(Variant::Int(0))]
    #[case::one_above_maximum(Variant::Int(61))]
    #[case::negative(Variant::Int(-1))]
    #[case::int_minimum(Variant::Int(i64::MIN))]
    #[case::text_above_maximum(text("61"))]
    fn fails_past_bound_instead_of_clamping(#[case] value: Variant) {
        assert_eq!(
            read(&HOLD, value),
            rejected(
                "hold",
                ConfigReason::OutOfRange(ValueBounds::between(1, 60))
            )
        );
    }

    #[rstest]
    #[case::empty(text(""), ConfigReason::Required)]
    #[case::reference_to_blank(text("%nothing%"), ConfigReason::Required)]
    #[case::word(text("five"), ConfigReason::NotANumber)]
    #[case::fraction_text(text("1.5"), ConfigReason::NotANumber)]
    #[case::float(Variant::Float(1.0), ConfigReason::NotANumber)]
    #[case::bool(Variant::Bool(true), ConfigReason::NotANumber)]
    fn refuses_unusable_value(#[case] value: Variant, #[case] reason: ConfigReason) {
        assert_eq!(read(&HOLD, value), rejected("hold", reason));
    }

    #[test]
    fn deferred_peek_skips_reference() {
        assert_eq!(deferred(&HOLD, text("%n%")), Ok(None));
    }

    #[test]
    fn peek_against_arguments_checks_resolved_reference() {
        let too_big = ArgStack::new().set("n".to_owned(), Variant::Int(61));

        assert_eq!(
            HOLD.peek(
                &stored("hold", text("%n%")),
                Interpolation::Against(&too_big)
            ),
            rejected(
                "hold",
                ConfigReason::OutOfRange(ValueBounds::between(1, 60))
            )
        );
    }
}

mod date_time_field {
    use super::*;

    #[rstest]
    #[case::datetime(Variant::Datetime(instant()))]
    #[case::unix_seconds(Variant::Int(UNIX_SECS))]
    #[case::rfc3339_text(text("2026-09-21T14:13:20Z"))]
    #[case::padded_unix_seconds_text(text(&format!(" {UNIX_SECS} ")))]
    #[case::reference(text("%at%"))]
    fn reads_accepted_spelling_of_instant(#[case] value: Variant) {
        assert_eq!(read(&WHEN, value), Ok(instant()));
    }

    #[rstest]
    #[case::empty(text(""), ConfigReason::Required)]
    #[case::reference_to_blank(text("%nothing%"), ConfigReason::Required)]
    #[case::unreadable(text("next tuesday"), config_code("not_a_datetime"))]
    #[case::non_text(Variant::Bool(true), ConfigReason::NotText)]
    #[case::out_of_range(Variant::Int(i64::MAX), config_code("timestamp_out_of_range"))]
    fn refuses_unusable_value(#[case] value: Variant, #[case] reason: ConfigReason) {
        assert_eq!(read(&WHEN, value), rejected("when", reason));
    }
}

mod step_chain_field {
    use super::*;

    #[rstest]
    #[case::absent(SubActionConfig::new())]
    #[case::listed(stored("body", Variant::Array(Vec::new())))]
    fn accepts_chain(#[case] config: SubActionConfig) {
        assert_eq!(BODY.check(&config, Interpolation::Deferred), Ok(()));
    }

    #[rstest]
    #[case::int(Variant::Int(7))]
    #[case::list_text(text("[]"))]
    fn refuses_non_list(#[case] value: Variant) {
        assert_eq!(
            BODY.check(&stored("body", value), Interpolation::Deferred),
            Err(ConfigProblem::field("body", config_code("not_a_step_list")))
        );
    }
}

mod json_object_field {
    use super::*;

    #[test]
    fn parses_nested_objects_keeping_nulls() {
        assert_eq!(
            read(&PAYLOAD, text(r#"{"a": null, "b": {"c": [1, "x"]}}"#)),
            Ok(json_map(json!({"a": null, "b": {"c": [1, "x"]}})))
        );
    }

    #[test]
    fn substitutes_reference_inside_string() {
        assert_eq!(
            read_json(r#"{"who": "hi %who%!"}"#),
            Ok(json_map(json!({"who": "hi ann!"})))
        );
    }

    #[test]
    fn escapes_awkward_value_inside_string() {
        assert_eq!(
            read_json(r#"{"m": "%msg%", "after": %who%}"#),
            Ok(json_map(json!({"m": AWKWARD_MESSAGE, "after": "ann"})))
        );
    }

    #[rstest]
    #[case::escaped_quotes(r#"{"q": "say \"%who%\""}"#, json!({"q": "say \"ann\""}))]
    #[case::escaped_backslash(r#"{"p": "C:\\", "w": %who%}"#, json!({"p": "C:\\", "w": "ann"}))]
    fn follows_escapes_written_in_template(
        #[case] template: &str,
        #[case] expected: serde_json::Value,
    ) {
        assert_eq!(read_json(template), Ok(json_map(expected)));
    }

    #[test]
    fn inserts_bare_reference_as_its_json_value() {
        assert_eq!(
            read_json(
                r#"{"n": %n%, "s": %who%, "f": %ratio%, "b": %on%, "o": %obj%, "l": %list%}"#
            ),
            Ok(json_map(json!({
                "n": 7,
                "s": "ann",
                "f": 1.5,
                "b": true,
                "o": {"k": 1},
                "l": ["a", 2],
            })))
        );
    }

    #[test]
    fn quotes_bare_formatted_reference_as_string() {
        assert_eq!(
            read_json(r#"{"n": %n:x%}"#),
            Ok(json_map(json!({"n": "7"})))
        );
    }

    #[test]
    fn keeps_unknown_reference_inside_string_verbatim() {
        assert_eq!(
            read_json(r#"{"g": "%ghost%"}"#),
            Ok(json_map(json!({"g": "%ghost%"})))
        );
    }

    #[test]
    fn refuses_unknown_bare_reference_as_not_json() {
        assert!(json_problem_named(
            &read_json(r#"{"g": %ghost%}"#),
            "not_json"
        ));
    }

    #[rstest]
    #[case::injection_attempt(r#"", "evil": true, "x": ""#)]
    #[case::plain_letter("n")]
    fn leaves_reference_after_pending_escape_unresolved(#[case] msg: &str) {
        let scope = ArgStack::new().set("msg".to_owned(), text(msg));

        let result = PAYLOAD.read(&stored("payload", text(r#"{"text": "\%msg%"}"#)), &scope);

        assert!(json_problem_named(&result, "not_json"), "{result:?}");
    }

    #[test]
    fn read_keeps_percent_signs_that_are_not_references() {
        assert_eq!(
            read_json(r#"{"a":"50%","b":"20%"}"#),
            Ok(json_map(json!({"a": "50%", "b": "20%"})))
        );
    }

    #[test]
    fn deferred_peek_checks_text_whose_percent_signs_are_not_references() {
        assert_eq!(
            deferred(&PAYLOAD, text(r#"{"a":"50%","b":"20%"}"#)),
            Ok(Some(json_map(json!({"a": "50%", "b": "20%"}))))
        );
    }

    #[rstest]
    #[case::reference_inside_string(r#"{"text": "%who%"}"#)]
    #[case::bare_reference(r#"{"vol": %n%}"#)]
    fn deferred_peek_skips_text_with_references(#[case] template: &str) {
        assert_eq!(deferred(&PAYLOAD, text(template)), Ok(None));
    }

    #[test]
    fn deferred_peek_refuses_literal_non_object() {
        assert_eq!(
            deferred(&PAYLOAD, text("[1]")),
            rejected("payload", config_code("not_a_json_object"))
        );
    }

    #[test]
    fn optional_wrapper_renders_references_json_aware() {
        let optional_payload = OptionalField {
            field: PAYLOAD,
            switch: OptionalSwitch::SharedKey { label: None },
        };

        assert_eq!(
            optional_payload.read(&stored("payload", text(r#"{"m": "%msg%"}"#)), &json_args()),
            Ok(Some(json_map(json!({"m": AWKWARD_MESSAGE}))))
        );
    }

    #[rstest]
    #[case::empty("")]
    #[case::whitespace("  \n")]
    fn reads_blank_text_as_empty_object(#[case] value: &str) {
        assert_eq!(read(&PAYLOAD, text(value)), Ok(serde_json::Map::new()));
    }

    #[test]
    fn accepts_stored_object() {
        let stored_object = Variant::Object(BTreeMap::from([
            ("n".to_owned(), Variant::Int(2)),
            ("tags".to_owned(), Variant::Array(vec![text("a")])),
        ]));

        assert_eq!(
            read(&PAYLOAD, stored_object),
            Ok(json_map(json!({"n": 2, "tags": ["a"]})))
        );
    }

    #[rstest]
    #[case::array_text(text("[1]"), config_code("not_a_json_object"))]
    #[case::null_text(text("null"), config_code("not_a_json_object"))]
    #[case::string_text(text("\"x\""), config_code("not_a_json_object"))]
    #[case::int(Variant::Int(1), ConfigReason::NotText)]
    #[case::array(Variant::Array(Vec::new()), ConfigReason::NotText)]
    fn refuses_non_object(#[case] value: Variant, #[case] reason: ConfigReason) {
        assert_eq!(read(&PAYLOAD, value), rejected("payload", reason));
    }

    #[test]
    fn refuses_invalid_json_carrying_parser_detail() {
        assert!(matches!(
            read(&PAYLOAD, text("object{0}")),
            Err(ConfigProblem {
                reason: ConfigReason::Coded(message),
                ..
            }) if message.code().name() == "not_json" && message.detail().is_some()
        ));
    }
}

mod template_field {
    use super::*;

    #[test]
    fn returns_text_uninterpolated() {
        assert_eq!(read(&GREETING, text("hi %who%")), Ok("hi %who%".to_owned()));
    }

    #[rstest]
    #[case::blank(text("  "), ConfigReason::Required)]
    #[case::non_text(Variant::Int(1), ConfigReason::NotText)]
    fn refuses_unusable_value(#[case] value: Variant, #[case] reason: ConfigReason) {
        assert_eq!(read(&GREETING, value), rejected("greeting", reason));
    }
}

mod value_field {
    use super::*;

    #[rstest]
    #[case::int(Variant::Int(3))]
    #[case::bool(Variant::Bool(false))]
    #[case::plain_text(text("plain"))]
    fn keeps_typed_value(#[case] value: Variant) {
        assert_eq!(read(&VALUE, value.clone()), Ok(value));
    }

    #[rstest]
    #[case::text_reference("%who%!", "ann!")]
    #[case::int_reference("%n%", "7")]
    fn interpolates_reference_into_text(#[case] value: &str, #[case] expected: &str) {
        assert_eq!(read(&VALUE, text(value)), Ok(text(expected)));
    }

    #[test]
    fn deferred_peek_skips_reference() {
        assert_eq!(deferred(&VALUE, text("%who%")), Ok(None));
    }
}

mod lines_field {
    use super::*;

    #[rstest]
    #[case::two_lines("a\nb", vec![text("a"), text("b")])]
    #[case::crlf_and_blank_line("a\r\n\nb\n", vec![text("a"), text(""), text("b")])]
    #[case::empty("", Vec::new())]
    #[case::reference_kept_raw("%who%", vec![text("%who%")])]
    fn splits_text_into_one_entry_per_line(#[case] value: &str, #[case] expected: Vec<Variant>) {
        assert_eq!(read(&ITEMS, text(value)), Ok(expected));
    }

    #[test]
    fn keeps_stored_array() {
        let entries = vec![Variant::Int(1), text("x")];

        assert_eq!(read(&ITEMS, Variant::Array(entries.clone())), Ok(entries));
    }

    #[test]
    fn refuses_non_text_non_array() {
        assert_eq!(
            read(&ITEMS, Variant::Int(1)),
            rejected("items", ConfigReason::NotText)
        );
    }
}

mod listed_choice_field {
    use super::*;

    #[test]
    fn reads_exact_option() {
        assert_eq!(read(&SLOT, text("now_playing")), Ok("now_playing"));
    }

    #[rstest]
    #[case::empty(text(""))]
    #[case::padded(text(" donation"))]
    #[case::other_case(text("Donation"))]
    #[case::reference(text("%slot%"))]
    #[case::non_text(Variant::Int(0))]
    fn lists_options_for_anything_else(#[case] value: Variant) {
        assert_eq!(
            read(&SLOT, value),
            rejected("slot", ConfigReason::choices(["donation", "now_playing"]))
        );
    }
}

mod toggled_optional_field {
    use super::*;

    #[rstest]
    #[case::absent(SubActionConfig::new(), Ok(None))]
    #[case::switched_off(late_config(Variant::Bool(false), Variant::Int(3)), Ok(None))]
    #[case::switched_off_over_invalid_inner(
        late_config(Variant::Bool(false), text("not a number")),
        Ok(None)
    )]
    #[case::switched_on(
        late_config(Variant::Bool(true), Variant::Int(3)),
        Ok(Some(Duration::from_secs(180)))
    )]
    #[case::switched_on_by_reference(
        late_config(text("%switch%"), Variant::Int(3)),
        Ok(Some(Duration::from_secs(180)))
    )]
    #[case::switched_on_over_out_of_range_inner(
        late_config(Variant::Bool(true), Variant::Int(11)),
        rejected("grace", ConfigReason::OutOfRange(ValueBounds::between(1, 10)))
    )]
    #[case::unreadable_switch(
        late_config(text("yes"), Variant::Int(3)),
        rejected("skip_late", ConfigReason::choices(["true", "false"]))
    )]
    fn reads_inner_value_only_while_switched_on(
        #[case] config: SubActionConfig,
        #[case] expected: Result<Option<Duration>, ConfigProblem>,
    ) {
        let args = ArgStack::new().set("switch".to_owned(), text("true"));

        assert_eq!(LATE.read(&config, &args), expected);
    }

    #[test]
    fn switched_on_by_default_reads_its_inner_default() {
        assert_eq!(
            CAPTION.read(&SubActionConfig::new(), &ArgStack::new()),
            Ok(Some("none".to_owned()))
        );
    }

    #[rstest]
    #[case::referenced_switch(text("%switch%"), Ok(None))]
    #[case::switched_off(Variant::Bool(false), Ok(Some(None)))]
    #[case::switched_on(Variant::Bool(true), Ok(Some(Some(Duration::from_secs(180)))))]
    fn deferred_peek_defers_only_referenced_switch(
        #[case] on: Variant,
        #[case] expected: Result<Option<Option<Duration>>, ConfigProblem>,
    ) {
        assert_eq!(
            LATE.peek(&late_config(on, Variant::Int(3)), Interpolation::Deferred),
            expected
        );
    }

    #[test]
    fn offers_its_switch_around_inner_editor() {
        let FormField::Optional { key, label, inner } = TypedField::form_field(&LATE) else {
            panic!("expected an optional form field");
        };

        assert_eq!(
            (key, label, inner.key()),
            ("skip_late", "Skip when late", "grace")
        );
    }
}

mod shared_optional_field {
    use super::*;

    #[test]
    fn takes_explicit_label_over_inner_one() {
        let relabelled = OptionalField {
            field: GREETING,
            switch: OptionalSwitch::SharedKey {
                label: Some("Custom greeting"),
            },
        };
        let FormField::Optional { key, label, .. } = TypedField::form_field(&relabelled) else {
            panic!("expected an optional form field");
        };

        assert_eq!((key, label), ("greeting", "Custom greeting"));
    }
}

mod unit_amount_field {
    use super::*;

    #[rstest]
    #[case::default_unit(delay_config(Variant::Int(3), None), 180)]
    #[case::minutes_minimum(delay_config(Variant::Int(1), Some(text("minutes"))), 60)]
    #[case::minutes_maximum(delay_config(Variant::Int(120), Some(text("minutes"))), 7_200)]
    #[case::hours_maximum(delay_config(Variant::Int(2), Some(text("hours"))), 7_200)]
    #[case::reference(delay_config(text("%n%"), Some(text("minutes"))), 420)]
    fn scales_amount_by_its_unit(#[case] config: SubActionConfig, #[case] expected: u64) {
        assert_eq!(DELAY.read(&config, &args()), Ok(expected));
    }

    #[rstest]
    #[case::below_minutes_minimum(0, "minutes", 120)]
    #[case::above_minutes_maximum(121, "minutes", 120)]
    #[case::below_hours_minimum(-1, "hours", 2)]
    #[case::above_hours_maximum(3, "hours", 2)]
    fn refuses_amount_outside_range_of_its_unit(
        #[case] amount: i64,
        #[case] unit: &str,
        #[case] max: i64,
    ) {
        let config = delay_config(Variant::Int(amount), Some(text(unit)));

        assert_eq!(
            DELAY.read(&config, &args()),
            rejected(
                "delay_amount",
                ConfigReason::OutOfRange(ValueBounds::between(1, max))
            )
        );
    }

    #[rstest]
    #[case::unknown(text("weeks"))]
    #[case::other_case(text("Minutes"))]
    #[case::reference(text("%unit%"))]
    #[case::non_text(Variant::Int(60))]
    fn refuses_unit_it_does_not_offer(#[case] unit: Variant) {
        let config = delay_config(Variant::Int(1), Some(unit));

        assert_eq!(
            DELAY.read(&config, &args()),
            rejected("delay_unit", ConfigReason::choices(["minutes", "hours"]))
        );
    }

    #[test]
    fn deferred_check_skips_referenced_amount() {
        let config = delay_config(text("%n%"), Some(text("hours")));

        assert_eq!(DELAY.check(&config, Interpolation::Deferred), Ok(()));
    }

    #[test]
    fn deferred_check_refuses_literal_amount_outside_range() {
        let config = delay_config(Variant::Int(121), Some(text("minutes")));

        assert_eq!(
            DELAY.check(&config, Interpolation::Deferred),
            rejected(
                "delay_amount",
                ConfigReason::OutOfRange(ValueBounds::between(1, 120))
            )
        );
    }
}

mod encoded_text_field {
    use super::*;

    const NOTE: EncodedTextField = EncodedTextField {
        key: "note",
        label: "Note",
        editor: TextEditor::Area,
        default: "fallback",
        required: true,
        encoding: TemplateEncoding::Verbatim,
    };

    fn read_note(field: &EncodedTextField, template: &str) -> Result<String, ConfigProblem> {
        field.read(&stored("note", text(template)), &json_args())
    }

    #[test]
    fn verbatim_renders_reference_as_plain_text() {
        assert_eq!(read_note(&NOTE, "hi %who%"), Ok("hi ann".to_owned()));
    }

    #[test]
    fn encoded_as_json_renders_reference_as_json_string() {
        let json = NOTE.encoded_as(TemplateEncoding::Json);

        assert_eq!(
            read_note(&json, "%msg%"),
            Ok(r#""say \"hi\" to C:\\temp\nnext line""#.to_owned())
        );
    }
}
