#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod common;

use common::neutral_config;
use forge_tts_pipeline::{
    AppliedReplacement, BlocklistMode, EmoteTokenSet, EmoteTreatment, PipelineConfig,
    PipelineContext, PipelineResult, ReplacementOrigin, ReplacementRule, SkipReason, StageAction,
    StageName, StageOutcome, preview, process, process_speech,
};
use rstest::rstest;

const BLOCKED: PipelineResult = PipelineResult::Skip {
    reason: SkipReason::BlockedByWordFilter,
};

const EMPTY: PipelineResult = PipelineResult::Skip {
    reason: SkipReason::EmptyAfterProcessing,
};

fn ctx() -> PipelineContext<'static> {
    PipelineContext {
        viewer_name: "viewer",
        recent_messages: &[],
        speech_language: None,
    }
}

fn blocklist(entries: &[&str], mode: BlocklistMode, strip_emoji: bool) -> PipelineConfig {
    let mut config = PipelineConfig {
        word_blocklist: entries.iter().map(|entry| (*entry).to_owned()).collect(),
        blocklist_mode: mode,
        ..neutral_config()
    };
    config.output.strip_emoji = strip_emoji;
    config
}

fn censoring(entries: &[&str], strip_emoji: bool) -> PipelineConfig {
    blocklist(entries, BlocklistMode::Censor, strip_emoji)
}

fn skipping(entries: &[&str], strip_emoji: bool) -> PipelineConfig {
    blocklist(entries, BlocklistMode::SkipMessage, strip_emoji)
}

fn in_skip_mode(mut config: PipelineConfig) -> PipelineConfig {
    config.blocklist_mode = BlocklistMode::SkipMessage;
    config
}

fn speak(text: &str) -> PipelineResult {
    PipelineResult::Speak(text.to_owned())
}

fn stripping_twitch_emotes(entries: &[&str]) -> PipelineConfig {
    let mut config = censoring(entries, false);
    config.output.emote_treatment = EmoteTreatment::StripTwitch;
    config.emote_tokens = EmoteTokenSet {
        tokens: ["Kappa".to_owned()].into_iter().collect(),
    };
    config
}

fn colon_emotes_to_words(entries: &[&str]) -> PipelineConfig {
    let mut config = censoring(entries, false);
    config.output.emote_treatment = EmoteTreatment::ToWord;
    config
}

fn sanitizing(entries: &[&str]) -> PipelineConfig {
    let mut config = censoring(entries, false);
    config.output.sanitize_punctuation = true;
    config
}

fn stripping_emoji_and_sanitizing(entries: &[&str]) -> PipelineConfig {
    let mut config = sanitizing(entries);
    config.output.strip_emoji = true;
    config
}

fn stage(outcomes: &[StageOutcome], name: StageName) -> &StageOutcome {
    outcomes
        .iter()
        .find(|outcome| outcome.stage == name)
        .unwrap()
}

fn blocked_mark(
    output_range: std::ops::Range<usize>,
    original: &str,
    entry_index: usize,
) -> AppliedReplacement {
    AppliedReplacement {
        output_range,
        original: original.to_owned(),
        replacement: "[beep]".to_owned(),
        origin: ReplacementOrigin::BlockedWordIndex(entry_index),
    }
}

#[derive(Clone, Copy)]
enum LateMatch {
    EmoteStrippingJoinsPhrase,
    EmoteStrippingBesideEarlyMatch,
    ColonEmotesJoinWord,
    ColonEmotesBesideEarlyMatch,
    DoubledPunctuationCollapsesIntoEntry,
    CollapsedPunctuationBesideEarlyMatch,
    StrippedEmojiLeavePunctuationToCollapse,
    StrippedEmojiBesideEarlyMatch,
}

impl LateMatch {
    fn config(self) -> PipelineConfig {
        match self {
            Self::EmoteStrippingJoinsPhrase | Self::EmoteStrippingBesideEarlyMatch => {
                stripping_twitch_emotes(&["bad word", "gtfo"])
            }
            Self::ColonEmotesJoinWord | Self::ColonEmotesBesideEarlyMatch => {
                colon_emotes_to_words(&["badword", "gtfo"])
            }
            Self::DoubledPunctuationCollapsesIntoEntry
            | Self::CollapsedPunctuationBesideEarlyMatch => sanitizing(&["a!b", "gtfo"]),
            Self::StrippedEmojiLeavePunctuationToCollapse | Self::StrippedEmojiBesideEarlyMatch => {
                stripping_emoji_and_sanitizing(&["a!b", "gtfo"])
            }
        }
    }

