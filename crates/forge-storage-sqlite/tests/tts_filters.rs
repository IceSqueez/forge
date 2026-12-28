#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{
    BlocklistMode, FilterRule, FilterRuleKind, LanguageAwareVoice, SkipRegex, TtsFiltersRepo,
    TtsPipelineSettings, UrlMode,
};
use forge_storage_sqlite::SqliteTtsFiltersRepo;
use rstest::rstest;

use crate::common;
use common::Sandboxed;

async fn repo() -> Sandboxed<SqliteTtsFiltersRepo> {
    let pools = common::migrated_pools().await;
    pools.map(SqliteTtsFiltersRepo::new)
}

async fn stored_settings(settings: &TtsPipelineSettings) -> TtsPipelineSettings {
    let r = repo().await;
    r.set_pipeline_settings(settings).await.expect("set");
    r.get_pipeline_settings().await.expect("get")
}

fn literal_rule(id: &str, pos: u32) -> FilterRule {
    FilterRule {
        id: id.to_owned(),
        name: format!("Literal rule {id}"),
        enabled: true,
        position: pos,
        kind: FilterRuleKind::Literal {
            pattern: format!("pat_{id}"),
            replacement: format!("rep_{id}"),
            match_inside_words: false,
        },
    }
}

fn rule(id: &str, enabled: bool, position: u32, kind: FilterRuleKind) -> FilterRule {
    FilterRule {
        id: id.to_owned(),
        name: format!("Rule {id}"),
        enabled,
        position,
        kind,
    }
}

fn blocklist(words: &[&str], mode: BlocklistMode) -> FilterRuleKind {
    FilterRuleKind::Blocklist {
        words: words.iter().map(|word| (*word).to_owned()).collect(),
        mode,
    }
}

fn switchable_rows(on: bool) -> TtsPipelineSettings {
    TtsPipelineSettings {
        skip_prefix: Some("#".to_owned()),
        skip_prefix_enabled: on,
        output_max_duration_secs: Some(30),
        output_max_duration_enabled: on,
        output_language_aware_voice: Some(on).into(),
        skip_custom_regexes: vec![
            SkipRegex {
                pattern: "^second$".to_owned(),
                enabled: on,
            },
            SkipRegex::enabled("^first$"),
        ],
        ..TtsPipelineSettings::default()
    }
}

mod pipeline_settings {
    use super::*;

    #[tokio::test]
    async fn set_keeps_single_row() {
        let pools = common::migrated_pools().await;
        let r = SqliteTtsFiltersRepo::new(pools.clone());
        for url_mode in [UrlMode::Replace, UrlMode::Suppress] {
            let settings = TtsPipelineSettings {
                url_mode,
                ..TtsPipelineSettings::default()
            };
            r.set_pipeline_settings(&settings).await.expect("set");
        }

        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tts_pipeline_settings")
            .fetch_one(pools.writer())
            .await
            .expect("count");
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn round_trips_url_mode() {
        let modes = [UrlMode::Speak, UrlMode::Replace, UrlMode::Suppress];

        let mut stored = Vec::new();
        for url_mode in modes {
            let settings = TtsPipelineSettings {
                url_mode,
                ..TtsPipelineSettings::default()
            };
            stored.push(stored_settings(&settings).await.url_mode);
        }

        assert_eq!(stored, modes);
    }

    #[rstest]
    #[case::censor(BlocklistMode::Censor)]
    #[case::suppress(BlocklistMode::Suppress)]
    #[tokio::test]
    async fn round_trips_blocklist_mode(#[case] blocklist_mode: BlocklistMode) {
        let settings = TtsPipelineSettings {
            blocklist_mode,
            ..TtsPipelineSettings::default()
        };

        assert_eq!(
            stored_settings(&settings).await.blocklist_mode,
            blocklist_mode
        );
    }

    #[rstest]
    #[case::one_second(Some(1))]
    #[case::largest(Some(u32::MAX))]
    #[case::cleared(None)]
    #[tokio::test]
    async fn rewrite_stores_max_duration(#[case] cap: Option<u32>) {
        let r = repo().await;
        let previous = TtsPipelineSettings {
            output_max_duration_secs: Some(30),
            ..TtsPipelineSettings::default()
        };
        r.set_pipeline_settings(&previous)
            .await
            .expect("set previous");
        let settings = TtsPipelineSettings {
            output_max_duration_secs: cap,
            ..TtsPipelineSettings::default()
        };

        r.set_pipeline_settings(&settings).await.expect("set");

        assert_eq!(
            r.get_pipeline_settings()
                .await
                .expect("get")
                .output_max_duration_secs,
            cap
        );
    }

    #[tokio::test]
    async fn round_trips_language_aware_voice() {
        let flags = [
            LanguageAwareVoice::On,
            LanguageAwareVoice::Off,
            LanguageAwareVoice::NotAdded,
        ];

        let mut stored = Vec::new();
        for flag in flags {
            let settings = TtsPipelineSettings {
                output_language_aware_voice: flag,
                ..TtsPipelineSettings::default()
            };
            stored.push(stored_settings(&settings).await.output_language_aware_voice);
        }

        assert_eq!(stored, flags);
    }

    #[rstest]
    #[case::switched_off(false)]
    #[case::switched_on(true)]
    #[tokio::test]
    async fn rewrite_stores_row_switches(#[case] on: bool) {
        let r = repo().await;
        r.set_pipeline_settings(&switchable_rows(!on))
            .await
            .expect("set previous");

        r.set_pipeline_settings(&switchable_rows(on))
            .await
            .expect("set");

        assert_eq!(
            r.get_pipeline_settings().await.expect("get"),
            switchable_rows(on)
        );
    }

    #[rstest]
    #[case::none_set(false, false, false)]
    #[case::twitch_emotes_only(true, false, false)]
    #[case::reward_emotes_only(false, true, false)]
    #[case::emoji_only(false, false, true)]
    #[tokio::test]
    async fn round_trips_strip_flags(
        #[case] strip_twitch_emotes: bool,
        #[case] strip_reward_emotes: bool,
        #[case] strip_emoji: bool,
    ) {
        let settings = TtsPipelineSettings {
            strip_twitch_emotes,
            strip_reward_emotes,
            strip_emoji,
            ..TtsPipelineSettings::default()
        };

        let got = stored_settings(&settings).await;

        assert_eq!(
            (
                got.strip_twitch_emotes,
                got.strip_reward_emotes,
                got.strip_emoji
            ),
            (strip_twitch_emotes, strip_reward_emotes, strip_emoji)
        );
    }
}

mod rules {
    use super::*;

