use forge_script::ScriptError;

use forge_types::{
    MessageArg, MessageCatalog, MessageCode, MessageRef, TriggerInstanceId, UpstreamDetail,
    VariantKind, VerbatimText,
};
use std::fmt::Display;
use time::OffsetDateTime;

const CORE_NAMESPACE: &str = "core";

const ACTION_ARG: &str = "action";
const INSTANCE_ARG: &str = "instance";
const NAME_ARG: &str = "name";
const ACTUAL_ARG: &str = "actual";
const AMOUNT_ARG: &str = "amount";
const LIMIT_ARG: &str = "limit";
const ITEMS_ARG: &str = "items";
const FROM_ARG: &str = "from";
const TO_ARG: &str = "to";
const START_ARG: &str = "start";
const END_ARG: &str = "end";
const LENGTH_ARG: &str = "length";
const UNIT_ARG: &str = "unit";
const BASE_ARG: &str = "base";
const PATTERN_ARG: &str = "pattern";
const TEXT_ARG: &str = "text";
const FIELD_ARG: &str = "field";
const VARIABLE_ARG: &str = "variable";
const VARIABLES_ARG: &str = "variables";
const CHAR_ARG: &str = "char";
const POSITION_ARG: &str = "position";
const WEIGHTS_ARG: &str = "weights";

const UNKNOWN_TRIGGER_INSTANCE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "unknown_trigger_instance");
const ACTION_NESTING_TOO_DEEP: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "action_nesting_too_deep");
const ACTION_RUN_CANCELLED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "action_run_cancelled");
const ACTION_RUN_DISABLED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "action_run_disabled");
const ACTION_RUN_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "action_run_failed");
const SCHEDULER_FAILED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "scheduler_failed");
const SCHEDULE_FAILED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "schedule_failed");
const SYSTEM_SERVICE_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "system_service_failed");
const TASK_FAILED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "task_failed");
const HTTP_FAILED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "http_failed");
pub(crate) const FIELD_REQUIRED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "field_required");
const STEP_WAIT_DETAIL: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "step_wait_detail");
const STEP_INCREMENT_DETAIL: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "step_increment_detail");
const FILE_PATH_EMPTY: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "file_path_empty");
const FILE_PATH_ABSOLUTE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "file_path_absolute");
const FILE_PATH_PARENT: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "file_path_parent");
const FILE_PATH_ESCAPES: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "file_path_escapes");
const FILE_NOT_FOUND: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "file_not_found");
const DIRECTORY_TOO_LARGE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "directory_too_large");
const DIRECTORY_NOT_FOUND: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "directory_not_found");
const PATH_NOT_DIRECTORY: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "path_not_directory");
const PATH_NOT_FILE: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "path_not_file");
const FILE_TOO_LARGE: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "file_too_large");
const FILE_IO_FAILED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "file_io_failed");
const FILE_NOT_JSON: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "file_not_json");
pub(crate) const FILE_NOT_BASE64: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "file_not_base64");
pub(crate) const FILE_CHAR_NOT_LATIN1: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "file_char_not_latin1");
const GLOBAL_MISSING: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "global_missing");
const GLOBAL_NOT_ARRAY: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "global_not_array");
pub(crate) const GLOBAL_NOT_BOOL: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "global_not_bool");
pub(crate) const AMOUNT_NOT_NEGATABLE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "amount_not_negatable");
const USER_VARIABLE_NOT_NUMERIC: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "user_variable_not_numeric");
pub(crate) const USER_LOGIN_UNSET: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "user_login_unset");
pub(crate) const USER_LOGIN_EMPTY: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "user_login_empty");
const USER_NOT_IDENTIFIABLE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "user_not_identifiable");
const LOOP_ITERATION_LIMIT: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "loop_iteration_limit");
const LOOP_ITERATIONS_UNRECORDED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "loop_iterations_unrecorded");
const SUBSTRING_START_OUT_OF_RANGE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "substring_start_out_of_range");
const SUBSTRING_END_OUT_OF_RANGE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "substring_end_out_of_range");
const SUBSTRING_START_AFTER_END: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "substring_start_after_end");
const TIME_OUT_OF_RANGE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "time_out_of_range");
pub(crate) const TIME_PATTERN_INVALID: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "time_pattern_invalid");
pub(crate) const TIME_TEXT_UNREADABLE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "time_text_unreadable");
const SEARCH_PATTERN_INVALID: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "search_pattern_invalid");
const EXPRESSION_UNDEFINED_VARIABLES: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "expression_undefined_variables");
const EXPRESSION_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "expression_failed");
const URL_NOT_HTTP: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "url_not_http");
pub(crate) const SCRIPT_NOT_FOUND: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "script_not_found");
pub(crate) const SCRIPT_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "script_failed");
pub(crate) const INLINE_SCRIPT_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "inline_script_failed");
const SCRIPT_PANICKED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "script_panicked");
pub(crate) const REGEX_INVALID: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "regex_invalid");
const ENTRY_WITHOUT_VALUE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "entry_without_value");
const RANDOM_MAX_BELOW_MIN: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "random_max_below_min");
const RANDOM_RANGE_TOO_WIDE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "random_range_too_wide");
const WEIGHT_NOT_A_NUMBER: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "weight_not_a_number");
const WEIGHT_COUNT_MISMATCH: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "weight_count_mismatch");
const WEIGHTS_UNUSABLE: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "weights_unusable");
pub(crate) const OUTPUT_NOT_CONVERTIBLE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "output_not_convertible");

