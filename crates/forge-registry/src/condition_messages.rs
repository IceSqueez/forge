use crate::command_phrase::COMMAND_PHRASE_KEY;
use forge_types::{
    MessageCatalog, MessageCode, MessageRef, TriggerConfig, TypesError, UserText, VerbatimText,
};

const CONDITION_NAMESPACE: &str = "condition";

const FIRST_ARG: &str = "first";
const NEXT_ARG: &str = "next";
const PHRASE_ARG: &str = "phrase";
const POSITION_ARG: &str = "position";
const LETTER_ARG: &str = "letter";
const SPELLING_ARG: &str = "spelling";
const REPLACEMENT_ARG: &str = "replacement";

const ANY: MessageCode = MessageCode::from_static(CONDITION_NAMESPACE, "any");
const FIRST_TIME_CHATTERS: MessageCode =
    MessageCode::from_static(CONDITION_NAMESPACE, "first_time_chatters");
const COMMAND_PHRASE: MessageCode = MessageCode::from_static(CONDITION_NAMESPACE, "command_phrase");
const JOINED: MessageCode = MessageCode::from_static(CONDITION_NAMESPACE, "joined");
const DATE_PATTERN_INVALID: MessageCode =
    MessageCode::from_static(CONDITION_NAMESPACE, "date_pattern_invalid");
const DATE_PATTERN_EMPTY: MessageCode =
    MessageCode::from_static(CONDITION_NAMESPACE, "date_pattern_empty");
const DATE_PATTERN_UNTERMINATED_QUOTE: MessageCode =
    MessageCode::from_static(CONDITION_NAMESPACE, "date_pattern_unterminated_quote");
const DATE_PATTERN_UNSUPPORTED_LETTER: MessageCode =
    MessageCode::from_static(CONDITION_NAMESPACE, "date_pattern_unsupported_letter");
const DATE_PATTERN_UNSUPPORTED_LENGTH: MessageCode =
    MessageCode::from_static(CONDITION_NAMESPACE, "date_pattern_unsupported_length");
const DATE_PATTERN_REPLACED_SPELLING: MessageCode =
    MessageCode::from_static(CONDITION_NAMESPACE, "date_pattern_replaced_spelling");

pub const CONDITION_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: CONDITION_NAMESPACE,
    codes: &[
        ANY,
        FIRST_TIME_CHATTERS,
        COMMAND_PHRASE,
        JOINED,
        DATE_PATTERN_INVALID,
        DATE_PATTERN_EMPTY,
        DATE_PATTERN_UNTERMINATED_QUOTE,
        DATE_PATTERN_UNSUPPORTED_LETTER,
        DATE_PATTERN_UNSUPPORTED_LENGTH,
        DATE_PATTERN_REPLACED_SPELLING,
    ],
    en_ftl: include_str!("../locales/en/condition.ftl"),
    uk_ftl: include_str!("../locales/uk/condition.ftl"),
};

pub fn any_condition() -> UserText {
    ANY.into()
}

pub(crate) fn first_time_chatters_condition() -> UserText {
    FIRST_TIME_CHATTERS.into()
}

pub fn chat_command_condition(config: &TriggerConfig) -> UserText {
    config
        .get(COMMAND_PHRASE_KEY)
        .and_then(forge_types::Variant::as_str)
        .filter(|phrase| !phrase.is_empty())
        .map_or_else(any_condition, |phrase| {
            MessageRef::new(COMMAND_PHRASE)
                .with_arg(PHRASE_ARG, VerbatimText::new(phrase))
                .into()
        })
}

pub fn joined_condition(parts: impl IntoIterator<Item = MessageRef>) -> UserText {
    parts
        .into_iter()
        .reduce(|joined, next| {
            MessageRef::new(JOINED)
                .with_arg(FIRST_ARG, joined)
                .with_arg(NEXT_ARG, next)
        })
        .map_or_else(any_condition, UserText::from)
}

