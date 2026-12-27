#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use forge_speak_queue::{
    PipelineConfigHandle, ReplacementSource, build_config, configured_skip_prefix,
    effective_skip_prefix, emote_treatment, repeat_window, store_emote_treatment,
};
use forge_storage::{
    BlocklistMode as StorageBlocklistMode, FilterRule, FilterRuleKind, SkipRegex,
    TtsPipelineSettings, UrlMode as StorageUrlMode,
};
use forge_test_support::log_capture::capture;
use forge_tts_pipeline::{
    BlocklistMode, PipelineConfig, PipelineContext, PipelineResult, ReplacementRule, SkipReason,
    SkipRule, process,
};
use forge_tts_pipeline::{EmoteTokenSet, EmoteTreatment};
use rstest::rstest;
use tracing::Level;

fn ctx() -> PipelineContext<'static> {
    PipelineContext {
        viewer_name: "viewer",
        recent_messages: &[],
        speech_language: None,
    }
}

fn default_settings() -> TtsPipelineSettings {
    TtsPipelineSettings::default()
}

fn build_config_strict(
    rules: &[FilterRule],
    settings: &TtsPipelineSettings,
) -> Result<PipelineConfig, forge_speak_queue::FilterMappingError> {
    build_config(rules, settings).require_valid()
}

fn build_config_lenient(rules: &[FilterRule], settings: &TtsPipelineSettings) -> PipelineConfig {
    build_config(rules, settings).dropping_invalid().0
}

fn literal_rule(name: &str, pattern: &str, replacement: &str, enabled: bool) -> FilterRule {
    FilterRule {
        id: format!("rule-{name}"),
        name: name.to_owned(),
        enabled,
        position: 0,
        kind: FilterRuleKind::Literal {
            pattern: pattern.to_owned(),
            replacement: replacement.to_owned(),
            match_inside_words: false,
        },
    }
}

fn regex_rule(name: &str, pattern: &str, replacement: &str) -> FilterRule {
    FilterRule {
        id: format!("rule-{name}"),
        name: name.to_owned(),
        enabled: true,
        position: 0,
        kind: FilterRuleKind::Regex {
            pattern: pattern.to_owned(),
            replacement: replacement.to_owned(),
        },
    }
}

fn blocklist_rule(name: &str, words: &[&str], mode: StorageBlocklistMode) -> FilterRule {
    FilterRule {
        id: format!("rule-{name}"),
        name: name.to_owned(),
        enabled: true,
        position: 0,
        kind: FilterRuleKind::Blocklist {
            words: words.iter().map(|s| s.to_string()).collect(),
            mode,
        },
    }
}

fn strict(rules: &[FilterRule], settings: &TtsPipelineSettings) -> PipelineConfig {
    build_config_strict(rules, settings).unwrap()
}

fn spoken(text: &str, config: &PipelineConfig) -> PipelineResult {
    process(text, config, &ctx())
}

mod literal_rule {
    use super::*;

    #[rstest]
    #[case::enabled_rewrites_every_match(
        literal_rule("lol", "lol", "(laugh)", true),
        "LOL that was funny lol!",
        "(laugh) that was funny (laugh)!"
    )]
    #[case::empty_pattern_is_noop(
        literal_rule("empty", "", "anything", true),
        "hello world",
        "hello world"
    )]
    #[case::disabled_is_ignored(literal_rule("lol", "lol", "(laugh)", false), "lol", "lol")]
    fn applies_only_when_enabled_with_pattern(
        #[case] rule: FilterRule,
        #[case] text: &str,
        #[case] expected: &str,
    ) {
        let config = strict(&[rule], &default_settings());

        assert_eq!(
            spoken(text, &config),
            PipelineResult::Speak(expected.into())
        );
    }

    #[rstest]
    #[case::inside_words_strict(true, strict, "POXERS X!")]
    #[case::inside_words_lenient(true, build_config_lenient, "POXERS X!")]
    #[case::whole_word_strict(false, strict, "POGGERS X!")]
    #[case::whole_word_lenient(false, build_config_lenient, "POGGERS X!")]
    fn inside_words_flag_picks_substring_or_whole_word_matching(
        #[case] match_inside_words: bool,
        #[case] build: fn(&[FilterRule], &TtsPipelineSettings) -> PipelineConfig,
        #[case] expected: &str,
    ) {
        let rules = [FilterRule {
            kind: FilterRuleKind::Literal {
                pattern: "gg".into(),
                replacement: "X".into(),
                match_inside_words,
            },
            ..literal_rule("gg", "", "", true)
        }];
        let config = build(&rules, &default_settings());

        assert_eq!(
            spoken("POGGERS GG!", &config),
            PipelineResult::Speak(expected.into())
        );
    }
}

