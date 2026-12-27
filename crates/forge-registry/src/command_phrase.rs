use forge_types::{
    COMMAND_ARGS_VARIABLE, COMMAND_NAME_VARIABLE, COMMAND_TAIL_VARIABLE, DeclaredVariable,
    SynthesisHint, TriggerConfig, Variant, VariantKind,
};

pub const COMMAND_PHRASE_KEY: &str = "phrase";
pub const COMMAND_CASE_SENSITIVE_KEY: &str = "case_sensitive";

const SIGMA: char = '\u{3c3}';
const FINAL_SIGMA: char = '\u{3c2}';

pub(crate) fn command_name_declaration() -> DeclaredVariable {
    DeclaredVariable {
        name: COMMAND_NAME_VARIABLE.to_owned(),
        kind: VariantKind::String,
        synthesis: None,
    }
}

pub(crate) fn command_args_declaration() -> DeclaredVariable {
    DeclaredVariable {
        name: COMMAND_ARGS_VARIABLE.to_owned(),
        kind: VariantKind::Array,
        synthesis: None,
    }
}

pub(crate) fn command_tail_declaration() -> DeclaredVariable {
    DeclaredVariable {
        name: COMMAND_TAIL_VARIABLE.to_owned(),
        kind: VariantKind::String,
        synthesis: Some(SynthesisHint::Message),
    }
}

pub(crate) struct MatchedCommand<'m> {
    name: String,
    tail: &'m str,
}

impl<'m> MatchedCommand<'m> {
    pub(crate) fn read(message: &'m str, config: &TriggerConfig) -> Self {
        let phrase = configured_phrase(config);
        let case_sensitive = matches!(
            config.get(COMMAND_CASE_SENSITIVE_KEY),
            Some(Variant::Bool(true))
        );
        match rest_after_phrase(message, phrase, case_sensitive) {
            Some(rest) => Self {
                name: command_name_of(phrase),
                tail: rest.trim(),
            },
            None => {
                let line = message.trim();
                let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                Self {
                    name: command_name_of(word),
                    tail: rest.trim(),
                }
            }
        }
    }

    pub(crate) fn name(&self) -> Variant {
        Variant::String(self.name.clone())
    }

    pub(crate) fn tail(&self) -> Variant {
        Variant::String(self.tail.to_owned())
    }

    pub(crate) fn args(&self) -> Variant {
        Variant::Array(
            self.tail
                .split_whitespace()
                .map(|argument| Variant::String(argument.to_owned()))
                .collect(),
        )
    }
}

fn configured_phrase(config: &TriggerConfig) -> &str {
    match config.get(COMMAND_PHRASE_KEY) {
        Some(Variant::String(phrase)) => phrase.trim_end(),
        _ => "",
    }
}

fn command_name_of(phrase: &str) -> String {
    let word = phrase.split_whitespace().next().unwrap_or_default();
    let bare = word.trim_start_matches(|character: char| !character.is_alphanumeric());
    if bare.is_empty() { word } else { bare }.to_owned()
}

pub fn command_phrase_matches(message: &str, phrase: &str, case_sensitive: bool) -> bool {
    rest_after_phrase(message, phrase.trim_end(), case_sensitive).is_some()
}

fn rest_after_phrase<'m>(message: &'m str, phrase: &str, case_sensitive: bool) -> Option<&'m str> {
    if phrase.is_empty() {
        return None;
    }
    strip_phrase(message, phrase, case_sensitive)
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

fn folded(character: char) -> impl Iterator<Item = char> {
    character.to_lowercase().map(|lowered| {
        if lowered == FINAL_SIGMA {
            SIGMA
        } else {
            lowered
        }
    })
}