pub const STEP_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: CORE_NAMESPACE,
    codes: &[
        STEP_WAIT_DETAIL,
        STEP_INCREMENT_DETAIL,
        UNKNOWN_TRIGGER_INSTANCE,
        ACTION_NESTING_TOO_DEEP,
        ACTION_RUN_CANCELLED,
        ACTION_RUN_DISABLED,
        ACTION_RUN_FAILED,
        SCHEDULER_FAILED,
        SCHEDULE_FAILED,
        SYSTEM_SERVICE_FAILED,
        TASK_FAILED,
        HTTP_FAILED,
        FIELD_REQUIRED,
        DIRECTORY_TOO_LARGE,
        FILE_PATH_EMPTY,
        FILE_PATH_ABSOLUTE,
        FILE_PATH_PARENT,
        FILE_PATH_ESCAPES,
        FILE_NOT_FOUND,
        DIRECTORY_NOT_FOUND,
        PATH_NOT_DIRECTORY,
        PATH_NOT_FILE,
        FILE_TOO_LARGE,
        FILE_IO_FAILED,
        FILE_NOT_JSON,
        FILE_NOT_BASE64,
        FILE_CHAR_NOT_LATIN1,
        GLOBAL_MISSING,
        GLOBAL_NOT_ARRAY,
        GLOBAL_NOT_BOOL,
        AMOUNT_NOT_NEGATABLE,
        USER_VARIABLE_NOT_NUMERIC,
        USER_LOGIN_UNSET,
        USER_LOGIN_EMPTY,
        USER_NOT_IDENTIFIABLE,
        LOOP_ITERATION_LIMIT,
        LOOP_ITERATIONS_UNRECORDED,
        SUBSTRING_START_OUT_OF_RANGE,
        SUBSTRING_END_OUT_OF_RANGE,
        SUBSTRING_START_AFTER_END,
        TIME_OUT_OF_RANGE,
        TIME_PATTERN_INVALID,
        TIME_TEXT_UNREADABLE,
        SEARCH_PATTERN_INVALID,
        EXPRESSION_UNDEFINED_VARIABLES,
        EXPRESSION_FAILED,
        URL_NOT_HTTP,
        SCRIPT_NOT_FOUND,
        SCRIPT_FAILED,
        INLINE_SCRIPT_FAILED,
        SCRIPT_PANICKED,
        REGEX_INVALID,
        ENTRY_WITHOUT_VALUE,
        RANDOM_MAX_BELOW_MIN,
        RANDOM_RANGE_TOO_WIDE,
        WEIGHT_NOT_A_NUMBER,
        WEIGHT_COUNT_MISMATCH,
        WEIGHTS_UNUSABLE,
        OUTPUT_NOT_CONVERTIBLE,
    ],
    en_ftl: include_str!("../locales/en/steps.ftl"),
    uk_ftl: include_str!("../locales/uk/steps.ftl"),
};