    fn input(self) -> &'static str {
        match self {
            Self::EmoteStrippingJoinsPhrase => "a bad Kappa word b",
            Self::EmoteStrippingBesideEarlyMatch => "gtfo a bad Kappa word",
            Self::ColonEmotesJoinWord => "say :bad::word: now",
            Self::ColonEmotesBesideEarlyMatch => ":bad::word: gtfo",
            Self::DoubledPunctuationCollapsesIntoEntry => "x a!!b y",
            Self::CollapsedPunctuationBesideEarlyMatch => "a!!!b gtfo",
            Self::StrippedEmojiLeavePunctuationToCollapse => "a🎉!🎉!b",
            Self::StrippedEmojiBesideEarlyMatch => "gtfo a🎉!🎉!b",
        }
    }

    fn censored(self) -> &'static str {
        match self {
            Self::EmoteStrippingJoinsPhrase => "a [beep] b",
            Self::EmoteStrippingBesideEarlyMatch => "[beep] a [beep]",
            Self::ColonEmotesJoinWord => "say [beep] now",
            Self::DoubledPunctuationCollapsesIntoEntry => "x [beep] y",
            Self::StrippedEmojiLeavePunctuationToCollapse => "[beep]",
            Self::ColonEmotesBesideEarlyMatch
            | Self::CollapsedPunctuationBesideEarlyMatch
            | Self::StrippedEmojiBesideEarlyMatch => "[beep] [beep]",
        }
    }
}

mod hidden_chars {
    use super::*;

    #[rstest]
    fn censor_still_finds_word_split_by_unspoken_char(
        #[values(
            '\u{200D}',
            '\u{200B}',
            '\u{00AD}',
            '\u{E0041}',
            '\u{FEFF}',
            '\u{FE0F}',
            '\u{3164}',
            '\u{2800}',
            '\u{0}',
            '\u{7}',
            '\u{1B}',
            '\u{1F}',
            '\u{7F}',
            '\u{80}',
            '\u{9F}'
        )]
        hidden: char,
        #[values(false, true)] strip_emoji: bool,
    ) {
        assert_eq!(
            process(
                &format!("say ba{hidden}d now"),
                &censoring(&["bad"], strip_emoji),
                &ctx()
            ),
            speak("say [beep] now")
        );
    }

    #[rstest]
    fn skip_mode_still_finds_word_split_by_unspoken_char(
        #[values(
            '\u{200D}',
            '\u{200B}',
            '\u{00AD}',
            '\u{E0041}',
            '\u{FEFF}',
            '\u{FE0F}',
            '\u{3164}',
            '\u{2800}',
            '\u{0}',
            '\u{7}',
            '\u{1B}',
            '\u{1F}',
            '\u{7F}',
            '\u{80}',
            '\u{9F}'
        )]
        hidden: char,
        #[values(false, true)] strip_emoji: bool,
    ) {
        assert_eq!(
            process(
                &format!("say ba{hidden}d now"),
                &skipping(&["bad"], strip_emoji),
                &ctx()
            ),
            BLOCKED
        );
    }

    #[rstest]
    #[case::joiner_before_word_kept("x\u{200D}bad", false, "x\u{200D}bad")]
    #[case::joiner_before_word_stripped("x\u{200D}bad", true, "xbad")]
    #[case::joiner_after_word_kept("bad\u{200D}x", false, "bad\u{200D}x")]
    #[case::joiner_after_word_stripped("bad\u{200D}x", true, "badx")]
    #[case::joiners_around_word_kept("\u{200D}bad\u{200D}!", false, "\u{200D}[beep]\u{200D}!")]
    #[case::joiners_around_word_stripped("\u{200D}bad\u{200D}!", true, "[beep]!")]
    #[case::filler_before_word_kept("x\u{3164}bad", false, "x\u{3164}bad")]
    #[case::filler_before_word_stripped("x\u{3164}bad", true, "x\u{3164}bad")]
    #[case::filler_after_word_kept("bad\u{3164}x", false, "bad\u{3164}x")]
    #[case::filler_after_word_stripped("bad\u{3164}x", true, "bad\u{3164}x")]
    #[case::leading_filler_kept("\u{3164}bad", false, "\u{3164}[beep]")]
    #[case::leading_filler_stripped("\u{3164}bad", true, "\u{3164}[beep]")]
    #[case::control_before_word("x\u{7}bad", false, "x\u{7}bad")]
    #[case::control_after_word("bad\u{7F}x", false, "bad\u{7F}x")]
    #[case::controls_around_word("\u{7}bad\u{80}!", false, "\u{7}[beep]\u{80}!")]
    fn censor_judges_word_boundaries_across_unspoken_chars(
        #[case] input: &str,
        #[case] strip_emoji: bool,
        #[case] expected: &str,
    ) {
        assert_eq!(
            process(input, &censoring(&["bad"], strip_emoji), &ctx()),
            speak(expected)
        );
    }

    #[rstest]
    #[case::joiners_around_word("\u{200D}bad\u{200D}!")]
    #[case::leading_filler("\u{3164}bad")]
    fn skip_mode_blocks_whole_word_beside_unspoken_chars(
        #[case] input: &str,
        #[values(false, true)] strip_emoji: bool,
    ) {
        assert_eq!(
            process(input, &skipping(&["bad"], strip_emoji), &ctx()),
            BLOCKED
        );
    }

    #[rstest]
    #[case::joiner_before_word("x\u{200D}bad")]
    #[case::joiner_after_word("bad\u{200D}x")]
    #[case::filler_before_word("x\u{3164}bad")]
    #[case::filler_after_word("bad\u{3164}x")]
    fn skip_mode_speaks_word_glued_through_unspoken_char(
        #[case] input: &str,
        #[values(false, true)] strip_emoji: bool,
    ) {
        assert_ne!(
            process(input, &skipping(&["bad"], strip_emoji), &ctx()),
            BLOCKED
        );
    }
}