#[test]
fn rules_map_in_slice_order() {
    let rules = [
        literal_rule("step1", "hello", "hi", true),
        literal_rule("step2", "hi", "hey", true),
    ];
    let config = strict(&rules, &default_settings());

    let patterns: Vec<&str> = config
        .replacement_rules
        .iter()
        .filter_map(|rule| match rule {
            ReplacementRule::WholeWord { pattern, .. } => Some(pattern.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(patterns, ["hello", "hi"]);
}

mod strict_build {
    use super::*;

    fn bad_regex_rule(name: &str, pattern: &str) -> FilterRule {
        regex_rule(name, pattern, "x")
    }

    #[test]
    fn invalid_regex_error_carries_index_name_pattern() {
        let err = build_config_strict(
            &[bad_regex_rule("bad-rule", "((unclosed")],
            &default_settings(),
        )
        .unwrap_err();

        assert!(
            matches!(
                &err,
                forge_speak_queue::FilterMappingError::InvalidRegex { index: 0, name, pattern, .. }
                    if name == "bad-rule" && pattern == "((unclosed"
            ),
            "{err:?}"
        );
    }

    #[test]
    fn error_display_names_index_rule_pattern() {
        let err = build_config_strict(
            &[bad_regex_rule("my-rule", "[invalid")],
            &default_settings(),
        )
        .unwrap_err();

        let display = err.to_string();

        assert!(
            ["0", "my-rule", "[invalid"]
                .iter()
                .all(|part| display.contains(part)),
            "{display}"
        );
    }

    #[test]
    fn returns_first_invalid_filter_rule_in_rule_order() {
        let rules = rules_with_bad_regexes_at_one_and_three();
        let settings = skip_regex_settings(&["(skip"]);

        let err = build_config_strict(&rules, &settings).unwrap_err();

        assert!(
            matches!(
                &err,
                forge_speak_queue::FilterMappingError::InvalidRegex { index: 1, name, .. }
                    if name == "broken-one"
            ),
            "{err:?}"
        );
    }

    #[test]
    fn returns_first_invalid_skip_regex_when_every_rule_is_valid() {
        let settings = skip_regex_settings(&["^ok$", "(bad", "[worse"]);

        let err = build_config_strict(&[], &settings).unwrap_err();

        assert!(
            matches!(
                &err,
                forge_speak_queue::FilterMappingError::InvalidSkipRegex { index: 1, pattern, .. }
                    if pattern == "(bad"
            ),
            "{err:?}"
        );
    }

    #[test]
    fn accepts_switched_off_invalid_skip_regex() {
        let settings = TtsPipelineSettings {
            skip_custom_regexes: vec![switched_regex("(bad", false)],
            ..default_settings()
        };

        let built = build_config_strict(&[], &settings);

        assert!(built.is_ok(), "{:?}", built.err());
    }

    #[test]
    fn reports_skip_regex_by_stored_index_past_switched_off_rows() {
        let settings = TtsPipelineSettings {
            skip_custom_regexes: vec![
                switched_regex("(off", false),
                switched_regex("^ok$", true),
                switched_regex("^off$", false),
                switched_regex("(bad", true),
            ],
            ..default_settings()
        };

        let err = build_config_strict(&[], &settings).unwrap_err();

        assert!(
            matches!(
                &err,
                forge_speak_queue::FilterMappingError::InvalidSkipRegex { index: 3, pattern, .. }
                    if pattern == "(bad"
            ),
            "{err:?}"
        );
    }
}

mod blocklist_mode {
    use super::*;

    #[rstest]
    #[case::censor(StorageBlocklistMode::Censor, BlocklistMode::Censor)]
    #[case::suppress(StorageBlocklistMode::Suppress, BlocklistMode::SkipMessage)]
    fn maps_to_pipeline_mode(#[case] mode: StorageBlocklistMode, #[case] expected: BlocklistMode) {
        let config = strict(
            &[blocklist_rule("bad-words", &["slur"], mode)],
            &default_settings(),
        );

        assert_eq!(config.blocklist_mode, expected);
    }

    #[test]
    fn collects_words_of_every_rule() {
        let rules = [
            blocklist_rule("bl1", &["word1"], StorageBlocklistMode::Censor),
            blocklist_rule("bl2", &["word2"], StorageBlocklistMode::Suppress),
        ];
        let config = strict(&rules, &default_settings());

        assert_eq!(config.word_blocklist, ["word1", "word2"]);
    }

    #[test]
    fn last_rule_mode_wins() {
        let rules = [
            blocklist_rule("bl1", &["word1"], StorageBlocklistMode::Censor),
            blocklist_rule("bl2", &["word2"], StorageBlocklistMode::Suppress),
        ];
        let config = strict(&rules, &default_settings());

        assert_eq!(config.blocklist_mode, BlocklistMode::SkipMessage);
    }
}

#[rstest]
#[case::switched_off(false, 10, None)]
#[case::switched_on(true, 5, Some(5))]
fn longer_than_maps_to_max_chars_only_while_switched_on(
    #[case] switched_on: bool,
    #[case] max_chars: u32,
    #[case] expected: Option<usize>,
) {
    let settings = TtsPipelineSettings {
        skip_longer_than: switched_on,
        longer_than_max_chars: max_chars,
        ..default_settings()
    };

    assert_eq!(strict(&[], &settings).skip_rules.max_chars, expected);
}

#[test]
fn config_handle_swap_replaces_loaded_config() {
    let capped = |max_chars| TtsPipelineSettings {
        skip_longer_than: true,
        longer_than_max_chars: max_chars,
        ..default_settings()
    };
    let handle = PipelineConfigHandle::new(strict(&[], &capped(5)));

    handle.swap(strict(&[], &capped(500)));

    assert_eq!(handle.load().skip_rules.max_chars, Some(500));
}

mod lenient_sources {
    use super::*;

    fn rules() -> [FilterRule; 6] {
        [
            literal_rule("off", "a", "b", false),
            blocklist_rule("words", &["gtfo"], StorageBlocklistMode::Censor),
            regex_rule("broken", "(unclosed", "x"),
            literal_rule("empty", "", "x", true),
            regex_rule("digits", r"\d+", "#"),
            literal_rule("thanks", "thanks", "дякую", true),
        ]
    }

    fn build(url_mode: StorageUrlMode) -> (PipelineConfig, Vec<ReplacementSource>) {
        let settings = TtsPipelineSettings {
            url_mode,
            ..default_settings()
        };
        build_config(&rules(), &settings).dropping_invalid()
    }

    #[rstest]
    #[case::url_replace(
        StorageUrlMode::Replace,
        vec![
            ReplacementSource::UrlMode,
            ReplacementSource::FilterRule(4),
            ReplacementSource::FilterRule(5),
        ]
    )]
    #[case::url_speak(
        StorageUrlMode::Speak,
        vec![ReplacementSource::FilterRule(4), ReplacementSource::FilterRule(5)]
    )]
    fn name_row_behind_each_live_rule(
        #[case] url_mode: StorageUrlMode,
        #[case] expected: Vec<ReplacementSource>,
    ) {
        let (_config, sources) = build(url_mode);

        assert_eq!(sources, expected);
    }

    #[rstest]
    #[case::url_replace(StorageUrlMode::Replace)]
    #[case::url_speak(StorageUrlMode::Speak)]
    fn pair_one_source_with_each_replacement_rule(#[case] url_mode: StorageUrlMode) {
        let (config, sources) = build(url_mode);

        assert_eq!(config.replacement_rules.len(), sources.len());
    }
}