fn verbatim(text: impl Into<String>) -> VerbatimText {
    VerbatimText::new(text)
}

fn with_cause(code: MessageCode, cause: impl Display) -> MessageRef {
    MessageRef::new(code).with_detail(UpstreamDetail::from_redacted(cause.to_string()))
}

fn stored_kind(contract_name: &str) -> MessageArg {
    VariantKind::from_contract_name(contract_name)
        .map_or_else(|| verbatim(contract_name).into(), MessageArg::from)
}

pub(crate) fn regex_invalid(cause: impl Display) -> MessageRef {
    with_cause(REGEX_INVALID, cause)
}

pub(crate) fn entry_without_value(name: &str) -> MessageRef {
    MessageRef::new(ENTRY_WITHOUT_VALUE).with_arg(NAME_ARG, verbatim(name))
}

pub(crate) fn random_max_below_min() -> MessageRef {
    MessageRef::new(RANDOM_MAX_BELOW_MIN)
}

pub(crate) fn random_range_too_wide() -> MessageRef {
    MessageRef::new(RANDOM_RANGE_TOO_WIDE)
}

pub(crate) fn weight_not_a_number(position: usize) -> MessageRef {
    MessageRef::new(WEIGHT_NOT_A_NUMBER).with_arg(POSITION_ARG, position)
}

pub(crate) fn weight_count_mismatch(weights: usize, items: usize) -> MessageRef {
    MessageRef::new(WEIGHT_COUNT_MISMATCH)
        .with_arg(WEIGHTS_ARG, weights)
        .with_arg(ITEMS_ARG, items)
}

pub(crate) fn weights_unusable(cause: impl Display) -> MessageRef {
    with_cause(WEIGHTS_UNUSABLE, cause)
}

pub(crate) fn output_not_convertible(cause: impl Display) -> MessageRef {
    with_cause(OUTPUT_NOT_CONVERTIBLE, cause)
}

pub(crate) fn unknown_trigger_instance(instance: TriggerInstanceId) -> MessageRef {
    MessageRef::new(UNKNOWN_TRIGGER_INSTANCE).with_arg(INSTANCE_ARG, verbatim(instance.to_string()))
}

pub(crate) fn action_nesting_too_deep() -> MessageRef {
    MessageRef::new(ACTION_NESTING_TOO_DEEP)
}

pub(crate) fn action_run_cancelled() -> MessageRef {
    MessageRef::new(ACTION_RUN_CANCELLED)
}

pub(crate) fn action_run_disabled(name: &str) -> MessageRef {
    MessageRef::new(ACTION_RUN_DISABLED).with_arg(ACTION_ARG, verbatim(name))
}

pub(crate) fn action_run_failed(cause: impl Display) -> MessageRef {
    with_cause(ACTION_RUN_FAILED, cause)
}

pub(crate) fn scheduler_failed(cause: impl Display) -> MessageRef {
    with_cause(SCHEDULER_FAILED, cause)
}

pub(crate) fn schedule_failed(cause: impl Display) -> MessageRef {
    with_cause(SCHEDULE_FAILED, cause)
}

pub(crate) fn system_service_failed(cause: impl Display) -> MessageRef {
    with_cause(SYSTEM_SERVICE_FAILED, cause)
}

pub(crate) fn task_failed(cause: impl Display) -> MessageRef {
    with_cause(TASK_FAILED, cause)
}

pub(crate) fn http_failed(cause: impl Display) -> MessageRef {
    with_cause(HTTP_FAILED, cause)
}