mod whitespace {
    use super::*;

    #[rstest]
    fn censor_entry_space_matches_any_unicode_whitespace_run(
        #[values(
            " ",
            "  ",
            "\u{A0}",
            "\u{2003}",
            "\t",
            "\n",
            "\u{3000}\u{A0}",
            " \u{200B} ",
            "\u{200B} ",
            " \u{200B}"
        )]
        separator: &str,
    ) {
        assert_eq!(
            process(
                &format!("a bad{separator}word b"),
                &censoring(&["bad word"], false),
                &ctx()
            ),
            speak("a [beep] b")
        );
    }

    #[rstest]
    fn skip_mode_entry_space_matches_any_unicode_whitespace_run(
        #[values(
            " ",
            "  ",
            "\u{A0}",
            "\u{2003}",
            "\t",
            "\n",
            "\u{3000}\u{A0}",
            " \u{200B} ",
            "\u{200B} ",
            " \u{200B}"
        )]
        separator: &str,
    ) {
        assert_eq!(
            process(
                &format!("a bad{separator}word b"),
                &skipping(&["bad word"], false),
                &ctx()
            ),
            BLOCKED
        );
    }

    #[rstest]
    #[case::tab_inside_word("ba\td", "bad", "ba\td")]
    #[case::newline_inside_word("ba\nd", "bad", "ba\nd")]
    #[case::next_line_inside_word("ba\u{85}d", "bad", "ba\u{85}d")]
    #[case::tab_before_word("x\tbad", "bad", "x\t[beep]")]
    #[case::newline_after_word("bad\nx", "bad", "[beep]\nx")]
    #[case::control_then_tab_inside_phrase("bad\u{7}\tword", "bad word", "[beep]")]
    fn whitespace_controls_stay_whitespace(
        #[case] input: &str,
        #[case] entry: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(
            process(input, &censoring(&[entry], false), &ctx()),
            speak(expected)
        );
    }
}

mod entries {
    use super::*;

    #[rstest]
    #[case::inner_joiner("ba\u{200D}d", "bad")]
    #[case::leading_byte_order_mark("\u{FEFF}bad", "bad")]
    #[case::surrounding_spaces(" bad ", "bad")]
    #[case::double_space("bad  word", "bad word")]
    #[case::no_break_space_against_tab("bad\u{A0}word", "bad\tword")]
    fn censor_matches_entry_in_its_spoken_form(#[case] entry: &str, #[case] input: &str) {
        assert_eq!(
            process(input, &censoring(&[entry], false), &ctx()),
            speak("[beep]")
        );
    }

    #[rstest]
    #[case::inner_joiner("ba\u{200D}d", "bad")]
    #[case::leading_byte_order_mark("\u{FEFF}bad", "bad")]
    #[case::surrounding_spaces(" bad ", "bad")]
    #[case::double_space("bad  word", "bad word")]
    #[case::no_break_space_against_tab("bad\u{A0}word", "bad\tword")]
    fn skip_mode_matches_entry_in_its_spoken_form(#[case] entry: &str, #[case] input: &str) {
        assert_eq!(process(input, &skipping(&[entry], false), &ctx()), BLOCKED);
    }

    #[rstest]
    fn entry_empty_after_normalisation_matches_nothing(
        #[values("hello", "\u{200B}hello", "a  b")] input: &str,
        #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
    ) {
        let entries = ["\u{200B}", "   ", "\u{FE0F}\u{200D}", "\u{7}\u{7F}"];
        assert_eq!(
            process(input, &blocklist(&entries, mode, false), &ctx()),
            speak(input)
        );
    }

    #[test]
    fn empty_entry_keeps_its_slot_in_mark_index() {
        let (_, outcomes) = preview("bad", &censoring(&["\u{200B}", "bad"], false), &ctx());
        assert_eq!(
            stage(&outcomes, StageName::WordBlocklist).replacements,
            vec![blocked_mark(0..6, "bad", 1)]
        );
    }

    #[test]
    fn shorter_entry_matches_where_longer_entry_lacks_word_boundary() {
        let config = censoring(&["🎉", "🎉 party"], false);
        assert_eq!(
            process("wow🎉 partying", &config, &ctx()),
            speak("wow[beep] partying")
        );
    }
}

mod emoji_entries {
    use super::*;

