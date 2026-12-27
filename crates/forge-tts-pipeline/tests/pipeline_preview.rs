#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod common;

use common::{neutral_config, neutral_output};
use forge_tts_pipeline::{
    AppliedReplacement, BlocklistMode, EmoteTokenSet, EmoteTreatment, OutputConfig, PipelineConfig,
    PipelineContext, ReplacementOrigin, ReplacementRule, SkipRulesConfig, StageAction, StageName,
    StageOutcome, preview, process,
};
use rstest::rstest;

fn ctx() -> PipelineContext<'static> {
    PipelineContext {
        viewer_name: "koval_dev",
        recent_messages: &[],
        speech_language: None,
    }
}

fn text_rule(pattern: &str, replacement: &str) -> ReplacementRule {
    ReplacementRule::Text {
        pattern: pattern.into(),
        replacement: replacement.into(),
    }
}

fn whole_word_rule(pattern: &str, replacement: &str) -> ReplacementRule {
    ReplacementRule::WholeWord {
        pattern: pattern.into(),
        replacement: replacement.into(),
    }
}

fn url_rule() -> ReplacementRule {
    ReplacementRule::Regex {
        compiled: forge_tts_pipeline::CompiledPattern::new(r"https?://\S+").unwrap(),
        replacement: "link".into(),
    }
}

fn stage(outcomes: &[StageOutcome], name: StageName) -> &StageOutcome {
    outcomes
        .iter()
        .find(|outcome| outcome.stage == name)
        .unwrap()
}

fn marked_slices(outcome: &StageOutcome) -> Vec<(&str, ReplacementOrigin)> {
    outcome
        .replacements
        .iter()
        .map(|mark| (&outcome.output[mark.output_range.clone()], mark.origin))
        .collect()
}

fn filter_config() -> PipelineConfig {
    PipelineConfig {
        word_blocklist: vec!["ass".into(), "gtfo".into()],
        blocklist_mode: BlocklistMode::Censor,
        replacement_rules: vec![url_rule(), text_rule("thanks", "дякую")],
        ..neutral_config()
    }
}

fn url_skipping() -> PipelineConfig {
    PipelineConfig {
        skip_rules: SkipRulesConfig {
            contains_url: true,
            ..SkipRulesConfig::default()
        },
        ..neutral_config()
    }
}

fn every_output_transform_config() -> PipelineConfig {
    let mut config = PipelineConfig {
        replacement_rules: vec![
            text_rule("love", ":heart:"),
            text_rule("party", "🎉party"),
            text_rule("yay", "yay!!"),
            text_rule("smile", "😀"),
            text_rule("thanks", "дякую"),
        ],
        output: OutputConfig {
            read_display_name_first: true,
            emote_treatment: EmoteTreatment::ToWord,
            sanitize_punctuation: true,
            ..neutral_output()
        },
        ..neutral_config()
    };
    config.output.strip_emoji = true;
    config
}

const EVERY_OUTPUT_TRANSFORM_INPUT: &str = "hi :wave: 🎉 love party yay smile thanks!!!";

mod stages {
    use super::*;