pub(crate) fn field_required(field: &str) -> MessageRef {
    MessageRef::new(FIELD_REQUIRED).with_arg(FIELD_ARG, verbatim(field))
}

pub(crate) fn step_wait_detail(ms: i64) -> MessageRef {
    MessageRef::new(STEP_WAIT_DETAIL).with_arg("ms", ms)
}

pub(crate) fn step_increment_detail(name: &str, amount: i64) -> MessageRef {
    MessageRef::new(STEP_INCREMENT_DETAIL)
        .with_arg(NAME_ARG, VerbatimText::new(name))
        .with_arg(AMOUNT_ARG, amount)
}

pub(crate) fn file_path_empty() -> MessageRef {
    MessageRef::new(FILE_PATH_EMPTY)
}

pub(crate) fn file_path_absolute() -> MessageRef {
    MessageRef::new(FILE_PATH_ABSOLUTE)
}

pub(crate) fn file_path_parent() -> MessageRef {
    MessageRef::new(FILE_PATH_PARENT)
}

pub(crate) fn file_path_escapes() -> MessageRef {
    MessageRef::new(FILE_PATH_ESCAPES)
}

pub(crate) fn file_not_found() -> MessageRef {
    MessageRef::new(FILE_NOT_FOUND)
}

pub(crate) fn directory_not_found() -> MessageRef {
    MessageRef::new(DIRECTORY_NOT_FOUND)
}

pub(crate) fn path_not_directory() -> MessageRef {
    MessageRef::new(PATH_NOT_DIRECTORY)
}

pub(crate) fn path_not_file() -> MessageRef {
    MessageRef::new(PATH_NOT_FILE)
}

pub(crate) fn file_too_large(limit: u64) -> MessageRef {
    MessageRef::new(FILE_TOO_LARGE).with_arg(LIMIT_ARG, limit)
}

pub(crate) fn directory_too_large(limit: usize) -> MessageRef {
    MessageRef::new(DIRECTORY_TOO_LARGE).with_arg(LIMIT_ARG, limit)
}

pub(crate) fn file_io_failed(cause: impl Display) -> MessageRef {
    with_cause(FILE_IO_FAILED, cause)
}

pub(crate) fn file_not_json(cause: impl Display) -> MessageRef {
    with_cause(FILE_NOT_JSON, cause)
}

pub(crate) fn file_not_base64(cause: impl Display) -> MessageRef {
    with_cause(FILE_NOT_BASE64, cause)
}

pub(crate) fn file_char_not_latin1(character: char) -> MessageRef {
    MessageRef::new(FILE_CHAR_NOT_LATIN1).with_arg(CHAR_ARG, verbatim(character))
}

pub(crate) fn global_missing(name: &str) -> MessageRef {
    MessageRef::new(GLOBAL_MISSING).with_arg(NAME_ARG, verbatim(name))
}

pub(crate) fn global_not_array(actual: &str) -> MessageRef {
    MessageRef::new(GLOBAL_NOT_ARRAY).with_arg(ACTUAL_ARG, stored_kind(actual))
}

pub(crate) fn global_not_bool(actual: &str) -> MessageRef {
    MessageRef::new(GLOBAL_NOT_BOOL).with_arg(ACTUAL_ARG, stored_kind(actual))
}

pub(crate) fn amount_not_negatable(amount: i64) -> MessageRef {
    MessageRef::new(AMOUNT_NOT_NEGATABLE).with_arg(AMOUNT_ARG, amount)
}

pub(crate) fn user_variable_not_numeric() -> MessageRef {
    MessageRef::new(USER_VARIABLE_NOT_NUMERIC)
}

pub(crate) fn user_login_unset(variable: &str) -> MessageRef {
    MessageRef::new(USER_LOGIN_UNSET).with_arg(VARIABLE_ARG, verbatim(variable))
}

pub(crate) fn user_login_empty() -> MessageRef {
    MessageRef::new(USER_LOGIN_EMPTY)
}

pub(crate) fn user_not_identifiable(login: &str) -> MessageRef {
    MessageRef::new(USER_NOT_IDENTIFIABLE).with_arg(NAME_ARG, verbatim(login))
}