    #[rstest]
    #[case::plain_emoji_stripped("🎉", "a 🎉 b", true, "a [beep] b")]
    #[case::plain_emoji_kept("🎉", "a 🎉 b", false, "a [beep] b")]
    #[case::selector_entry_selector_input_stripped(
        "❤\u{FE0F}",
        "i ❤\u{FE0F} you",
        true,
        "i [beep] you"
    )]
    #[case::selector_entry_selector_input_kept(
        "❤\u{FE0F}",
        "i ❤\u{FE0F} you",
        false,
        "i [beep]\u{FE0F} you"
    )]
    #[case::selector_entry_bare_input("❤\u{FE0F}", "i ❤ you", false, "i [beep] you")]
    #[case::bare_entry_selector_input_stripped("❤", "i ❤\u{FE0F} you", true, "i [beep] you")]
    #[case::bare_entry_selector_input_kept("❤", "i ❤\u{FE0F} you", false, "i [beep]\u{FE0F} you")]
    fn censor_matches_with_or_without_variation_selector(
        #[case] entry: &str,
        #[case] input: &str,
        #[case] strip_emoji: bool,
        #[case] expected: &str,
    ) {
        assert_eq!(
            process(input, &censoring(&[entry], strip_emoji), &ctx()),
            speak(expected)
        );
    }

    #[rstest]
    #[case::plain_emoji_stripped("🎉", "a 🎉 b", true)]
    #[case::plain_emoji_kept("🎉", "a 🎉 b", false)]
    #[case::selector_entry_selector_input_stripped("❤\u{FE0F}", "i ❤\u{FE0F} you", true)]
    #[case::selector_entry_selector_input_kept("❤\u{FE0F}", "i ❤\u{FE0F} you", false)]
    #[case::selector_entry_bare_input("❤\u{FE0F}", "i ❤ you", false)]
    #[case::bare_entry_selector_input_stripped("❤", "i ❤\u{FE0F} you", true)]
    #[case::bare_entry_selector_input_kept("❤", "i ❤\u{FE0F} you", false)]
    fn skip_mode_matches_with_or_without_variation_selector(
        #[case] entry: &str,
        #[case] input: &str,
        #[case] strip_emoji: bool,
    ) {
        assert_eq!(
            process(input, &skipping(&[entry], strip_emoji), &ctx()),
            BLOCKED
        );
    }

    #[rstest]
    #[case::emoji_inside_word_stripped("bad", "ba🎉d", true, "[beep]")]
    #[case::emoji_inside_word_spoken("bad", "ba🎉d", false, "ba🎉d")]
    #[case::emoji_inside_phrase_stripped("bad word", "bad 🎉 word", true, "[beep]")]
    #[case::emoji_inside_phrase_spoken("bad word", "bad 🎉 word", false, "bad 🎉 word")]
    #[case::emoji_after_word_stripped("bad", "bad🎉x", true, "badx")]
    #[case::emoji_after_word_spoken("bad", "bad🎉x", false, "[beep]🎉x")]
    #[case::emoji_before_word_stripped("bad", "x🎉bad", true, "xbad")]
    #[case::emoji_before_word_spoken("bad", "x🎉bad", false, "x🎉[beep]")]
    fn censor_treats_emoji_as_separator_only_while_spoken(
        #[case] entry: &str,
        #[case] input: &str,
        #[case] strip_emoji: bool,
        #[case] expected: &str,
    ) {
        assert_eq!(
            process(input, &censoring(&[entry], strip_emoji), &ctx()),
            speak(expected)
        );
    }

    #[rstest]
    #[case::emoji_inside_word_stripped("bad", "ba🎉d", true)]
    #[case::emoji_inside_phrase_stripped("bad word", "bad 🎉 word", true)]
    #[case::emoji_after_word_spoken("bad", "bad🎉x", false)]
    #[case::emoji_before_word_spoken("bad", "x🎉bad", false)]
    fn skip_mode_blocks_when_spoken_form_holds_whole_word(
        #[case] entry: &str,
        #[case] input: &str,
        #[case] strip_emoji: bool,
    ) {
        assert_eq!(
            process(input, &skipping(&[entry], strip_emoji), &ctx()),
            BLOCKED
        );
    }

    #[rstest]
    #[case::emoji_inside_word_spoken("bad", "ba🎉d", false)]
    #[case::emoji_inside_phrase_spoken("bad word", "bad 🎉 word", false)]
    #[case::emoji_after_word_stripped("bad", "bad🎉x", true)]
    #[case::emoji_before_word_stripped("bad", "x🎉bad", true)]
    fn skip_mode_speaks_when_spoken_form_lacks_whole_word(
        #[case] entry: &str,
        #[case] input: &str,
        #[case] strip_emoji: bool,
    ) {
        assert_ne!(
            process(input, &skipping(&[entry], strip_emoji), &ctx()),
            BLOCKED
        );
    }
}

mod edges_without_word_chars {
    use super::*;