fn strip_phrase<'m>(message: &'m str, phrase: &str, case_sensitive: bool) -> Option<&'m str> {
    if case_sensitive {
        return message.strip_prefix(phrase);
    }
    let mut wanted = phrase.chars().flat_map(folded);
    let mut next_wanted = wanted.next();
    for (position, character) in message.char_indices() {
        if next_wanted.is_none() {
            return message.get(position..);
        }
        for lowered in folded(character) {
            if next_wanted != Some(lowered) {
                return None;
            }
            next_wanted = wanted.next();
        }
    }
    next_wanted.is_none().then_some("")
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const INSENSITIVE: bool = false;
    const SENSITIVE: bool = true;

    mod phrase_matches {
        use super::*;

        #[rstest]
        #[case::bare("!so")]
        #[case::space("!so viewer")]
        #[case::tab("!so\tviewer")]
        #[case::no_break_space("!so\u{a0}viewer")]
        #[case::trailing_space("!so ")]
        fn matches_whole_leading_word_at_any_word_end(#[case] message: &str) {
            assert!(command_phrase_matches(message, "!so", INSENSITIVE));
        }

        #[rstest]
        #[case::letter("!sound", "!so")]
        #[case::longer_command("!rollover", "!roll")]
        #[case::punctuation("!so,viewer", "!so")]
        #[case::emoji("!so😀", "!so")]
        fn never_matches_front_of_longer_word(
            #[case] message: &str,
            #[case] phrase: &str,
            #[values(INSENSITIVE, SENSITIVE)] case_sensitive: bool,
        ) {
            assert!(!command_phrase_matches(message, phrase, case_sensitive));
        }

        #[test]
        fn longer_of_two_prefix_sharing_commands_matches_its_own_word() {
            assert!(command_phrase_matches(
                "!rollover 5",
                "!rollover",
                INSENSITIVE
            ));
        }

        #[rstest]
        #[case::ends_inside_phrase("!s")]
        #[case::empty("")]
        #[case::later_in_line("hey !so")]
        #[case::leading_space(" !so")]
        fn never_matches_message_not_starting_with_whole_phrase(#[case] message: &str) {
            assert!(!command_phrase_matches(message, "!so", INSENSITIVE));
        }

        #[rstest]
        #[case::upper_message("!SO viewer", "!so")]
        #[case::upper_phrase("!so viewer", "!SO")]
        #[case::cyrillic("!ПРИВІТ друже", "!привіт")]
        #[case::final_sigma("!ΣΑΣ", "!σας")]
        fn matches_other_case_when_case_insensitive(#[case] message: &str, #[case] phrase: &str) {
            assert!(command_phrase_matches(message, phrase, INSENSITIVE));
        }

        #[rstest]
        #[case::latin("!SO viewer", "!so")]
        #[case::cyrillic("!ПРИВІТ друже", "!привіт")]
        fn rejects_other_case_when_case_sensitive(#[case] message: &str, #[case] phrase: &str) {
            assert!(!command_phrase_matches(message, phrase, SENSITIVE));
        }

        #[test]
        fn matches_same_case_when_case_sensitive() {
            assert!(command_phrase_matches("!so viewer", "!so", SENSITIVE));
        }

        #[rstest]
        #[case::upper_message("!STRAẞE", "!straße")]
        #[case::upper_phrase("!straße", "!STRAẞE")]
        fn folds_capital_sharp_s_to_sharp_s(#[case] message: &str, #[case] phrase: &str) {
            assert!(command_phrase_matches(message, phrase, INSENSITIVE));
        }

        #[rstest]
        #[case::expanded_message("!STRASSE", "!straße")]
        #[case::expanded_phrase("!straße", "!strasse")]
        fn never_expands_sharp_s_to_double_s(#[case] message: &str, #[case] phrase: &str) {
            assert!(!command_phrase_matches(message, phrase, INSENSITIVE));
        }

        #[rstest]
        #[case::bare("!İ")]
        #[case::followed_by_word("!İ now")]
        fn matches_character_lowering_to_two_against_both(#[case] message: &str) {
            assert!(command_phrase_matches(message, "!i\u{307}", INSENSITIVE));
        }

        #[test]
        fn rejects_character_lowering_to_two_against_only_first() {
            assert!(!command_phrase_matches("!İ", "!i", INSENSITIVE));
        }

        #[rstest]
        #[case::single_space("!so", "!so ")]
        #[case::double_space("!so viewer", "!so  ")]
        fn ignores_trailing_whitespace_in_phrase(
            #[case] message: &str,
            #[case] phrase: &str,
            #[values(INSENSITIVE, SENSITIVE)] case_sensitive: bool,
        ) {
            assert!(command_phrase_matches(message, phrase, case_sensitive));
        }

        #[rstest]
        fn blank_phrase_matches_nothing(
            #[values("", "   ", "\t")] phrase: &str,
            #[values("", "anything", "   ")] message: &str,
        ) {
            assert!(!command_phrase_matches(message, phrase, INSENSITIVE));
        }
    }

    mod matched_command {
        use super::*;

        fn trigger_config(phrase: Option<Variant>, case_sensitive: bool) -> TriggerConfig {
            let mut config = TriggerConfig::new();
            if let Some(phrase) = phrase {
                config.insert(COMMAND_PHRASE_KEY.to_owned(), phrase);
            }
            config.insert(
                COMMAND_CASE_SENSITIVE_KEY.to_owned(),
                Variant::Bool(case_sensitive),
            );
            config
        }

        fn phrase_config(phrase: &str, case_sensitive: bool) -> TriggerConfig {
            trigger_config(Some(Variant::String(phrase.to_owned())), case_sensitive)
        }

        fn text(value: &str) -> Variant {
            Variant::String(value.to_owned())
        }

        fn words(items: &[&str]) -> Variant {
            Variant::Array(items.iter().map(|item| text(item)).collect())
        }

        #[rstest]
        #[case::two_word_phrase("!shout out alice bob", "!shout out", "alice bob")]
        #[case::phrase_only("!shout out", "!shout out", "")]
        #[case::one_word_phrase("!so viewer", "!so", "viewer")]
        #[case::no_break_space("!so\u{a0}viewer", "!so", "viewer")]
        #[case::padded_tail("!so   a  b  ", "!so", "a  b")]
        fn tail_drops_whole_matched_phrase(
            #[case] message: &str,
            #[case] phrase: &str,
            #[case] tail: &str,
        ) {
            let matched = MatchedCommand::read(message, &phrase_config(phrase, SENSITIVE));

            assert_eq!(matched.tail(), text(tail));
        }

        #[rstest]
        #[case::two_word_phrase("!shout out alice", "!shout out", "shout")]
        #[case::one_word_phrase("!so viewer", "!so", "so")]
        fn name_is_first_word_of_phrase(
            #[case] message: &str,
            #[case] phrase: &str,
            #[case] name: &str,
        ) {
            let matched = MatchedCommand::read(message, &phrase_config(phrase, SENSITIVE));

            assert_eq!(matched.name(), text(name));
        }

        #[rstest]
        #[case::two_words("!shout out alice bob", "!shout out", &["alice", "bob"])]
        #[case::none("!shout out", "!shout out", &[])]
        #[case::padded("!so   a  b  ", "!so", &["a", "b"])]
        fn args_split_tail_at_whitespace(
            #[case] message: &str,
            #[case] phrase: &str,
            #[case] arguments: &[&str],
        ) {
            let matched = MatchedCommand::read(message, &phrase_config(phrase, SENSITIVE));

            assert_eq!(matched.args(), words(arguments));
        }

        #[rstest]
        #[case::latin("!SHOUT OUT Alice", "!shout out", "shout")]
        #[case::mixed("!sO x", "!So", "So")]
        #[case::cyrillic("!ПРИВІТ  світ   друже", "!привіт", "привіт")]
        fn name_takes_configured_spelling_whatever_case_chatter_typed(
            #[case] message: &str,
            #[case] phrase: &str,
            #[case] name: &str,
        ) {
            let matched = MatchedCommand::read(message, &phrase_config(phrase, INSENSITIVE));

            assert_eq!(matched.name(), text(name));
        }

        #[test]
        fn tail_keeps_chatter_spelling_when_case_insensitive() {
            let matched = MatchedCommand::read(
                "!ПРИВІТ  світ   друже",
                &phrase_config("!привіт", INSENSITIVE),
            );

            assert_eq!(matched.tail(), text("світ   друже"));
        }

        #[rstest]
        #[case::bang("!lurk now", "!lurk")]
        #[case::tilde("~lurk now", "~lurk")]
        #[case::markerless("lurk now", "lurk")]
        #[case::repeated_marker("!!lurk now", "!!lurk")]
        fn name_drops_every_leading_marker(#[case] message: &str, #[case] phrase: &str) {
            let matched = MatchedCommand::read(message, &phrase_config(phrase, INSENSITIVE));

            assert_eq!(matched.name(), text("lurk"));
        }

        #[rstest]
        #[case::space("!shout out ")]
        #[case::tab_and_spaces("!shout out\t  ")]
        fn tail_ignores_trailing_space_in_phrase(#[case] phrase: &str) {
            let matched =
                MatchedCommand::read("!shout out alice", &phrase_config(phrase, INSENSITIVE));

            assert_eq!(matched.tail(), text("alice"));
        }

        #[rstest]
        #[case::missing(
            "!SHOUT OUT alice",
            trigger_config(None, INSENSITIVE),
            "SHOUT",
            "OUT alice"
        )]
        #[case::blank(
            "!shout out alice",
            phrase_config("   ", INSENSITIVE),
            "shout",
            "out alice"
        )]
        #[case::not_text(
            "!shout out alice",
            trigger_config(Some(Variant::Int(1)), INSENSITIVE),
            "shout",
            "out alice"
        )]
        #[case::other_case(
            "!SHOUT OUT alice",
            phrase_config("!shout out", SENSITIVE),
            "SHOUT",
            "OUT alice"
        )]
        #[case::longer_word(
            "!shoutout alice",
            phrase_config("!shout", INSENSITIVE),
            "shoutout",
            "alice"
        )]
        #[case::padded("  !go now  ", trigger_config(None, INSENSITIVE), "go", "now")]
        #[case::bare_marker("!", trigger_config(None, INSENSITIVE), "!", "")]
        #[case::marker_run("!!! now", trigger_config(None, INSENSITIVE), "!!!", "now")]
        #[case::empty("", trigger_config(None, INSENSITIVE), "", "")]
        #[case::blank_line("   ", trigger_config(None, INSENSITIVE), "", "")]
        fn uncovered_line_splits_at_its_first_word(
            #[case] message: &str,
            #[case] config: TriggerConfig,
            #[case] name: &str,
            #[case] tail: &str,
        ) {
            let matched = MatchedCommand::read(message, &config);

            assert_eq!((matched.name(), matched.tail()), (text(name), text(tail)));
        }
    }
}
