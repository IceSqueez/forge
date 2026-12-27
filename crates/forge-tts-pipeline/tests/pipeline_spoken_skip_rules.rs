#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod common;

use rstest::rstest;

use common::neutral_config;
use forge_tts_pipeline::{
    EmoteTokenSet, EmoteTreatment, PipelineConfig, PipelineContext, PipelineResult, SkipReason,
    SkipRule, SkipRulesConfig, process,
};

fn ctx() -> PipelineContext<'static> {
    PipelineContext {
        viewer_name: "viewer",
        recent_messages: &[],
        speech_language: None,
    }
}

fn with_rules(skip_rules: SkipRulesConfig) -> PipelineConfig {
    PipelineConfig {
        skip_rules,
        ..neutral_config()
    }
}

fn stripping_kappa(skip_rules: SkipRulesConfig) -> PipelineConfig {
    let mut config = with_rules(skip_rules);
    config.output.emote_treatment = EmoteTreatment::StripTwitch;
    config.emote_tokens = EmoteTokenSet {
        tokens: ["Kappa".to_owned()].into_iter().collect(),
    };
    config
}

fn sanitizing(skip_rules: SkipRulesConfig) -> PipelineConfig {
    let mut config = with_rules(skip_rules);
    config.output.sanitize_punctuation = true;
    config
}

fn colon_emotes_to_words(skip_rules: SkipRulesConfig) -> PipelineConfig {
    let mut config = with_rules(skip_rules);
    config.output.emote_treatment = EmoteTreatment::ToWord;
    config
}

fn stripping_emoji(skip_rules: SkipRulesConfig) -> PipelineConfig {
    let mut config = with_rules(skip_rules);
    config.output.strip_emoji = true;
    config
}

fn skipped_by(rule: SkipRule) -> PipelineResult {
    PipelineResult::Skip {
        reason: SkipReason::MatchedSkipRule(rule),
    }
}

fn speak(text: &str) -> PipelineResult {
    PipelineResult::Speak(text.to_owned())
}

fn url_rule() -> SkipRulesConfig {
    SkipRulesConfig {
        contains_url: true,
        ..SkipRulesConfig::default()
    }
}

fn prefix_rule() -> SkipRulesConfig {
    SkipRulesConfig {
        skip_prefix: Some("!".into()),
        ..SkipRulesConfig::default()
    }
}

fn emote_only_rule() -> SkipRulesConfig {
    SkipRulesConfig {
        emote_only: true,
        ..SkipRulesConfig::default()
    }
}

fn non_latin_rule() -> SkipRulesConfig {
    SkipRulesConfig {
        mostly_non_latin: true,
        ..SkipRulesConfig::default()
    }
}

fn regex_rule(pattern: &str) -> SkipRulesConfig {
    SkipRulesConfig {
        custom_regexes: vec![forge_tts_pipeline::CompiledPattern::new(pattern).unwrap()],
        ..SkipRulesConfig::default()
    }
}

fn max_chars_rule(limit: usize) -> SkipRulesConfig {
    SkipRulesConfig {
        max_chars: Some(limit),
        ..SkipRulesConfig::default()
    }
}

fn repeat_rule() -> SkipRulesConfig {
    SkipRulesConfig {
        repeat_of_recent: true,
        ..SkipRulesConfig::default()
    }
}

fn emote_only_knowing_lul() -> PipelineConfig {
    let mut config = with_rules(emote_only_rule());
    config.emote_tokens = EmoteTokenSet {
        tokens: ["LUL".to_owned()].into_iter().collect(),
    };
    config
}

fn context_recalling(recent: &[String]) -> PipelineContext<'_> {
    PipelineContext {
        recent_messages: recent,
        ..ctx()
    }
}

mod message_forms {
    use super::*;