    #[rstest]
    #[case::emoji_after_word("🎉", "wow🎉", "wow[beep]")]
    #[case::emoji_before_word("🎉", "🎉wow", "[beep]wow")]
    #[case::emoji_inside_word("🎉", "wo🎉w", "wo[beep]w")]
    #[case::punctuation_inside_word("!!", "a!!b", "a[beep]b")]
    #[case::symbol_start_after_word("#tag", "x#tag", "x[beep]")]
    #[case::symbol_end_before_word("tag#", "tag#x", "[beep]x")]
    fn censor_needs_no_boundary_on_symbol_edge(
        #[case] entry: &str,
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(
            process(input, &censoring(&[entry], false), &ctx()),
            speak(expected)
        );
    }

    #[rstest]
    #[case::emoji_after_word("🎉", "wow🎉")]
    #[case::emoji_before_word("🎉", "🎉wow")]
    #[case::emoji_inside_word("🎉", "wo🎉w")]
    #[case::punctuation_inside_word("!!", "a!!b")]
    #[case::symbol_start_after_word("#tag", "x#tag")]
    #[case::symbol_end_before_word("tag#", "tag#x")]
    fn skip_mode_needs_no_boundary_on_symbol_edge(#[case] entry: &str, #[case] input: &str) {
        assert_eq!(process(input, &skipping(&[entry], false), &ctx()), BLOCKED);
    }

    #[rstest]
    #[case::letter_end_glued_to_word("#tag", "x#tagged")]
    #[case::letter_start_glued_to_word("tag#", "xtag#")]
    #[case::word_entry_at_word_end("bad", "wowbad")]
    #[case::word_entry_at_word_start("bad", "badwow")]
    fn keeps_word_glued_to_letter_edge(
        #[case] entry: &str,
        #[case] input: &str,
        #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
    ) {
        assert_eq!(
            process(input, &blocklist(&[entry], mode, false), &ctx()),
            speak(input)
        );
    }
}

mod late_match {
    use super::*;