pub(crate) fn loop_iteration_limit(limit: i64, items: usize) -> MessageRef {
    MessageRef::new(LOOP_ITERATION_LIMIT)
        .with_arg(LIMIT_ARG, limit)
        .with_arg(ITEMS_ARG, items)
}

pub(crate) fn loop_iterations_unrecorded(from: i64, to: i64) -> MessageRef {
    MessageRef::new(LOOP_ITERATIONS_UNRECORDED)
        .with_arg(FROM_ARG, from)
        .with_arg(TO_ARG, to)
}

pub(crate) fn substring_start_out_of_range(start: usize, length: usize) -> MessageRef {
    MessageRef::new(SUBSTRING_START_OUT_OF_RANGE)
        .with_arg(START_ARG, start)
        .with_arg(LENGTH_ARG, length)
}

pub(crate) fn substring_end_out_of_range(end: usize, length: usize) -> MessageRef {
    MessageRef::new(SUBSTRING_END_OUT_OF_RANGE)
        .with_arg(END_ARG, end)
        .with_arg(LENGTH_ARG, length)
}

pub(crate) fn substring_start_after_end(start: usize, end: usize) -> MessageRef {
    MessageRef::new(SUBSTRING_START_AFTER_END)
        .with_arg(START_ARG, start)
        .with_arg(END_ARG, end)
}

pub(crate) fn time_out_of_range(amount: i64, unit: &str, base: OffsetDateTime) -> MessageRef {
    MessageRef::new(TIME_OUT_OF_RANGE)
        .with_arg(AMOUNT_ARG, amount)
        .with_arg(UNIT_ARG, verbatim(unit))
        .with_arg(BASE_ARG, base)
}

pub(crate) fn time_pattern_invalid(pattern: &str, cause: impl Display) -> MessageRef {
    with_cause(TIME_PATTERN_INVALID, cause).with_arg(PATTERN_ARG, verbatim(pattern))
}

pub(crate) fn time_text_unreadable(text: &str, pattern: &str, cause: impl Display) -> MessageRef {
    with_cause(TIME_TEXT_UNREADABLE, cause)
        .with_arg(TEXT_ARG, verbatim(text))
        .with_arg(PATTERN_ARG, verbatim(pattern))
}

pub(crate) fn search_pattern_invalid(cause: impl Display) -> MessageRef {
    with_cause(SEARCH_PATTERN_INVALID, cause)
}

pub(crate) fn expression_undefined_variables(variables: &[String]) -> MessageRef {
    MessageRef::new(EXPRESSION_UNDEFINED_VARIABLES)
        .with_arg(VARIABLES_ARG, verbatim(variables.join(", ")))
}

pub(crate) fn expression_failed(cause: impl Display) -> MessageRef {
    with_cause(EXPRESSION_FAILED, cause)
}

pub(crate) fn url_not_http() -> MessageRef {
    MessageRef::new(URL_NOT_HTTP)
}

pub(crate) fn script_not_found(name: &str) -> MessageRef {
    MessageRef::new(SCRIPT_NOT_FOUND).with_arg(NAME_ARG, verbatim(name))
}

pub(crate) fn script_failed(name: &str, error: &ScriptError) -> MessageRef {
    forge_engine::script_input_failure(error)
        .unwrap_or_else(|| with_cause(SCRIPT_FAILED, error).with_arg(NAME_ARG, verbatim(name)))
}

pub(crate) fn inline_script_failed(error: &ScriptError) -> MessageRef {
    forge_engine::script_input_failure(error)
        .unwrap_or_else(|| with_cause(INLINE_SCRIPT_FAILED, error))
}