    #[rstest]
    #[case::raw_url(with_rules(url_rule()), "see https://a.example", SkipRule::ContainsUrl)]
    #[case::url_split_by_soft_hyphen(
        with_rules(url_rule()),
        "see htt\u{AD}ps://a.example",
        SkipRule::ContainsUrl
    )]
    #[case::url_kept_by_spoken_form_once_punctuation_collapses(
        sanitizing(url_rule()),
        "see htt\u{AD}ps://a.example",
        SkipRule::ContainsUrl
    )]
    #[case::url_split_by_zero_width_space(
        with_rules(url_rule()),
        "see https:/\u{200B}/a.example",
        SkipRule::ContainsUrl
    )]
    #[case::url_completed_by_colon_emote(
        colon_emotes_to_words(url_rule()),
        "see :https:://a.example",
        SkipRule::ContainsUrl
    )]
    #[case::raw_prefix(with_rules(prefix_rule()), "!cmd", SkipRule::StartsWithPrefix)]
    #[case::prefix_behind_invisible_char(
        with_rules(prefix_rule()),
        "\u{200B}!cmd",
        SkipRule::StartsWithPrefix
    )]
    #[case::prefix_behind_leading_whitespace(
        with_rules(prefix_rule()),
        "\u{A0} !cmd",
        SkipRule::StartsWithPrefix
    )]
    #[case::prefix_behind_stripped_emoji(
        stripping_emoji(prefix_rule()),
        "🎉!cmd",
        SkipRule::StartsWithPrefix
    )]
    #[case::prefix_behind_stripped_emote(
        stripping_kappa(prefix_rule()),
        "Kappa !cmd",
        SkipRule::StartsWithPrefix
    )]
    #[case::raw_emotes(emote_only_knowing_lul(), "LUL :wave:", SkipRule::EmoteOnly)]
    #[case::emote_behind_invisible_char(
        emote_only_knowing_lul(),
        "LUL\u{200B} LUL",
        SkipRule::EmoteOnly
    )]
    #[case::emote_completed_by_collapsed_punctuation(
        sanitizing(emote_only_rule()),
        ":wave::",
        SkipRule::EmoteOnly
    )]
    #[case::non_latin_once_emotes_are_stripped(
        stripping_kappa(non_latin_rule()),
        "Kappa Kappa Привіт",
        SkipRule::MostlyNonLatin
    )]
    #[case::double_whitespace_only_in_raw_form(
        with_rules(regex_rule(r"\s{2,}")),
        "a  b",
        SkipRule::CustomRegex
    )]
    #[case::regex_anchored_past_invisible_char(
        with_rules(regex_rule("^secret$")),
        "sec\u{200D}ret",
        SkipRule::CustomRegex
    )]
    #[case::regex_matching_after_collapsed_punctuation(
        sanitizing(regex_rule("^a!b$")),
        "a!!b",
        SkipRule::CustomRegex
    )]
    fn skip_rule_matches_raw_spoken_or_transformed_form(
        #[case] config: PipelineConfig,
        #[case] input: &str,
        #[case] rule: SkipRule,
    ) {
        assert_eq!(process(input, &config, &ctx()), skipped_by(rule));
    }

    #[rstest]
    #[case::scheme_word_without_url(with_rules(url_rule()), "https is a protocol")]
    #[case::prefix_inside_message(with_rules(prefix_rule()), "wow !cmd")]
    #[case::spoken_emoji_before_prefix(with_rules(prefix_rule()), "🎉!cmd")]
    #[case::regex_matching_no_form(with_rules(regex_rule("^secret$")), "secret word")]
    fn speaks_when_no_form_matches(#[case] config: PipelineConfig, #[case] input: &str) {
        assert_eq!(process(input, &config, &ctx()), speak(input));
    }
}

mod mostly_non_latin {
    use super::*;

    #[rstest]
    #[case::one_more_cyrillic_letter("aяя")]
    #[case::digits_do_not_count_as_latin("12345 я")]
    #[case::real_hangul("안녕하세요 ok")]
    fn skips_when_strict_majority_of_letters_is_outside_latin(#[case] input: &str) {
        assert_eq!(
            process(input, &with_rules(non_latin_rule()), &ctx()),
            skipped_by(SkipRule::MostlyNonLatin)
        );
    }

    #[rstest]
    #[case::tie("aя")]
    #[case::one_more_latin_letter("aaя")]
    #[case::latin_supplement_letters("é ž я")]
    #[case::latin_extended_additional("ắ ầ я")]
    #[case::no_letters("12345 \u{1F389}")]
    #[case::hangul_filler("ok\u{3164}\u{3164}\u{3164}\u{3164}")]
    #[case::halfwidth_hangul_filler("ok\u{FFA0}\u{FFA0}\u{FFA0}\u{FFA0}")]
    #[case::hangul_choseong_filler("ok\u{115F}\u{115F}\u{115F}\u{115F}")]
    #[case::hangul_jungseong_filler("ok\u{1160}\u{1160}\u{1160}\u{1160}")]
    fn speaks_without_strict_majority_outside_latin(#[case] input: &str) {
        assert_eq!(
            process(input, &with_rules(non_latin_rule()), &ctx()),
            speak(input)
        );
    }
}

mod max_chars {
    use super::*;