fn skip_regex_settings(patterns: &[&str]) -> TtsPipelineSettings {
    TtsPipelineSettings {
        skip_custom_regexes: patterns
            .iter()
            .map(|p| forge_storage::SkipRegex::enabled(*p))
            .collect(),
        ..default_settings()
    }
}

fn rules_with_bad_regexes_at_one_and_three() -> [FilterRule; 4] {
    [
        literal_rule("first", "hello", "hi", true),
        regex_rule("broken-one", "((one", "x"),
        literal_rule("third", "world", "earth", true),
        regex_rule("broken-three", "[three", "x"),
    ]
}

fn switched_regex(pattern: &str, enabled: bool) -> SkipRegex {
    SkipRegex {
        pattern: pattern.to_owned(),
        enabled,
    }
}

#[rstest]
#[case::regex("skip me", |on: bool| TtsPipelineSettings {
    skip_custom_regexes: vec![switched_regex("^skip me$", on)],
    ..default_settings()
})]
#[case::prefix("#skip me", |on: bool| TtsPipelineSettings {
    skip_prefix: Some("#".to_owned()),
    skip_prefix_enabled: on,
    ..default_settings()
})]
#[case::bang("!skip me", |on: bool| TtsPipelineSettings {
    skip_starts_with_bang: true,
    skip_prefix_enabled: on,
    ..default_settings()
})]
fn skip_row_filters_only_while_its_switch_is_on(
    #[case] message: &str,
    #[case] settings: fn(bool) -> TtsPipelineSettings,
) {
    let filters = [true, false].map(|on| {
        let config = build_config_lenient(&[], &settings(on));
        matches!(spoken(message, &config), PipelineResult::Skip { .. })
    });

    assert_eq!(filters, [true, false]);
}