pub(crate) fn script_panicked(cause: impl Display) -> MessageRef {
    with_cause(SCRIPT_PANICKED, cause)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_test_support::assert_localizes_exactly;
    use rstest::rstest;

    #[test]
    fn catalog_localizes_exactly_its_constructors_with_their_variables() {
        let runtime_error = ScriptError::Runtime {
            reason: "c".to_owned(),
        };
        assert_localizes_exactly(
            &STEP_MESSAGES,
            &[
                step_wait_detail(1),
                step_increment_detail("a", 1),
                unknown_trigger_instance(TriggerInstanceId::new()),
                action_nesting_too_deep(),
                action_run_cancelled(),
                action_run_disabled("a"),
                action_run_failed("c"),
                scheduler_failed("c"),
                schedule_failed("c"),
                system_service_failed("c"),
                task_failed("c"),
                http_failed("c"),
                field_required("f"),
                file_path_empty(),
                file_path_absolute(),
                file_path_parent(),
                file_path_escapes(),
                file_not_found(),
                directory_not_found(),
                path_not_directory(),
                path_not_file(),
                file_too_large(1),
                directory_too_large(1),
                file_io_failed("c"),
                file_not_json("c"),
                file_not_base64("c"),
                file_char_not_latin1('x'),
                global_missing("g"),
                global_not_array("INT"),
                global_not_bool("INT"),
                amount_not_negatable(1),
                user_variable_not_numeric(),
                user_login_unset("v"),
                user_login_empty(),
                user_not_identifiable("x"),
                loop_iteration_limit(1, 2),
                loop_iterations_unrecorded(1, 2),
                substring_start_out_of_range(1, 2),
                substring_end_out_of_range(1, 2),
                substring_start_after_end(1, 2),
                time_out_of_range(1, "day", OffsetDateTime::UNIX_EPOCH),
                time_pattern_invalid("p", "c"),
                time_text_unreadable("t", "p", "c"),
                search_pattern_invalid("c"),
                expression_undefined_variables(&["a".to_owned()]),
                expression_failed("c"),
                url_not_http(),
                script_not_found("s"),
                script_failed("s", &runtime_error),
                inline_script_failed(&runtime_error),
                script_panicked("c"),
                regex_invalid("c"),
                entry_without_value("n"),
                random_max_below_min(),
                random_range_too_wide(),
                weight_not_a_number(1),
                weight_count_mismatch(1, 2),
                weights_unusable("c"),
                output_not_convertible("c"),
            ],
        );
    }

    #[rstest]
    #[case::named(|error: &ScriptError| script_failed("s", error))]
    #[case::inline(inline_script_failed)]
    fn script_input_failure_reports_engine_input_message(
        #[case] failure: fn(&ScriptError) -> MessageRef,
    ) {
        let missing = ScriptError::MissingInput {
            name: "n".to_owned(),
        };
        let engine = forge_engine::script_input_failure(&missing).unwrap();

        assert_eq!(failure(&missing).code(), engine.code());
    }

    #[rstest]
    #[case::array_value_kind(global_not_array, "int", MessageArg::ValueKind(VariantKind::Int))]
    #[case::bool_value_kind(global_not_bool, "int", MessageArg::ValueKind(VariantKind::Int))]
    #[case::array_other_text(
        global_not_array,
        "someday",
        MessageArg::Verbatim(VerbatimText::new("someday"))
    )]
    #[case::bool_other_text(
        global_not_bool,
        "someday",
        MessageArg::Verbatim(VerbatimText::new("someday"))
    )]
    fn stored_contract_kind_reads_as_value_kind_else_verbatim(
        #[case] message: fn(&str) -> MessageRef,
        #[case] actual: &str,
        #[case] expected: MessageArg,
    ) {
        assert_eq!(message(actual).arg(ACTUAL_ARG), Some(&expected));
    }

    #[test]
    fn upstream_cause_text_is_carried_as_detail_never_as_argument() {
        let failure = script_failed(
            "greet",
            &ScriptError::Runtime {
                reason: "boom".to_owned(),
            },
        );

        assert_eq!(
            failure.detail().map(|d| d.as_str()),
            Some("runtime error: boom")
        );
        assert!(
            failure
                .args()
                .all(|(_, v)| !format!("{v:?}").contains("boom"))
        );
    }
}
