mod common;

use common::neutral_config;
use forge_tts_pipeline::{
    BlocklistMode, CompiledPattern, EmoteTokenSet, EmoteTreatment, PipelineConfig, PipelineContext,
    PipelineResult, ReplacementRule, SkipReason, SkipRule, SkipRulesConfig, process,
};

fn ctx() -> PipelineContext<'static> {
    PipelineContext {
        viewer_name: "viewer",
        recent_messages: &[],
        speech_language: None,
    }
}

fn url_skipped() -> PipelineResult {
    PipelineResult::Skip {
        reason: SkipReason::MatchedSkipRule(SkipRule::ContainsUrl),
    }
}

fn url_skip_rule() -> SkipRulesConfig {
    SkipRulesConfig {
        contains_url: true,
        ..SkipRulesConfig::default()
    }
}

mod replacement_rules {
    use super::*;

    #[test]
    fn later_rule_does_not_see_text_earlier_rule_replaced() {
        let config = PipelineConfig {
            replacement_rules: vec![
                ReplacementRule::Regex {
                    compiled: CompiledPattern::new(r"https?://\S+").unwrap(),
                    replacement: "link".into(),
                },
                ReplacementRule::Regex {
                    compiled: CompiledPattern::new(r"https").unwrap(),
                    replacement: "SHOULD_NOT_APPEAR".into(),
                },
            ],
            ..neutral_config()
        };
        assert_eq!(
            process("visit https://example.com today", &config, &ctx()),
            PipelineResult::Speak("visit link today".into())
        );
    }

    #[test]
    fn later_rule_rewrites_output_of_earlier_rule() {
        let config = PipelineConfig {
            replacement_rules: vec![
                ReplacementRule::WholeWord {
                    pattern: "hello".into(),
                    replacement: "hi".into(),
                },
                ReplacementRule::WholeWord {
                    pattern: "hi".into(),
                    replacement: "hey".into(),
                },
            ],
            ..neutral_config()
        };
        assert_eq!(
            process("hello world", &config, &ctx()),
            PipelineResult::Speak("hey world".into())
        );
    }
}

mod stage_order {
    use super::*;

    #[test]
    fn url_skip_applies_when_output_strips_emotes() {
        let mut config = PipelineConfig {
            skip_rules: url_skip_rule(),
            ..neutral_config()
        };
        config.output.emote_treatment = EmoteTreatment::StripTwitch;
        config.emote_tokens.tokens.insert("LUL".into());
        assert_eq!(
            process("check LUL https://example.com out", &config, &ctx()),
            url_skipped()
        );
    }

    #[test]
    fn max_chars_ignores_length_added_by_replacement() {
        let config = PipelineConfig {
            skip_rules: SkipRulesConfig {
                max_chars: Some(10),
                ..SkipRulesConfig::default()
            },
            replacement_rules: vec![ReplacementRule::Text {
                pattern: "short".into(),
                replacement: "averylongword".into(),
            }],
            ..neutral_config()
        };
        assert_eq!(
            process("short text", &config, &ctx()),
            PipelineResult::Speak("averylongword text".into())
        );
    }

    #[test]
    fn url_skip_wins_over_censoring_blocklist() {
        let config = PipelineConfig {
            skip_rules: url_skip_rule(),
            word_blocklist: vec!["safe".into()],
            blocklist_mode: BlocklistMode::Censor,
            ..neutral_config()
        };
        assert_eq!(
            process("visit https://example.com safe word", &config, &ctx()),
            url_skipped()
        );
    }

    #[test]
    fn skips_as_empty_when_emote_strip_leaves_nothing() {
        let mut config = PipelineConfig {
            emote_tokens: EmoteTokenSet {
                tokens: ["LUL".to_owned(), "Pog".to_owned()].into_iter().collect(),
            },
            ..neutral_config()
        };
        config.output.emote_treatment = EmoteTreatment::StripTwitch;
        assert_eq!(
            process("LUL Pog LUL", &config, &ctx()),
            PipelineResult::Skip {
                reason: SkipReason::EmptyAfterProcessing
            }
        );
    }
}
