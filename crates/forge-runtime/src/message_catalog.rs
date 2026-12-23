use forge_types::MessageCatalog;

use crate::donations::donation_messages::DONATION_MESSAGES;
use crate::overlays::overlay_messages::OVERLAY_DELIVERY_MESSAGES;
use crate::speech::speech_messages::SPEECH_MESSAGES;
use crate::sub_action_runners::step_messages::STEP_MESSAGES;

pub const CORE_MESSAGE_CATALOGS: &[MessageCatalog] = &[
    forge_engine::ENGINE_MESSAGES,
    SPEECH_MESSAGES,
    OVERLAY_DELIVERY_MESSAGES,
    STEP_MESSAGES,
    DONATION_MESSAGES,
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use forge_script::ScriptError;
    use forge_test_support::ftl_variables;
    use forge_types::{MessageCode, MessageRef, TriggerInstanceId, VariantKind};
    use time::OffsetDateTime;

    use super::*;
    use crate::donations::donation_messages::*;
    use crate::overlays::overlay_messages::*;
    use crate::speech::speech_messages::*;
    use crate::sub_action_runners::step_messages::*;

    const ENGINE_EN_FTL: &str = include_str!("../../forge-engine/locales/en/engine.ftl");

    fn core_fragment(fragment: fn(&MessageCatalog) -> &'static str) -> String {
        CORE_MESSAGE_CATALOGS.iter().map(fragment).collect()
    }

    fn core_codes() -> impl Iterator<Item = &'static MessageCode> {
        CORE_MESSAGE_CATALOGS
            .iter()
            .flat_map(|catalog| catalog.codes)
    }

    fn every_constructor() -> Vec<MessageRef> {
        vec![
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
        ]
    }

    #[test]
    fn every_constructor_code_is_catalogued_and_localized_in_both_languages_with_matching_variables()
     {
        let en = ftl_variables(&core_fragment(|catalog| catalog.en_ftl));
        let uk = ftl_variables(&core_fragment(|catalog| catalog.uk_ftl));
        for message in every_constructor() {
            let code = message.code();
            assert!(
                core_codes().any(|catalogued| catalogued == code),
                "{code} not catalogued"
            );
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
    fn every_catalogued_code_is_an_engine_message_or_has_a_constructor_in_the_table() {
        let mut covered: BTreeSet<String> = every_constructor()
            .iter()
            .map(|m| m.code().ftl_key())
            .collect();
        covered.extend(ftl_variables(ENGINE_EN_FTL).into_keys());
        let catalogued: BTreeSet<String> = core_codes().map(|code| code.ftl_key()).collect();
        assert_eq!(covered, catalogued);
    }

    #[test]
    fn english_and_ukrainian_declare_the_same_messages_with_the_same_variables() {
        assert_eq!(
            ftl_variables(&core_fragment(|catalog| catalog.en_ftl)),
            ftl_variables(&core_fragment(|catalog| catalog.uk_ftl))
        );
    }
}