    fn capped(limit: usize, strip_emoji: bool) -> PipelineConfig {
        let mut config = with_rules(max_chars_rule(limit));
        config.output.strip_emoji = strip_emoji;
        config
    }

    #[rstest]
    #[case::one_over_cap(5, false, "123456")]
    #[case::cap_one_below_length(4, false, "12345")]
    #[case::one_over_cap_beside_invisible_char(5, false, "123\u{200B}456")]
    #[case::one_over_cap_with_inner_spaces(5, false, "1   3456")]
    #[case::cyrillic_one_over_cap(5, false, "привіт")]
    #[case::spoken_emoji_counts(5, false, "🎉12345")]
    fn skips_when_spoken_length_exceeds_cap(
        #[case] limit: usize,
        #[case] strip_emoji: bool,
        #[case] input: &str,
    ) {
        assert_eq!(
            process(input, &capped(limit, strip_emoji), &ctx()),
            skipped_by(SkipRule::ExceedsMaxLength)
        );
    }

    #[rstest]
    #[case::at_cap(5, false, "12345")]
    #[case::invisible_char_not_counted(5, false, "123\u{200B}45")]
    #[case::invisible_edges_not_counted(5, false, "\u{FEFF}12345\u{200D}")]
    #[case::surrounding_spaces_not_counted(5, false, "  12345  ")]
    #[case::inner_space_run_counts_once(5, false, "1   345")]
    #[case::cyrillic_at_cap(6, false, "привіт")]
    #[case::stripped_emoji_not_counted(5, true, "🎉12345")]
    fn passes_when_spoken_length_fits_cap(
        #[case] limit: usize,
        #[case] strip_emoji: bool,
        #[case] input: &str,
    ) {
        assert_ne!(
            process(input, &capped(limit, strip_emoji), &ctx()),
            skipped_by(SkipRule::ExceedsMaxLength)
        );
    }
}

mod repeat_of_recent {
    use super::*;

    #[rstest]
    #[case::zero_width_space_inside_word(
        with_rules(repeat_rule()),
        "hello world",
        "hel\u{200B}lo world"
    )]
    #[case::invisible_char_in_remembered_message(
        with_rules(repeat_rule()),
        "hel\u{200D}lo world",
        "hello world"
    )]
    #[case::other_whitespace_between_same_words(
        with_rules(repeat_rule()),
        "hello world",
        "\u{FEFF}hello\u{A0}\u{A0}world"
    )]
    #[case::surrounding_spaces(with_rules(repeat_rule()), "hello chat", "  hello chat  ")]
    #[case::stripped_emote(stripping_kappa(repeat_rule()), "hello world", "Kappa hello world")]
    #[case::collapsed_punctuation(sanitizing(repeat_rule()), "hello world!", "hello world!!")]
    #[case::stripped_emoji(stripping_emoji(repeat_rule()), "hello", "hel🎉lo")]
    fn skips_when_spoken_form_repeats_recent_message(
        #[case] config: PipelineConfig,
        #[case] recent: &str,
        #[case] input: &str,
    ) {
        let recent = [recent.to_owned()];
        assert_eq!(
            process(input, &config, &context_recalling(&recent)),
            skipped_by(SkipRule::RepeatsRecentMessage)
        );
    }

    #[rstest]
    #[case::emoji_still_spoken("hello", "hel🎉lo")]
    #[case::case_differs("hello world", "HELLO WORLD")]
    #[case::different_text("hello world", "hello worlds")]
    fn speaks_when_spoken_form_differs(#[case] recent: &str, #[case] input: &str) {
        let recent = [recent.to_owned()];
        assert_eq!(
            process(
                input,
                &with_rules(repeat_rule()),
                &context_recalling(&recent)
            ),
            speak(input)
        );
    }

    #[rstest]
    #[case::both_invisible(with_rules(repeat_rule()), "\u{200D}", "\u{200B}")]
    #[case::both_whitespace(with_rules(repeat_rule()), "   ", "  ")]
    #[case::both_stripped_emoji(stripping_emoji(repeat_rule()), "🎉", "🎊")]
    #[case::invisible_against_stripped_emote(stripping_kappa(repeat_rule()), "\u{200B}", "Kappa")]
    fn message_with_nothing_to_speak_is_never_repeat(
        #[case] config: PipelineConfig,
        #[case] recent: &str,
        #[case] input: &str,
    ) {
        let recent = [recent.to_owned()];
        assert_ne!(
            process(input, &config, &context_recalling(&recent)),
            skipped_by(SkipRule::RepeatsRecentMessage)
        );
    }
}
