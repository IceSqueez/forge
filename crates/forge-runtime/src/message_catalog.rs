use forge_types::MessageCatalog;

use crate::donations::donation_messages;
use crate::engine::engine_messages;
use crate::integrations::gate_messages;
use crate::overlays::overlay_messages;
use crate::speech::speech_messages;
use crate::sub_action_runners::step_messages;

const CORE_NAMESPACE: &str = "core";

pub const CORE_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: CORE_NAMESPACE,
    codes: &[
        step_messages::STEP_WAIT_DETAIL,
        step_messages::STEP_INCREMENT_DETAIL,
        engine_messages::UNKNOWN_ACTION,
        step_messages::UNKNOWN_TRIGGER_INSTANCE,
        step_messages::ACTION_NESTING_TOO_DEEP,
        step_messages::ACTION_RUN_CANCELLED,
        step_messages::ACTION_RUN_DISABLED,
        step_messages::ACTION_RUN_FAILED,
        engine_messages::SCHEDULER_NOT_READY,
        engine_messages::SCHEDULER_STOPPED,
        step_messages::SCHEDULER_FAILED,
        step_messages::SCHEDULE_FAILED,
        engine_messages::STORAGE_FAILED,
        step_messages::SYSTEM_SERVICE_FAILED,
        step_messages::TASK_FAILED,
        step_messages::HTTP_FAILED,
        engine_messages::CONDITION_FAILED,
        step_messages::FIELD_REQUIRED,
        step_messages::DIRECTORY_TOO_LARGE,
        engine_messages::ACTION_DISABLED,
        gate_messages::NESTED_STEPS_UNAVAILABLE,
        step_messages::FILE_PATH_EMPTY,
        step_messages::FILE_PATH_ABSOLUTE,
        step_messages::FILE_PATH_PARENT,
        step_messages::FILE_PATH_ESCAPES,
        step_messages::FILE_NOT_FOUND,
        step_messages::DIRECTORY_NOT_FOUND,
        step_messages::PATH_NOT_DIRECTORY,
        step_messages::PATH_NOT_FILE,
        step_messages::FILE_TOO_LARGE,
        step_messages::FILE_IO_FAILED,
        step_messages::FILE_NOT_JSON,
        step_messages::FILE_NOT_BASE64,
        step_messages::FILE_CHAR_NOT_LATIN1,
        step_messages::GLOBAL_MISSING,
        step_messages::GLOBAL_NOT_ARRAY,
        step_messages::GLOBAL_NOT_BOOL,
        step_messages::AMOUNT_NOT_NEGATABLE,
        step_messages::USER_VARIABLE_NOT_NUMERIC,
        step_messages::USER_LOGIN_UNSET,
        step_messages::USER_LOGIN_EMPTY,
        step_messages::USER_NOT_IDENTIFIABLE,
        step_messages::LOOP_ITERATION_LIMIT,
        step_messages::LOOP_ITERATIONS_UNRECORDED,
        step_messages::SUBSTRING_START_OUT_OF_RANGE,
        step_messages::SUBSTRING_END_OUT_OF_RANGE,
        step_messages::SUBSTRING_START_AFTER_END,
        step_messages::TIME_OUT_OF_RANGE,
        step_messages::TIME_PATTERN_INVALID,
        step_messages::TIME_TEXT_UNREADABLE,
        step_messages::SEARCH_PATTERN_INVALID,
        step_messages::EXPRESSION_UNDEFINED_VARIABLES,
        step_messages::EXPRESSION_FAILED,
        step_messages::URL_NOT_HTTP,
        overlay_messages::OVERLAY_SERVICE_NOT_RUNNING,
        overlay_messages::OVERLAY_SHOW_CLEARED,
        overlay_messages::OVERLAY_SHOW_WITHDRAWN,
        overlay_messages::OVERLAY_ROW_WITHHELD,
        overlay_messages::OVERLAY_SEND_FAILED,
        step_messages::SCRIPT_NOT_FOUND,
        step_messages::SCRIPT_FAILED,
        step_messages::INLINE_SCRIPT_FAILED,
        step_messages::SCRIPT_PANICKED,
        step_messages::SCRIPT_INPUT_MISSING,
        step_messages::SCRIPT_INPUT_MISMATCH,
        donation_messages::TEST_DONATION_NOT_ANNOUNCED,
        speech_messages::VOICE_NOT_ENGINE_VOICE,
        speech_messages::VOICE_NOT_INSTALLED,
        engine_messages::RUN_DEPTH_EXCEEDED,
        engine_messages::ACTION_STOPPED,
        engine_messages::UNKNOWN_STEP_KIND,
        engine_messages::STEP_DISABLED,
        engine_messages::CONDITION_NOT_MET,
        step_messages::REGEX_INVALID,
        step_messages::ENTRY_WITHOUT_VALUE,
        step_messages::RANDOM_MAX_BELOW_MIN,
        step_messages::RANDOM_RANGE_TOO_WIDE,
        step_messages::WEIGHT_NOT_A_NUMBER,
        step_messages::WEIGHT_COUNT_MISMATCH,
        step_messages::WEIGHTS_UNUSABLE,
        step_messages::OUTPUT_NOT_CONVERTIBLE,
        donation_messages::CURRENCY_INVALID,
        donation_messages::AMOUNT_INVALID,
        engine_messages::CONDITION_ANY_DONATION_SERVICE,
        engine_messages::CONDITION_ANY_EVENT,
        engine_messages::CONDITION_TIMER_LIVE_ONLY,
        engine_messages::CONDITION_DONATION_SERVICE,
        engine_messages::CONDITION_EVENT,
        engine_messages::CONDITION_TIMER_EVERY,
        engine_messages::CONDITION_TIMER_MIN_MESSAGES,
    ],
    en_ftl: concat!(
        include_str!("../locales/en/core/engine.ftl"),
        include_str!("../locales/en/core/integrations.ftl"),
        include_str!("../locales/en/core/speech.ftl"),
        include_str!("../locales/en/core/overlays.ftl"),
        include_str!("../locales/en/core/steps.ftl"),
        include_str!("../locales/en/core/donations.ftl"),
    ),
    uk_ftl: concat!(
        include_str!("../locales/uk/core/engine.ftl"),
        include_str!("../locales/uk/core/integrations.ftl"),
        include_str!("../locales/uk/core/speech.ftl"),
        include_str!("../locales/uk/core/overlays.ftl"),
        include_str!("../locales/uk/core/steps.ftl"),
        include_str!("../locales/uk/core/donations.ftl"),
    ),
};

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_script::ScriptError;
    use forge_types::{ActionId, MessageCode, MessageRef, TriggerInstanceId, VariantKind};
    use time::OffsetDateTime;

    use super::*;
    use crate::donations::donation_messages::*;
    use crate::engine::engine_messages::*;
    use crate::integrations::gate_messages::*;
    use crate::overlays::overlay_messages::*;
    use crate::speech::speech_messages::*;
    use crate::sub_action_runners::step_messages::*;

    fn ftl_variables(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut current = None;
        for line in source.lines() {
            if let Some((id, _)) = line.split_once(" = ").filter(|_| line.starts_with("msg-")) {
                current = Some(id.trim().to_owned());
                found.entry(id.trim().to_owned()).or_default();
            }
            let Some(id) = &current else { continue };
            let mut rest = line;
            while let Some(at) = rest.find('$') {
                rest = &rest[at + 1..];
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                found.get_mut(id).unwrap().insert(name);
            }
        }
        found
    }

    fn every_constructor() -> Vec<MessageRef> {
        vec![
            step_wait_detail(1),
            step_increment_detail("a", 1),
            unknown_action(ActionId::new()),
            unknown_trigger_instance(TriggerInstanceId::new()),
            action_nesting_too_deep(),
            action_run_cancelled(),
            action_run_disabled("a"),
            action_run_failed("c"),
            MessageRef::new(SCHEDULER_NOT_READY),
            MessageRef::new(SCHEDULER_STOPPED),
            scheduler_failed("c"),
            schedule_failed("c"),
            storage_failed("c"),
            system_service_failed("c"),
            task_failed("c"),
            http_failed("c"),
            condition_failed("c"),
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
            nested_steps_unavailable(),
            action_disabled(),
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
            MessageRef::new(OVERLAY_SERVICE_NOT_RUNNING),
            overlay_show_cleared(),
            overlay_show_withdrawn(),
            overlay_row_withheld(),
            overlay_send_failed("c"),
            script_not_found("s"),
            script_failed(
                "s",
                &ScriptError::Runtime {
                    reason: "c".to_owned(),
                },
            ),
            script_failed(
                "s",
                &ScriptError::MissingInput {
                    name: "n".to_owned(),
                },
            ),
            script_failed(
                "s",
                &ScriptError::InputTypeMismatch {
                    name: "n".to_owned(),
                    expected: VariantKind::String,
                    got: VariantKind::Int,
                },
            ),
            inline_script_failed(&ScriptError::Runtime {
                reason: "c".to_owned(),
            }),
            script_panicked("c"),
            test_donation_not_announced(),
            voice_not_engine_voice("v"),
            voice_not_installed("v"),
            run_depth_exceeded(8_i64),
            action_stopped(),
            unknown_step_kind("k"),
            step_disabled(),
            condition_not_met(),
            regex_invalid("c"),
            entry_without_value("n"),
            random_max_below_min(),
            random_range_too_wide(),
            weight_not_a_number(1),
            weight_count_mismatch(1, 2),
            weights_unusable("c"),
            output_not_convertible("c"),
            currency_invalid(),
            amount_invalid(),
            MessageRef::new(CONDITION_ANY_DONATION_SERVICE),
            MessageRef::new(CONDITION_ANY_EVENT),
            MessageRef::new(CONDITION_TIMER_LIVE_ONLY),
            condition_donation_service("s"),
            condition_event("e"),
            condition_timer_every(1),
            condition_timer_min_messages(1),
        ]
    }

    #[test]
    fn every_constructor_code_is_catalogued_and_localized_in_both_languages_with_matching_variables()
     {
        let en = ftl_variables(CORE_MESSAGES.en_ftl);
        let uk = ftl_variables(CORE_MESSAGES.uk_ftl);
        for message in every_constructor() {
            let code = message.code();
            assert!(CORE_MESSAGES.codes.contains(code), "{code} not catalogued");
            let passed: BTreeSet<String> = message.args().map(|(n, _)| n.to_owned()).collect();
            for (language, ftl) in [("en", &en), ("uk", &uk)] {
                let used = ftl
                    .get(&code.ftl_key())
                    .unwrap_or_else(|| panic!("{code} missing in {language}"));
                assert_eq!(used, &passed, "{code} variables in {language}");
            }
        }
    }

    #[test]
    fn every_catalogued_code_has_a_constructor_in_the_table() {
        let produced: BTreeSet<MessageCode> = every_constructor()
            .iter()
            .map(|m| m.code().clone())
            .collect();
        let catalogued: BTreeSet<MessageCode> = CORE_MESSAGES.codes.iter().cloned().collect();
        assert_eq!(produced, catalogued);
    }

    #[test]
    fn english_and_ukrainian_declare_the_same_messages_with_the_same_variables() {
        assert_eq!(
            ftl_variables(CORE_MESSAGES.en_ftl),
            ftl_variables(CORE_MESSAGES.uk_ftl)
        );
    }
}