    #[rstest]
    fn censors_phrase_appearing_only_after_output_transforms(
        #[values(
            LateMatch::EmoteStrippingJoinsPhrase,
            LateMatch::EmoteStrippingBesideEarlyMatch,
            LateMatch::ColonEmotesJoinWord,
            LateMatch::ColonEmotesBesideEarlyMatch,
            LateMatch::DoubledPunctuationCollapsesIntoEntry,
            LateMatch::CollapsedPunctuationBesideEarlyMatch,
            LateMatch::StrippedEmojiLeavePunctuationToCollapse,
            LateMatch::StrippedEmojiBesideEarlyMatch
        )]
        case: LateMatch,
    ) {
        assert_eq!(
            process(case.input(), &case.config(), &ctx()),
            speak(case.censored())
        );
    }

    #[rstest]
    fn skips_message_whose_phrase_appears_only_after_output_transforms(
        #[values(
            LateMatch::EmoteStrippingJoinsPhrase,
            LateMatch::EmoteStrippingBesideEarlyMatch,
            LateMatch::ColonEmotesJoinWord,
            LateMatch::ColonEmotesBesideEarlyMatch,
            LateMatch::DoubledPunctuationCollapsesIntoEntry,
            LateMatch::CollapsedPunctuationBesideEarlyMatch,
            LateMatch::StrippedEmojiLeavePunctuationToCollapse,
            LateMatch::StrippedEmojiBesideEarlyMatch
        )]
        case: LateMatch,
    ) {
        assert_eq!(
            process(case.input(), &in_skip_mode(case.config()), &ctx()),
            BLOCKED
        );
    }

    #[rstest]
    fn marks_blocklist_stage_transformed(
        #[values(
            LateMatch::EmoteStrippingJoinsPhrase,
            LateMatch::EmoteStrippingBesideEarlyMatch,
            LateMatch::ColonEmotesJoinWord,
            LateMatch::ColonEmotesBesideEarlyMatch,
            LateMatch::DoubledPunctuationCollapsesIntoEntry,
            LateMatch::CollapsedPunctuationBesideEarlyMatch,
            LateMatch::StrippedEmojiLeavePunctuationToCollapse,
            LateMatch::StrippedEmojiBesideEarlyMatch
        )]
        case: LateMatch,
    ) {
        let (_, outcomes) = preview(case.input(), &case.config(), &ctx());
        assert_eq!(
            stage(&outcomes, StageName::WordBlocklist).action,
            StageAction::Transformed
        );
    }

    #[rstest]
    fn leaves_output_stage_nothing_to_do(
        #[values(
            LateMatch::EmoteStrippingJoinsPhrase,
            LateMatch::EmoteStrippingBesideEarlyMatch,
            LateMatch::ColonEmotesJoinWord,
            LateMatch::ColonEmotesBesideEarlyMatch,
            LateMatch::DoubledPunctuationCollapsesIntoEntry,
            LateMatch::CollapsedPunctuationBesideEarlyMatch,
            LateMatch::StrippedEmojiLeavePunctuationToCollapse,
            LateMatch::StrippedEmojiBesideEarlyMatch
        )]
        case: LateMatch,
    ) {
        let (_, outcomes) = preview(case.input(), &case.config(), &ctx());
        assert_eq!(
            stage(&outcomes, StageName::Output).action,
            StageAction::PassedThrough
        );
    }

    #[test]
    fn skip_is_reported_at_blocklist_stage_of_preview() {
        let config = in_skip_mode(colon_emotes_to_words(&["badword"]));
        let (_, outcomes) = preview(":bad::word:", &config, &ctx());
        assert_eq!(
            stage(&outcomes, StageName::WordBlocklist).action,
            StageAction::Skipped {
                reason: SkipReason::BlockedByWordFilter
            }
        );
    }

    #[rstest]
    #[case::colon_emotes(
        colon_emotes_to_words(&["gtfo", "badword"]),
        "say :bad::word: now",
        "say [beep] now",
        vec![blocked_mark(4..10, "badword", 1)]
    )]
    #[case::emote_stripping(
        stripping_twitch_emotes(&["bad word"]),
        "a bad Kappa word b",
        "a [beep] b",
        vec![blocked_mark(2..8, "bad word", 0)]
    )]
    #[case::doubled_punctuation(
        sanitizing(&["a!b"]),
        "x a!!b y",
        "x [beep] y",
        vec![blocked_mark(2..8, "a!b", 0)]
    )]
    #[case::cyrillic_before_mark_counts_in_bytes(
        stripping_twitch_emotes(&["дурень слово"]),
        "дякую дурень Kappa слово",
        "дякую [beep]",
        vec![blocked_mark(11..17, "дурень слово", 0)]
    )]
    #[case::early_mark_compressed_by_stripped_emote(
        stripping_twitch_emotes(&["гидота", "дурень слово"]),
        "Kappa гидота дурень Kappa слово",
        "[beep] [beep]",
        vec![blocked_mark(0..6, "гидота", 0), blocked_mark(7..13, "дурень слово", 1)]
    )]
    #[case::early_mark_compressed_by_collapsed_punctuation(
        sanitizing(&["gtfo", "a!b"]),
        "wow!!! gtfo a!!b",
        "wow! [beep] [beep]",
        vec![blocked_mark(5..11, "gtfo", 0), blocked_mark(12..18, "a!b", 1)]
    )]
    #[case::early_mark_compressed_by_colon_delimiters(
        colon_emotes_to_words(&["gtfo", "badword"]),
        ":hi: gtfo :bad::word:",
        "hi [beep] [beep]",
        vec![blocked_mark(3..9, "gtfo", 0), blocked_mark(10..16, "badword", 1)]
    )]
    fn mark_names_transformed_fragment_within_stage_output(
        #[case] config: PipelineConfig,
        #[case] input: &str,
        #[case] stage_output: &str,
        #[case] expected: Vec<AppliedReplacement>,
    ) {
        let (_, outcomes) = preview(input, &config, &ctx());
        let blocklist_stage = stage(&outcomes, StageName::WordBlocklist);
        assert_eq!(
            (
                blocklist_stage.output.as_str(),
                &blocklist_stage.replacements
            ),
            (stage_output, &expected)
        );
    }

    #[rstest]
    #[case::emote_token(stripping_twitch_emotes(&["bad word"]), "fine Kappa text")]
    #[case::colon_emote(colon_emotes_to_words(&["bad word"]), "fine :wave: text")]
    #[case::doubled_punctuation(sanitizing(&["a!b"]), "wow!! text")]
    fn blocklist_stage_without_match_passes_text_through(
        #[case] config: PipelineConfig,
        #[case] input: &str,
    ) {
        let (_, outcomes) = preview(input, &config, &ctx());
        let blocklist_stage = stage(&outcomes, StageName::WordBlocklist);
        assert_eq!(
            (blocklist_stage.output.as_str(), &blocklist_stage.action),
            (input, &StageAction::PassedThrough)
        );
    }

    #[rstest]
    #[case::emote_token(stripping_twitch_emotes(&["bad word"]), "fine Kappa text")]
    #[case::colon_emote(colon_emotes_to_words(&["bad word"]), "fine :wave: text")]
    #[case::doubled_punctuation(sanitizing(&["a!b"]), "wow!! text")]
    fn output_stage_transforms_when_blocklist_found_no_match(
        #[case] config: PipelineConfig,
        #[case] input: &str,
    ) {
        let (_, outcomes) = preview(input, &config, &ctx());
        assert_eq!(
            stage(&outcomes, StageName::Output).action,
            StageAction::Transformed
        );
    }

    #[test]
    fn early_match_leaves_colon_emote_for_output_stage() {
        let (_, outcomes) = preview("gtfo :wave:", &colon_emotes_to_words(&["gtfo"]), &ctx());
        assert_eq!(
            stage(&outcomes, StageName::WordBlocklist).output,
            "[beep] :wave:"
        );
    }

    #[test]
    fn early_match_then_output_stage_speaks_colon_emote_as_word() {
        assert_eq!(
            process("gtfo :wave:", &colon_emotes_to_words(&["gtfo"]), &ctx()),
            speak("[beep] wave")
        );
    }
}