    #[rstest]
    #[case::neutral(neutral_config())]
    #[case::url_skip(url_skipping())]
    #[case::blocklist_skip(PipelineConfig {
        word_blocklist: vec!["bad".into()],
        blocklist_mode: BlocklistMode::SkipMessage,
        ..neutral_config()
    })]
    #[case::length_skip(PipelineConfig {
        skip_rules: SkipRulesConfig { max_chars: Some(2), ..SkipRulesConfig::default() },
        ..neutral_config()
    })]
    fn come_in_pipeline_order(#[case] config: PipelineConfig) {
        let (_, outcomes) = preview("test message with content", &config, &ctx());
        let names: Vec<StageName> = outcomes.iter().map(|outcome| outcome.stage).collect();
        assert_eq!(
            names,
            vec![
                StageName::SkipRules,
                StageName::WordBlocklist,
                StageName::TextReplacements,
                StageName::Output,
            ]
        );
    }

    #[rstest]
    #[case::blocklist_into_replacements(StageName::WordBlocklist, StageName::TextReplacements)]
    #[case::replacements_into_output(StageName::TextReplacements, StageName::Output)]
    fn stage_output_feeds_next_stage_input(#[case] from: StageName, #[case] into: StageName) {
        let config = PipelineConfig {
            word_blocklist: vec!["bad".into()],
            blocklist_mode: BlocklistMode::Censor,
            replacement_rules: vec![text_rule("world", "forge")],
            ..neutral_config()
        };
        let (_, outcomes) = preview("hello bad world", &config, &ctx());
        assert_eq!(stage(&outcomes, from).output, stage(&outcomes, into).input);
    }

    #[test]
    fn output_stage_transforms_when_emote_token_stripped() {
        let mut config = PipelineConfig {
            emote_tokens: EmoteTokenSet {
                tokens: ["Pog".to_owned()].into_iter().collect(),
            },
            ..neutral_config()
        };
        config.output.emote_treatment = EmoteTreatment::StripTwitch;
        let (_, outcomes) = preview("hello Pog world", &config, &ctx());
        let output = stage(&outcomes, StageName::Output);
        assert_eq!(
            (
                &output.action,
                output.input.as_str(),
                output.output.as_str()
            ),
            (&StageAction::Transformed, "hello Pog world", "hello world")
        );
    }

    #[test]
    fn skip_rule_hit_marks_every_stage_skipped() {
        let (_, outcomes) = preview("visit https://evil.com now", &url_skipping(), &ctx());
        assert!(
            outcomes
                .iter()
                .all(|outcome| matches!(outcome.action, StageAction::Skipped { .. })),
            "{outcomes:?}"
        );
    }

    #[test]
    fn untouched_stages_are_marked_passthrough() {
        let (_, outcomes) = preview("clean message", &neutral_config(), &ctx());
        assert!(
            outcomes
                .iter()
                .all(|outcome| outcome.action == StageAction::PassedThrough),
            "{outcomes:?}"
        );
    }

    #[test]
    fn censor_mode_marks_blocklist_stage_transformed() {
        let config = PipelineConfig {
            word_blocklist: vec!["bad".into()],
            blocklist_mode: BlocklistMode::Censor,
            ..neutral_config()
        };
        let (_, outcomes) = preview("this is bad content", &config, &ctx());
        assert_eq!(
            stage(&outcomes, StageName::WordBlocklist).action,
            StageAction::Transformed
        );
    }

    #[test]
    fn display_name_prefix_marks_output_stage_transformed() {
        let config = PipelineConfig {
            output: OutputConfig {
                read_display_name_first: true,
                ..neutral_output()
            },
            ..neutral_config()
        };
        let (_, outcomes) = preview("hello world", &config, &ctx());
        assert_eq!(
            stage(&outcomes, StageName::Output).action,
            StageAction::Transformed
        );
    }
}

mod verdict {
    use super::*;

    fn output_transforms() -> PipelineConfig {
        let mut config = filter_config();
        config.emote_tokens = EmoteTokenSet {
            tokens: ["Kappa".to_owned()].into_iter().collect(),
        };
        config.output = OutputConfig {
            read_display_name_first: true,
            sanitize_punctuation: true,
            ..neutral_output()
        };
        config
    }

    #[rstest]
    fn matches_process(
        #[values(
            filter_config(),
            output_transforms(),
            PipelineConfig { blocklist_mode: BlocklistMode::SkipMessage, ..filter_config() },
            PipelineConfig { skip_rules: url_skipping().skip_rules, ..filter_config() },
            every_output_transform_config(),
            PipelineConfig {
                replacement_rules: vec![url_rule(), whole_word_rule("gg", "дякую")],
                ..neutral_config()
            }
        )]
        config: PipelineConfig,
        #[values(
            EVERY_OUTPUT_TRANSFORM_INPUT,
            "hey POGGERS GG gg! lol https://x.y/z",
            "GG GTFO!!! check https://x.y/z thanks",
            "Kappa 😀 thanks!!",
            "Kappa",
            "classic assist",
            ""
        )]
        input: &str,
    ) {
        assert_eq!(
            preview(input, &config, &ctx()).0,
            process(input, &config, &ctx())
        );
    }
}