#[test]
fn duration_cap_applies_only_while_its_switch_is_on() {
    let caps = [true, false].map(|on| {
        let settings = TtsPipelineSettings {
            output_max_duration_secs: Some(30),
            output_max_duration_enabled: on,
            ..default_settings()
        };
        build_config_lenient(&[], &settings)
            .output
            .max_duration_secs
    });

    assert_eq!(caps, [Some(30), None]);
}

mod lenient_build {
    use super::*;

    #[rstest]
    #[case::filter_rules("hello world", PipelineResult::Speak("hi earth".into()))]
    #[case::skip_regexes(
        "skip me",
        PipelineResult::Skip { reason: SkipReason::MatchedSkipRule(SkipRule::CustomRegex) }
    )]
    fn keeps_valid_entries_around_dropped_regexes(
        #[case] message: &str,
        #[case] expected: PipelineResult,
    ) {
        let rules = rules_with_bad_regexes_at_one_and_three();
        let settings = skip_regex_settings(&["(bad", "^skip me$"]);

        let config = build_config_lenient(&rules, &settings);

        assert_eq!(spoken(message, &config), expected);
    }

    #[test]
    fn warns_once_per_dropped_regex() {
        let rules = rules_with_bad_regexes_at_one_and_three();
        let settings = skip_regex_settings(&["(bad", "^fine$", "[worse"]);
        let reported = warning_patterns_while(|| {
            build_config(&rules, &settings).dropping_invalid();
        });

        assert_eq!(reported, vec!["((one", "[three", "(bad", "[worse"]);
    }
}

fn warning_patterns_while(run: impl FnOnce()) -> Vec<String> {
    let ((), lines) = capture(Level::WARN, run);
    lines
        .iter()
        .filter(|line| line.level == Level::WARN)
        .filter_map(|line| line.field("pattern").map(str::to_owned))
        .collect()
}

mod emote_treatment {
    use super::*;

    #[rstest]
    #[case::keep(false, false, EmoteTreatment::Keep)]
    #[case::strip(false, true, EmoteTreatment::StripTwitch)]
    #[case::to_word(true, false, EmoteTreatment::ToWord)]
    #[case::to_word_over_strip(true, true, EmoteTreatment::ToWord)]
    fn reads_flag_pair(
        #[case] to_word: bool,
        #[case] strip: bool,
        #[case] expected: EmoteTreatment,
    ) {
        let settings = TtsPipelineSettings {
            output_emote_to_word: to_word,
            strip_twitch_emotes: strip,
            ..default_settings()
        };

        assert_eq!(emote_treatment(&settings), expected);
    }