mod censor_token {
    use super::*;

    #[rstest]
    #[case::blocked_word(colon_emotes_to_words(&["bad", "beep"]), "bad", "[beep]")]
    #[case::entry_equal_to_censor_word(colon_emotes_to_words(&["bad", "beep"]), "beep", "[beep]")]
    #[case::beside_late_colon_match(
        colon_emotes_to_words(&["bad", "beep"]),
        ":ba::d: bad",
        "[beep] [beep]"
    )]
    #[case::bracketed_beside_late_colon_match(
        colon_emotes_to_words(&["bad", "beep"]),
        "[bad] :be::ep:",
        "[[beep]] [beep]"
    )]
    #[case::open_bracket_when_sanitizing(sanitizing(&["bad", "beep"]), "[bad", "[beep]")]
    #[case::open_bracket_beside_late_punctuation_match(
        sanitizing(&["bad", "beep", "a!b"]),
        "[bad a!!b",
        "[beep] [beep]"
    )]
    fn is_never_rechecked_by_later_entries(
        #[case] config: PipelineConfig,
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(process(input, &config, &ctx()), speak(expected));
    }

    #[test]
    fn late_match_assembling_literal_token_is_censored() {
        assert_eq!(
            process("[:be::ep:]", &colon_emotes_to_words(&["beep"]), &ctx()),
            speak("[[beep]]")
        );
    }

    #[test]
    fn late_match_assembling_literal_token_is_marked() {
        let (_, outcomes) = preview("[:be::ep:]", &colon_emotes_to_words(&["beep"]), &ctx());
        assert_eq!(
            stage(&outcomes, StageName::WordBlocklist).replacements,
            vec![blocked_mark(1..7, "beep", 0)]
        );
    }

    #[test]
    fn late_match_assembling_literal_token_skips_in_skip_mode() {
        let config = in_skip_mode(colon_emotes_to_words(&["beep"]));
        assert_eq!(
            (
                process("[:be::ep:]", &config, &ctx()),
                preview("[:be::ep:]", &config, &ctx()).0
            ),
            (BLOCKED, BLOCKED)
        );
    }

    #[test]
    fn late_match_on_literal_token_entry_keeps_its_mark() {
        let (result, outcomes) = preview("[:be::ep:]", &colon_emotes_to_words(&["[beep]"]), &ctx());
        assert_eq!(
            (
                result,
                stage(&outcomes, StageName::WordBlocklist)
                    .replacements
                    .clone()
            ),
            (speak("[beep]"), vec![blocked_mark(0..6, "[beep]", 0)])
        );
    }

    #[rstest]
    #[case::bracket_before_token(sanitizing(&["gtfo"]), "[gtfo", "[beep]", vec![(0, 6)])]
    #[case::bracket_after_token(sanitizing(&["gtfo"]), "gtfo]", "[beep]", vec![(0, 6)])]
    #[case::brackets_on_both_sides(sanitizing(&["gtfo"]), "[gtfo]", "[beep]", vec![(0, 6)])]
    #[case::longer_bracket_run(sanitizing(&["gtfo"]), "x [[[gtfo]]] y", "x [beep] y", vec![(2, 8)])]
    #[case::bracket_before_token_beside_late_match(
        sanitizing(&["gtfo", "a!b"]),
        "[gtfo a!!b",
        "[beep] [beep]",
        vec![(0, 6), (7, 13)]
    )]
    #[case::late_token_inside_brackets(sanitizing(&["a!b"]), "[a!!b]", "[beep]", vec![(0, 6)])]
    fn mark_slices_exactly_token_when_sanitizing_collapses_brackets(
        #[case] config: PipelineConfig,
        #[case] input: &str,
        #[case] expected_output: &str,
        #[case] expected_marks: Vec<(usize, usize)>,
    ) {
        let (result, outcomes) = preview(input, &config, &ctx());
        let marks: Vec<(usize, usize)> = stage(&outcomes, StageName::Output)
            .replacements
            .iter()
            .map(|mark| (mark.output_range.start, mark.output_range.end))
            .collect();
        assert_eq!((result, marks), (speak(expected_output), expected_marks));
    }
}

mod scope {
    use super::*;

    #[rstest]
    fn ignores_display_name_prefix(
        #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
    ) {
        let context = PipelineContext {
            viewer_name: "bad",
            ..ctx()
        };
        let mut config = colon_emotes_to_words(&["bad"]);
        config.blocklist_mode = mode;
        config.output.read_display_name_first = true;
        assert_eq!(
            process("hello", &config, &context),
            speak("bad says: hello")
        );
    }

    #[rstest]
    fn ignores_replacement_output(
        #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
    ) {
        let mut config = colon_emotes_to_words(&["bad"]);
        config.blocklist_mode = mode;
        config.replacement_rules = vec![ReplacementRule::Text {
            pattern: "hello".into(),
            replacement: "bad".into(),
        }];
        assert_eq!(process("hello there", &config, &ctx()), speak("bad there"));
    }
}