    #[tokio::test]
    async fn list_returns_empty_on_fresh_database() {
        let r = repo().await;

        assert!(r.list_rules().await.expect("list").is_empty());
    }

    #[rstest]
    #[case::literal_inside_words(rule(
        "lit",
        true,
        0,
        FilterRuleKind::Literal {
            pattern: "hello world".to_owned(),
            replacement: "hi".to_owned(),
            match_inside_words: true,
        },
    ))]
    #[case::disabled_regex(rule(
        "rx",
        false,
        1,
        FilterRuleKind::Regex {
            pattern: r"(?i)\b(lol|lmao)\b".to_owned(),
            replacement: "[laugh]".to_owned(),
        },
    ))]
    #[case::blocklist_censor(rule(
        "bl_censor",
        true,
        2,
        blocklist(&["alpha", "beta", "gamma"], BlocklistMode::Censor),
    ))]
    #[case::blocklist_suppress(rule(
        "bl_suppress",
        true,
        3,
        blocklist(&["nope"], BlocklistMode::Suppress),
    ))]
    #[case::blocklist_unicode_empty_words(rule(
        "bl_unicode",
        true,
        0,
        blocklist(&["kappa", "Pog\u{1F600}", ""], BlocklistMode::Censor),
    ))]
    #[case::largest_position(rule(
        "edge_max",
        true,
        u32::MAX,
        FilterRuleKind::Literal {
            pattern: "x".to_owned(),
            replacement: "y".to_owned(),
            match_inside_words: false,
        },
    ))]
    #[tokio::test]
    async fn replace_round_trips_rule(#[case] stored: FilterRule) {
        let r = repo().await;

        r.replace_rules(std::slice::from_ref(&stored))
            .await
            .expect("replace");

        assert_eq!(r.list_rules().await.expect("list"), [stored]);
    }

    #[tokio::test]
    async fn replace_rolls_back_on_conflict() {
        let r = repo().await;
        r.replace_rules(&[literal_rule("stable", 0)])
            .await
            .expect("seed");

        let duplicate_ids = [literal_rule("dup", 0), literal_rule("dup", 1)];
        assert!(r.replace_rules(&duplicate_ids).await.is_err());

        assert_eq!(
            r.list_rules().await.expect("list after conflict"),
            [literal_rule("stable", 0)]
        );
    }

    #[tokio::test]
    async fn legacy_literal_without_inside_words_flag_matches_whole_words() {
        let pools = common::migrated_pools().await;
        sqlx::query(
            "INSERT INTO tts_filter_rules (id, name, enabled, position, kind, params)
             VALUES ('legacy', 'GG', 1, 0, 'literal', '{\"pattern\":\"gg\",\"replacement\":\"good game\"}')",
        )
        .execute(pools.writer())
        .await
        .expect("insert legacy row");

        let got = SqliteTtsFiltersRepo::new(pools.clone())
            .list_rules()
            .await
            .expect("list");

        assert!(
            matches!(
                got.as_slice(),
                [FilterRule {
                    kind: FilterRuleKind::Literal {
                        match_inside_words: false,
                        ..
                    },
                    ..
                }]
            ),
            "{got:?}"
        );
    }
}