pub(crate) fn date_pattern_message(error: &TypesError) -> MessageRef {
    match error {
        TypesError::EmptyDatePattern => MessageRef::new(DATE_PATTERN_EMPTY),
        TypesError::UnterminatedQuote { position } => {
            MessageRef::new(DATE_PATTERN_UNTERMINATED_QUOTE).with_arg(POSITION_ARG, *position)
        }
        TypesError::UnsupportedLetter { letter, position } => {
            MessageRef::new(DATE_PATTERN_UNSUPPORTED_LETTER)
                .with_arg(LETTER_ARG, VerbatimText::new(letter.to_string()))
                .with_arg(POSITION_ARG, *position)
        }
        TypesError::UnsupportedLength {
            letter,
            spelling,
            position,
        } => MessageRef::new(DATE_PATTERN_UNSUPPORTED_LENGTH)
            .with_arg(LETTER_ARG, VerbatimText::new(letter.to_string()))
            .with_arg(SPELLING_ARG, VerbatimText::new(spelling.as_str()))
            .with_arg(POSITION_ARG, *position),
        TypesError::DotNetSpelling {
            spelling,
            replacement,
            position,
        } => MessageRef::new(DATE_PATTERN_REPLACED_SPELLING)
            .with_arg(SPELLING_ARG, VerbatimText::new(spelling.as_str()))
            .with_arg(REPLACEMENT_ARG, VerbatimText::new(*replacement))
            .with_arg(POSITION_ARG, *position),
        _ => MessageRef::new(DATE_PATTERN_INVALID),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_types::{MessageArg, Variant};

    use rstest::rstest;

    use super::*;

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

    fn phrase_config(phrase: Variant) -> TriggerConfig {
        TriggerConfig::from([(COMMAND_PHRASE_KEY.to_owned(), phrase)])
    }

    fn message_of(text: UserText) -> MessageRef {
        match text {
            UserText::Message(message) => message,
            UserText::Verbatim(text) => panic!("expected a message, got {text:?}"),
        }
    }

    fn every_constructor() -> Vec<MessageRef> {
        let length = TypesError::UnsupportedLength {
            letter: 'H',
            spelling: "HHH".to_owned(),
            position: 2,
        };
        let spelling = TypesError::DotNetSpelling {
            spelling: "tt".to_owned(),
            replacement: "a",
            position: 2,
        };
        vec![
            message_of(any_condition()),
            message_of(first_time_chatters_condition()),
            message_of(chat_command_condition(&phrase_config(Variant::String(
                "!hi".to_owned(),
            )))),
            message_of(joined_condition([
                MessageRef::new(ANY),
                MessageRef::new(ANY),
            ])),
            date_pattern_message(&TypesError::MissingDate),
            date_pattern_message(&TypesError::EmptyDatePattern),
            date_pattern_message(&TypesError::UnterminatedQuote { position: 2 }),
            date_pattern_message(&TypesError::UnsupportedLetter {
                letter: 'q',
                position: 2,
            }),
            date_pattern_message(&length),
            date_pattern_message(&spelling),
        ]
    }

    mod catalogue {
        use super::*;

        #[test]
        fn every_constructor_code_is_catalogued() {
            for message in every_constructor() {
                assert!(
                    CONDITION_MESSAGES.codes.contains(message.code()),
                    "{} not catalogued",
                    message.code()
                );
            }
        }

        #[rstest]
        #[case::english(CONDITION_MESSAGES.en_ftl)]
        #[case::ukrainian(CONDITION_MESSAGES.uk_ftl)]
        fn every_constructor_code_is_localized(#[case] ftl: &str) {
            let localized = ftl_variables(ftl);
            for message in every_constructor() {
                assert!(
                    localized.contains_key(&message.code().ftl_key()),
                    "{} missing",
                    message.code()
                );
            }
        }

        #[rstest]
        #[case::english(CONDITION_MESSAGES.en_ftl)]
        #[case::ukrainian(CONDITION_MESSAGES.uk_ftl)]
        fn every_constructor_passes_variables_its_message_uses(#[case] ftl: &str) {
            let localized = ftl_variables(ftl);
            for message in every_constructor() {
                let passed: BTreeSet<String> =
                    message.args().map(|(name, _)| name.to_owned()).collect();
                let used = localized
                    .get(&message.code().ftl_key())
                    .cloned()
                    .unwrap_or_default();
                assert_eq!(used, passed, "{} variables", message.code());
            }
        }

        #[test]
        fn every_catalogued_code_has_constructor_in_table() {
            let produced: BTreeSet<MessageCode> = every_constructor()
                .iter()
                .map(|m| m.code().clone())
                .collect();
            let catalogued: BTreeSet<MessageCode> =
                CONDITION_MESSAGES.codes.iter().cloned().collect();
            assert_eq!(produced, catalogued);
        }

        #[test]
        fn ukrainian_declares_same_messages_with_same_variables_as_english() {
            assert_eq!(
                ftl_variables(CONDITION_MESSAGES.uk_ftl),
                ftl_variables(CONDITION_MESSAGES.en_ftl)
            );
        }
    }

    mod chat_command_condition {
        use super::*;

        #[rstest]
        #[case::missing(TriggerConfig::new())]
        #[case::empty(phrase_config(Variant::String(String::new())))]
        #[case::not_text(phrase_config(Variant::Int(7)))]
        fn reads_as_any_without_usable_phrase(#[case] config: TriggerConfig) {
            assert_eq!(
                super::super::chat_command_condition(&config),
                any_condition()
            );
        }

        #[test]
        fn keeps_phrase_verbatim() {
            let phrase = "!{ $not_fluent }";
            let message = message_of(super::super::chat_command_condition(&phrase_config(
                Variant::String(phrase.to_owned()),
            )));
            let args: Vec<(&str, &MessageArg)> = message.args().collect();
            assert!(
                matches!(args.as_slice(), [(PHRASE_ARG, MessageArg::Verbatim(text))] if text.as_str() == phrase),
                "{args:?}"
            );
        }
    }

    mod joined_condition {
        use super::*;

        #[test]
        fn reads_as_any_without_parts() {
            assert_eq!(super::super::joined_condition([]), any_condition());
        }

        #[test]
        fn keeps_single_part_unwrapped() {
            let part = MessageRef::new(FIRST_TIME_CHATTERS);
            assert_eq!(
                super::super::joined_condition([part.clone()]),
                UserText::from(part)
            );
        }

        #[test]
        fn nests_three_parts_in_their_order() {
            let [first, second, third] =
                [ANY, FIRST_TIME_CHATTERS, DATE_PATTERN_EMPTY].map(MessageRef::new);
            let inner = MessageRef::new(JOINED)
                .with_arg(FIRST_ARG, first.clone())
                .with_arg(NEXT_ARG, second.clone());
            let expected = MessageRef::new(JOINED)
                .with_arg(FIRST_ARG, inner)
                .with_arg(NEXT_ARG, third.clone());
            assert_eq!(
                super::super::joined_condition([first, second, third]),
                UserText::from(expected)
            );
        }
    }
}