    #[rstest]
    #[case::keep(EmoteTreatment::Keep)]
    #[case::strip(EmoteTreatment::StripTwitch)]
    #[case::to_word(EmoteTreatment::ToWord)]
    fn stored_value_reads_back_from_any_prior_flags(
        #[case] treatment: EmoteTreatment,
        #[values((false, false), (false, true), (true, false), (true, true))] prior: (bool, bool),
    ) {
        let mut settings = TtsPipelineSettings {
            output_emote_to_word: prior.0,
            strip_twitch_emotes: prior.1,
            ..default_settings()
        };

        store_emote_treatment(&mut settings, treatment);

        assert_eq!(emote_treatment(&settings), treatment);
    }
}

mod skip_prefix {
    use super::*;

    #[rstest]
    #[case::nothing_set(None, false, None)]
    #[case::bang_only(None, true, Some("!"))]
    #[case::empty_custom(Some(""), false, None)]
    #[case::empty_custom_falls_back_to_bang(Some(""), true, Some("!"))]
    #[case::custom_only(Some("?"), false, Some("?"))]
    #[case::custom_over_bang(Some("?"), true, Some("?"))]
    fn effective_prefers_non_empty_custom_over_bang(
        #[case] prefix: Option<&str>,
        #[case] bang: bool,
        #[case] expected: Option<&str>,
    ) {
        let settings = TtsPipelineSettings {
            skip_prefix: prefix.map(str::to_owned),
            skip_starts_with_bang: bang,
            ..default_settings()
        };

        assert_eq!(effective_skip_prefix(&settings).as_deref(), expected);
    }

    #[rstest]
    #[case::custom(Some("#"), false, "#")]
    #[case::bang(None, true, "!")]
    #[case::empty_custom_with_bang(Some(""), true, "!")]
    #[case::custom_over_bang(Some("#"), true, "#")]
    fn switched_off_stays_configured_without_effect(
        #[case] prefix: Option<&str>,
        #[case] bang: bool,
        #[case] expected: &str,
    ) {
        let settings = TtsPipelineSettings {
            skip_prefix: prefix.map(str::to_owned),
            skip_starts_with_bang: bang,
            skip_prefix_enabled: false,
            ..default_settings()
        };

        assert_eq!(
            (
                configured_skip_prefix(&settings).as_deref(),
                effective_skip_prefix(&settings),
            ),
            (Some(expected), None)
        );
    }
}

#[rstest]
#[case::zero_raised_to_one(0, 1)]
#[case::one_kept(1, 1)]
#[case::two_kept(2, 2)]
fn repeat_window_is_at_least_one(#[case] stored: u32, #[case] expected: usize) {
    let settings = TtsPipelineSettings {
        repeat_of_recent_window: stored,
        ..default_settings()
    };

    assert_eq!(repeat_window(&settings).get(), expected);
}

const SAMPLED_MESSAGES: [&str; 10] = [
    "hello chat",
    "check https://example.com now",
    "Kappa nice :pog: play",
    "party \u{1F389} time",
    "!command arg",
    "?ask thing",
    "repeat me",
    "this message is definitely long",
    "Kappa",
    "wow!!! ok??",
];