mod marks {
    use super::*;

    #[rstest]
    fn slice_their_own_replacement_from_stage_output(
        #[values(
            StageName::WordBlocklist,
            StageName::TextReplacements,
            StageName::Output
        )]
        name: StageName,
    ) {
        let (_, outcomes) = preview(
            "GG GTFO!!! check https://x.y/z thanks",
            &filter_config(),
            &ctx(),
        );
        let outcome = stage(&outcomes, name);
        let sliced: Vec<&str> = outcome
            .replacements
            .iter()
            .map(|mark| &outcome.output[mark.output_range.clone()])
            .collect();
        let replacements: Vec<&str> = outcome
            .replacements
            .iter()
            .map(|mark| mark.replacement.as_str())
            .collect();
        assert_eq!(sliced, replacements);
    }

    #[test]
    fn output_stage_names_origin_of_every_mark() {
        let (_, outcomes) = preview(
            "GG GTFO!!! check https://x.y/z thanks",
            &filter_config(),
            &ctx(),
        );
        assert_eq!(
            marked_slices(stage(&outcomes, StageName::Output)),
            vec![
                ("[beep]", ReplacementOrigin::BlockedWordIndex(1)),
                ("link", ReplacementOrigin::ReplacementRuleIndex(0)),
                ("дякую", ReplacementOrigin::ReplacementRuleIndex(1)),
            ]
        );
    }

    #[rstest]
    #[case::case_differs_from_entry(vec!["ass", "gtfo"], "GTFO!!!", AppliedReplacement {
        output_range: 0..6,
        original: "GTFO".into(),
        replacement: "[beep]".into(),
        origin: ReplacementOrigin::BlockedWordIndex(1),
    })]
    #[case::longest_entry_wins(vec!["go", "go-away"], "Go-Away", AppliedReplacement {
        output_range: 0..6,
        original: "Go-Away".into(),
        replacement: "[beep]".into(),
        origin: ReplacementOrigin::BlockedWordIndex(1),
    })]
    #[case::entry_carries_own_punctuation(vec!["a$$!", "gtfo"], "(a$$!)", AppliedReplacement {
        output_range: 1..7,
        original: "a$$!".into(),
        replacement: "[beep]".into(),
        origin: ReplacementOrigin::BlockedWordIndex(0),
    })]
    fn blocklist_mark_records_entry_with_text_as_written(
        #[case] words: Vec<&str>,
        #[case] input: &str,
        #[case] expected: AppliedReplacement,
    ) {
        let config = PipelineConfig {
            word_blocklist: words.into_iter().map(str::to_owned).collect(),
            blocklist_mode: BlocklistMode::Censor,
            ..neutral_config()
        };
        let (_, outcomes) = preview(input, &config, &ctx());
        assert_eq!(
            stage(&outcomes, StageName::WordBlocklist).replacements,
            vec![expected]
        );
    }

    #[rstest]
    #[case::rewrite_inside_earlier_mark_drops_it(
        vec![text_rule("a", "bcd"), text_rule("c", "X")],
        "a",
        vec![("X", ReplacementOrigin::ReplacementRuleIndex(1))]
    )]
    #[case::rewrite_before_earlier_mark_shifts_it(
        vec![text_rule("aa", "b"), text_rule("x", "yyy")],
        "x aa",
        vec![
            ("yyy", ReplacementOrigin::ReplacementRuleIndex(1)),
            ("b", ReplacementOrigin::ReplacementRuleIndex(0)),
        ]
    )]
    fn later_rule_updates_marks_it_touches(
        #[case] replacement_rules: Vec<ReplacementRule>,
        #[case] input: &str,
        #[case] expected: Vec<(&str, ReplacementOrigin)>,
    ) {
        let config = PipelineConfig {
            replacement_rules,
            ..neutral_config()
        };
        let (_, outcomes) = preview(input, &config, &ctx());
        assert_eq!(
            marked_slices(stage(&outcomes, StageName::TextReplacements)),
            expected
        );
    }

    #[rstest]
    #[case::display_name_prefix(
        OutputConfig { read_display_name_first: true, ..neutral_output() },
        vec![],
        "ok thanks"
    )]
    #[case::emoji_before_mark(
        OutputConfig { strip_emoji: true, ..neutral_output() },
        vec![],
        "😀😀 thanks"
    )]
    #[case::emote_token_before_mark(
        OutputConfig { emote_treatment: EmoteTreatment::StripTwitch, ..neutral_output() },
        vec!["Kappa"],
        "hi Kappa thanks"
    )]
    #[case::doubled_punctuation_collapses_before_mark(
        OutputConfig { read_display_name_first: true, sanitize_punctuation: true, ..neutral_output() },
        vec![],
        "wow!!! thanks"
    )]
    fn output_stage_mark_follows_text_through_transforms(
        #[case] output: OutputConfig,
        #[case] tokens: Vec<&str>,
        #[case] input: &str,
    ) {
        let mut config = filter_config();
        config.output = output;
        config.emote_tokens = EmoteTokenSet {
            tokens: tokens.into_iter().map(str::to_owned).collect(),
        };
        let (_, outcomes) = preview(input, &config, &ctx());
        let marked: Vec<&str> = marked_slices(stage(&outcomes, StageName::Output))
            .into_iter()
            .map(|(slice, _)| slice)
            .collect();
        assert_eq!(marked, vec!["дякую"]);
    }

    #[test]
    fn mark_whose_text_output_stage_removes_entirely_is_dropped() {
        let mut config = PipelineConfig {
            replacement_rules: vec![text_rule("smile", "😀")],
            ..neutral_config()
        };
        config.output.strip_emoji = true;
        let (_, outcomes) = preview("smile please", &config, &ctx());
        assert_eq!(stage(&outcomes, StageName::Output).replacements, vec![]);
    }

    #[test]
    fn output_mark_keeps_first_letter_when_stripped_emote_starts_with_it() {
        let mut config = filter_config();
        config.output.emote_treatment = EmoteTreatment::StripTwitch;
        config.emote_tokens = EmoteTokenSet {
            tokens: ["lol".to_owned()].into_iter().collect(),
        };
        let (_, outcomes) = preview("hi lol https://x.y/z", &config, &ctx());
        assert_eq!(
            marked_slices(stage(&outcomes, StageName::Output)),
            vec![("link", ReplacementOrigin::ReplacementRuleIndex(0))]
        );
    }

    #[test]
    fn every_output_transform_together_speaks_surviving_text() {
        let (_, outcomes) = preview(
            EVERY_OUTPUT_TRANSFORM_INPUT,
            &every_output_transform_config(),
            &ctx(),
        );
        assert_eq!(
            stage(&outcomes, StageName::Output).output,
            "koval_dev says: hi wave  heart party yay!  дякую!"
        );
    }

    #[test]
    fn every_output_transform_together_shrinks_marks_to_surviving_text() {
        let (_, outcomes) = preview(
            EVERY_OUTPUT_TRANSFORM_INPUT,
            &every_output_transform_config(),
            &ctx(),
        );
        assert_eq!(
            marked_slices(stage(&outcomes, StageName::Output)),
            vec![
                ("heart", ReplacementOrigin::ReplacementRuleIndex(0)),
                ("party", ReplacementOrigin::ReplacementRuleIndex(1)),
                ("yay!", ReplacementOrigin::ReplacementRuleIndex(2)),
                ("дякую", ReplacementOrigin::ReplacementRuleIndex(4)),
            ]
        );
    }

    #[test]
    fn whole_word_marks_land_only_on_standalone_hits() {
        let config = PipelineConfig {
            replacement_rules: vec![url_rule(), whole_word_rule("gg", "дякую")],
            ..neutral_config()
        };
        let (_, outcomes) = preview("hey POGGERS GG gg! lol https://x.y/z", &config, &ctx());
        assert_eq!(
            marked_slices(stage(&outcomes, StageName::Output)),
            vec![
                ("дякую", ReplacementOrigin::ReplacementRuleIndex(1)),
                ("дякую", ReplacementOrigin::ReplacementRuleIndex(1)),
                ("link", ReplacementOrigin::ReplacementRuleIndex(0)),
            ]
        );
    }
}