mod unspoken_message {
    use super::*;

    #[rstest]
    fn ends_empty_when_only_unspoken_chars_remain(
        #[values(
            "\u{200B}",
            "\u{200D}\u{FE0F}",
            " \u{3164} \u{2800} ",
            "\u{7}",
            "\u{7F}\t\u{80}"
        )]
        input: &str,
        #[values(false, true)] read_display_name_first: bool,
    ) {
        let mut config = neutral_config();
        config.output.read_display_name_first = read_display_name_first;
        assert_eq!(
            (
                process(input, &config, &ctx()),
                preview(input, &config, &ctx()).0
            ),
            (EMPTY, EMPTY)
        );
    }

    #[rstest]
    fn ends_empty_when_stripped_emoji_leaves_only_joiner(
        #[values(false, true)] read_display_name_first: bool,
    ) {
        let mut config = censoring(&[], true);
        config.output.read_display_name_first = read_display_name_first;
        assert_eq!(
            (
                process("🎉\u{200D}", &config, &ctx()),
                preview("🎉\u{200D}", &config, &ctx()).0
            ),
            (EMPTY, EMPTY)
        );
    }

    #[rstest]
    #[case::letter_after_space("\u{200B}a")]
    #[case::punctuation_before_control("!\u{7}")]
    #[case::emoji_after_joiner("\u{200D}🎉")]
    fn visible_char_keeps_message_text(#[case] input: &str) {
        let config = neutral_config();
        assert_eq!(
            (
                process(input, &config, &ctx()),
                preview(input, &config, &ctx()).0
            ),
            (speak(input), speak(input))
        );
    }
}

mod sanitize_punctuation {
    use super::*;

    #[rstest]
    #[case::exclamation_run("wow!!!", "wow!")]
    #[case::ellipsis("...", ".")]
    #[case::after_cyrillic("дякую!!", "дякую!")]
    #[case::underscore_runs("__x__", "_x_")]
    fn collapses_repeated_mark_to_one(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(process(input, &sanitizing(&[]), &ctx()), speak(expected));
    }

    #[rstest]
    #[case::alternating_marks("a!?!?b")]
    #[case::double_space("aa  bb")]
    fn keeps_text_without_repeated_mark(#[case] input: &str) {
        assert_eq!(process(input, &sanitizing(&[]), &ctx()), speak(input));
    }
}

mod entry_points {
    use super::*;

    const ENTRIES: [&str; 5] = ["bad", "bad word", "a!b", "🎉", "badword"];

    const INPUTS: [&str; 17] = [
        "plain text",
        "ba\u{200B}d",
        "x\u{200D}bad",
        "bad\u{A0}word",
        "bad Kappa word",
        ":bad::word:",
        "a!!b",
        "a🎉!🎉!b",
        "ba🎉d",
        "🎉",
        "\u{200B}",
        "gtfo :ba::d: дякую",
        "\u{7}",
        "ba\u{7F}d",
        "[:ba::d:]",
        "[bad a!!b",
        "wow🎉",
    ];

    fn config(
        mode: BlocklistMode,
        treatment: EmoteTreatment,
        strip_emoji: bool,
        sanitize_punctuation: bool,
    ) -> PipelineConfig {
        let mut config = stripping_twitch_emotes(&ENTRIES);
        config.blocklist_mode = mode;
        config.output.emote_treatment = treatment;
        config.output.strip_emoji = strip_emoji;
        config.output.sanitize_punctuation = sanitize_punctuation;
        config
    }

    #[rstest]
    fn preview_reaches_process_verdict(
        #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
        #[values(
            EmoteTreatment::Keep,
            EmoteTreatment::StripTwitch,
            EmoteTreatment::ToWord
        )]
        treatment: EmoteTreatment,
        #[values(false, true)] strip_emoji: bool,
        #[values(false, true)] sanitize_punctuation: bool,
    ) {
        let config = config(mode, treatment, strip_emoji, sanitize_punctuation);
        for input in INPUTS {
            assert_eq!(
                preview(input, &config, &ctx()).0,
                process(input, &config, &ctx()),
                "input {input:?}"
            );
        }
    }

    #[rstest]
    fn language_sample_equals_process_spoken_text(
        #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
        #[values(
            EmoteTreatment::Keep,
            EmoteTreatment::StripTwitch,
            EmoteTreatment::ToWord
        )]
        treatment: EmoteTreatment,
        #[values(false, true)] strip_emoji: bool,
        #[values(false, true)] sanitize_punctuation: bool,
    ) {
        let config = config(mode, treatment, strip_emoji, sanitize_punctuation);
        for input in INPUTS {
            let spoken = match process(input, &config, &ctx()) {
                PipelineResult::Speak(spoken) => Some(spoken),
                PipelineResult::Skip { .. } => None,
            };
            assert_eq!(
                process_speech(input, &config, &ctx())
                    .ok()
                    .map(|processed| processed.language_sample().to_owned()),
                spoken,
                "input {input:?}"
            );
        }
    }
}