#[rstest]
#[case::defaults(
    |_: &mut TtsPipelineSettings| {},
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::url_replaced_by_link_word(
    |s: &mut TtsPipelineSettings| s.url_mode = StorageUrlMode::Replace,
    [
        Some("hello chat"),
        Some("check link now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::url_suppressed(
    |s: &mut TtsPipelineSettings| s.url_mode = StorageUrlMode::Suppress,
    [
        Some("hello chat"),
        None,
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::twitch_emotes_kept(
    |s: &mut TtsPipelineSettings| s.strip_twitch_emotes = false,
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("Kappa nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        Some("Kappa"),
        Some("wow!!! ok??"),
    ],
)]
#[case::emote_to_word_wins_over_strip(
    |s: &mut TtsPipelineSettings| s.output_emote_to_word = true,
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("Kappa nice pog play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        Some("Kappa"),
        Some("wow!!! ok??"),
    ],
)]
#[case::emote_to_word_alone(
    |s: &mut TtsPipelineSettings| {
    s.output_emote_to_word = true;
    s.strip_twitch_emotes = false;
},
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("Kappa nice pog play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        Some("Kappa"),
        Some("wow!!! ok??"),
    ],
)]
#[case::emoji_stripped(
    |s: &mut TtsPipelineSettings| s.strip_emoji = true,
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party  time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::longer_than(
    |s: &mut TtsPipelineSettings| {
    s.skip_longer_than = true;
    s.longer_than_max_chars = 12;
},
    [
        Some("hello chat"),
        None,
        None,
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        None,
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::bang_commands_skipped(
    |s: &mut TtsPipelineSettings| s.skip_starts_with_bang = true,
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        None,
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::custom_prefix_wins_over_bang(
    |s: &mut TtsPipelineSettings| {
    s.skip_prefix = Some("?".into());
    s.skip_starts_with_bang = true;
},
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        None,
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::empty_prefix_falls_back_to_bang(
    |s: &mut TtsPipelineSettings| {
    s.skip_prefix = Some(String::new());
    s.skip_starts_with_bang = true;
},
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        None,
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::custom_prefix_without_bang(
    |s: &mut TtsPipelineSettings| s.skip_prefix = Some("?".into()),
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        None,
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::repeat_of_recent_skipped(
    |s: &mut TtsPipelineSettings| s.skip_repeat_of_recent = true,
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        None,
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::emote_only_skipped(
    |s: &mut TtsPipelineSettings| s.skip_emote_only = true,
    [
        Some("hello chat"),
        Some("check https://example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::punctuation_sanitized(
    |s: &mut TtsPipelineSettings| s.output_sanitize_punctuation = true,
    [
        Some("hello chat"),
        Some("check https:/example.com now"),
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow! ok?"),
    ],
)]
#[case::url_skip_with_replace_mode(
    |s: &mut TtsPipelineSettings| {
    s.skip_contains_url = true;
    s.url_mode = StorageUrlMode::Replace;
},
    [
        Some("hello chat"),
        None,
        Some("nice :pog: play"),
        Some("party \u{1F389} time"),
        Some("!command arg"),
        Some("?ask thing"),
        Some("repeat me"),
        Some("this message is definitely long"),
        None,
        Some("wow!!! ok??"),
    ],
)]
#[case::name_first_with_link_and_emoji(
    |s: &mut TtsPipelineSettings| {
    s.output_read_display_name_first = true;
    s.url_mode = StorageUrlMode::Replace;
    s.strip_emoji = true;
},
    [
        Some("koval_dev says: hello chat"),
        Some("koval_dev says: check link now"),
        Some("koval_dev says: nice :pog: play"),
        Some("koval_dev says: party  time"),
        Some("koval_dev says: !command arg"),
        Some("koval_dev says: ?ask thing"),
        Some("koval_dev says: repeat me"),
        Some("koval_dev says: this message is definitely long"),
        None,
        Some("koval_dev says: wow!!! ok??"),
    ],
)]
fn spoken_text_of_sampled_messages_matches_pinned_row(
    #[case] mutate: fn(&mut TtsPipelineSettings),
    #[case] expected: [Option<&'static str>; 10],
) {
    let mut settings = default_settings();
    mutate(&mut settings);
    let emotes: EmoteTokenSet = ["Kappa".to_owned()].into_iter().collect();
    let config = strict(&[], &settings).with_message_emotes(&emotes);
    let recent = vec!["repeat me".to_owned()];
    let context = PipelineContext {
        viewer_name: "koval_dev",
        recent_messages: &recent,
        speech_language: None,
    };

    let actual: Vec<Option<String>> = SAMPLED_MESSAGES
        .iter()
        .map(|message| match process(message, &config, &context) {
            PipelineResult::Speak(text) => Some(text),
            PipelineResult::Skip { .. } => None,
        })
        .collect();

    assert_eq!(actual, expected.map(|row| row.map(str::to_owned)).to_vec());
}
