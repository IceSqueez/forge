#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
use crate::common;
use crate::common::{
    ALERT_KIND, BLANK_KIND, CARD_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, LATEST_KIND, TICKER_KIND,
    text, with_kind,
};

use std::collections::BTreeSet;
use std::time::Duration;

use forge_overlay::config::DURATION;
use forge_overlay::motion::{
    DEFAULT_ENTRANCE_MS, DEFAULT_EXIT_MS, ENTRANCE, ENTRANCE_MS, ENTRANCE_OPTIONS, EXIT, EXIT_MS,
    EXIT_OPTIONS, INTENSITY, INTENSITY_OPTIONS, MOTION_MS_MAX, MOTION_MS_MIN, NO_MOTION,
    TEXT_EFFECT, TEXT_EFFECT_OPTIONS, TEXT_STAGGER_MS_MAX, TEXT_STAGGER_MS_MIN,
};
use forge_overlay::{
    MOTION_SOURCE, OverlayConfig, OverlayKindDescriptor, effective_overlay_config, exit_tail,
    show_timing,
};
use forge_registry::FormField;
use forge_types::Variant;
use rstest::rstest;

fn int_of(config: &OverlayConfig, key: &str) -> Option<i64> {
    config.get(key).and_then(Variant::as_int)
}

fn offered_keys(descriptor: &dyn OverlayKindDescriptor) -> BTreeSet<&'static str> {
    descriptor
        .config_fields()
        .iter()
        .flat_map(|sectioned| match &sectioned.field {
            FormField::Optional { key, inner, .. } => vec![*key, inner.key()],
            field => vec![field.key()],
        })
        .collect()
}

fn tail_of(kind_id: &str, stored: &OverlayConfig) -> Duration {
    with_kind(kind_id, |descriptor| exit_tail(descriptor, stored))
}

fn exit_config(exit: &str, exit_ms: Option<Variant>) -> OverlayConfig {
    let mut config = OverlayConfig::from([(EXIT.to_owned(), text(exit))]);
    if let Some(ms) = exit_ms {
        config.insert(EXIT_MS.to_owned(), ms);
    }
    config
}

fn options(list: &[&str]) -> BTreeSet<String> {
    list.iter()
        .filter(|option| **option != NO_MOTION)
        .map(|option| (*option).to_owned())
        .collect()
}

fn engine_table(name: &str) -> &'static str {
    common::js_block(MOTION_SOURCE, &format!("var {name} = {{"))
}

fn engine_table_keys(name: &str) -> BTreeSet<String> {
    common::js_object_keys(MOTION_SOURCE, &format!("var {name} = {{"))
}

fn engine_string(name: &str) -> String {
    let opening = format!("var {name} = \"");
    let start = MOTION_SOURCE
        .find(&opening)
        .unwrap_or_else(|| panic!("the motion engine no longer declares '{opening}'"))
        + opening.len();
    let rest = &MOTION_SOURCE[start..];
    rest[..rest.find('"').unwrap()].to_owned()
}

fn engine_rect_styles() -> BTreeSet<String> {
    assert!(
        MOTION_SOURCE
            .contains("var RECT_STYLES = [FALLBACK_STYLE, POP, WIPE].concat(Object.keys(SLIDES));"),
        "the engine no longer builds its whole-rect styles from fade, pop, wipe and the slides"
    );
    let mut styles = engine_table_keys("SLIDES");
    for name in ["FALLBACK_STYLE", "POP", "WIPE"] {
        styles.insert(engine_string(name));
    }
    styles
}

fn engine_function(name: &str) -> &'static str {
    common::js_function(MOTION_SOURCE, name)
}

#[test]
fn motion_axes_offered_per_look() {
    let cases: [(&str, bool, bool, bool); 8] = [
        (ALERT_KIND, true, true, true),
        (CARD_KIND, true, true, false),
        (TICKER_KIND, true, true, true),
        (GOAL_KIND, true, true, false),
        (LATEST_KIND, true, true, false),
        (CHAT_KIND, true, false, false),
        (FRAME_KIND, true, false, false),
        (BLANK_KIND, false, false, false),
    ];
    for (kind_id, entrance, text_effect, exit) in cases {
        let keys = with_kind(kind_id, offered_keys);

        assert_eq!(
            (
                keys.contains(ENTRANCE),
                keys.contains(TEXT_EFFECT),
                keys.contains(EXIT),
                keys.contains(INTENSITY),
            ),
            (entrance, text_effect, exit, entrance)
        );
    }
}

mod exit_tail {
    use super::*;

    #[rstest]
    #[case::in_range(Some(Variant::Int(1_200)), 1_200)]
    #[case::at_min(Some(Variant::Int(MOTION_MS_MIN)), MOTION_MS_MIN.unsigned_abs())]
    #[case::below_min(Some(Variant::Int(MOTION_MS_MIN - 1)), MOTION_MS_MIN.unsigned_abs())]
    #[case::at_max(Some(Variant::Int(MOTION_MS_MAX)), MOTION_MS_MAX.unsigned_abs())]
    #[case::above_max(Some(Variant::Int(MOTION_MS_MAX + 1)), MOTION_MS_MAX.unsigned_abs())]
    #[case::absent_default(None, DEFAULT_EXIT_MS.unsigned_abs())]
    fn clamps_exit_ms(#[case] stored_ms: Option<Variant>, #[case] expected_ms: u64) {
        let stored = exit_config("shatter", stored_ms);

        assert_eq!(
            tail_of(ALERT_KIND, &stored),
            Duration::from_millis(expected_ms)
        );
    }

    #[test]
    fn zero_for_no_exit() {
        let stored = exit_config(NO_MOTION, Some(Variant::Int(2_000)));

        assert_eq!(tail_of(ALERT_KIND, &stored), Duration::ZERO);
    }

    #[test]
    fn zero_for_look_without_exit_axis() {
        let cases: [&str; 5] = [CARD_KIND, GOAL_KIND, CHAT_KIND, FRAME_KIND, BLANK_KIND];
        for kind_id in cases {
            let stored = exit_config("burst", Some(Variant::Int(2_000)));

            assert_eq!(tail_of(kind_id, &stored), Duration::ZERO);
        }
    }

    #[test]
    fn defaults_to_default_exit_ms() {
        let cases: [&str; 2] = [ALERT_KIND, TICKER_KIND];
        for kind_id in cases {
            assert_eq!(
                tail_of(kind_id, &OverlayConfig::new()),
                Duration::from_millis(DEFAULT_EXIT_MS.unsigned_abs())
            );
        }
    }
}

mod show_timing {
    use super::*;

    #[rstest]
    #[case::configured(None, Duration::from_secs(3), Duration::from_millis(3_700))]
    #[case::overridden(Some(2_000), Duration::from_secs(2), Duration::from_millis(2_700))]
    fn total_is_window_plus_exit_tail(
        #[case] override_ms: Option<u64>,
        #[case] window: Duration,
        #[case] total: Duration,
    ) {
        let mut stored = exit_config("dust", Some(Variant::Int(700)));
        stored.insert(DURATION.to_owned(), Variant::Int(3));

        let timing = with_kind(ALERT_KIND, |descriptor| {
            show_timing(descriptor, &stored, override_ms).expect("an alert is timed")
        });

        assert_eq!((timing.window, timing.total()), (window, total));
    }

    #[test]
    fn none_for_retaining_look() {
        let cases: [&str; 4] = [CARD_KIND, GOAL_KIND, CHAT_KIND, FRAME_KIND];
        for kind_id in cases {
            let timing = with_kind(kind_id, |descriptor| {
                show_timing(descriptor, &OverlayConfig::new(), Some(5_000))
            });

            assert!(timing.is_none());
        }
    }
}

mod engine {
    use super::*;

    #[test]
    fn declares_constant() {
        let cases: [(&str, i64); 6] = [
            ("MOTION_MS_MIN", MOTION_MS_MIN),
            ("MOTION_MS_MAX", MOTION_MS_MAX),
            ("DEFAULT_ENTRANCE_MS", DEFAULT_ENTRANCE_MS),
            ("DEFAULT_EXIT_MS", DEFAULT_EXIT_MS),
            ("STAGGER_MS_MIN", TEXT_STAGGER_MS_MIN),
            ("STAGGER_MS_MAX", TEXT_STAGGER_MS_MAX),
        ];
        for (constant, value) in cases {
            assert!(MOTION_SOURCE.contains(&format!("var {constant} = {value};")));
        }
    }

    fn entrances() -> BTreeSet<String> {
        let mut played = engine_rect_styles();
        played.extend(engine_table_keys("PARTICLE_ENTRANCES"));
        played
    }

    fn exits() -> BTreeSet<String> {
        let mut played = engine_rect_styles();
        played.extend(engine_table_keys("DESTRUCTIVE_EXITS"));
        played
    }

    #[test]
    fn plays_every_offered_preset() {
        let cases: [(&[&str], BTreeSet<String>); 4] = [
            (ENTRANCE_OPTIONS, entrances()),
            (EXIT_OPTIONS, exits()),
            (TEXT_EFFECT_OPTIONS, engine_table_keys("TEXT_EFFECTS")),
            (INTENSITY_OPTIONS, engine_table_keys("INTENSITIES")),
        ];
        for (offered, played) in cases {
            assert_eq!(options(offered), played);
        }
    }

    #[test]
    fn particle_entrances_are_offered_non_rect_entrances() {
        let rect = engine_rect_styles();
        let beyond_rect: BTreeSet<String> = options(ENTRANCE_OPTIONS)
            .into_iter()
            .filter(|entrance| !rect.contains(entrance))
            .collect();

        assert_eq!(engine_table_keys("PARTICLE_ENTRANCES"), beyond_rect);
    }

    #[test]
    fn plan_keeps_particle_entrance() {
        let plan = engine_function("plan");
        let opening = "entrance: style(values.entrance, ";
        let start = plan
            .find(opening)
            .unwrap_or_else(|| panic!("the plan no longer reads the entrance through '{opening}'"))
            + opening.len();
        let predicate = &plan[start..start + plan[start..].find(')').unwrap()];

        assert!(
            engine_function(predicate).contains("owned(PARTICLE_ENTRANCES, value)"),
            "{predicate}"
        );
    }

    #[test]
    fn plan_reads_only_alert_keys() {
        let plan = engine_function("plan");
        let offered = with_kind(ALERT_KIND, |descriptor| {
            effective_overlay_config(descriptor, &OverlayConfig::new())
                .keys()
                .cloned()
                .chain(offered_keys(descriptor).into_iter().map(str::to_owned))
                .collect::<BTreeSet<String>>()
        });

        for (at, _) in plan.match_indices("values.") {
            let key: String = plan[at + "values.".len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            assert!(offered.contains(&key), "{key}");
        }
    }

    const MIN_STAGGER_MS: i64 = 40;
    const MAX_STAGGER_MS: i64 = 80;

    fn text_effect_staggers() -> Vec<i64> {
        engine_table("TEXT_EFFECTS")
            .lines()
            .filter_map(|line| line.trim().strip_prefix("staggerMs: "))
            .map(|value| value.trim_end_matches(',').parse().unwrap())
            .collect()
    }

    #[test]
    fn every_text_effect_declares_stagger() {
        assert_eq!(
            text_effect_staggers().len(),
            options(TEXT_EFFECT_OPTIONS).len()
        );
    }

    #[test]
    fn text_effect_staggers_within_pacing_range() {
        let staggers = text_effect_staggers();

        assert!(
            staggers
                .iter()
                .all(|ms| (MIN_STAGGER_MS..=MAX_STAGGER_MS).contains(ms)),
            "{staggers:?}"
        );
    }

    #[test]
    fn entrance_share_is_three_quarters() {
        assert!(MOTION_SOURCE.contains("var ENTRANCE_SHARE = 0.75;"));
    }
}

#[test]
fn look_defaults_entrance_to_engine_default() {
    let cases: [&str; 5] = [ALERT_KIND, CARD_KIND, TICKER_KIND, GOAL_KIND, FRAME_KIND];
    for kind_id in cases {
        let defaults = with_kind(kind_id, |descriptor| descriptor.default_config());

        assert_eq!(int_of(&defaults, ENTRANCE_MS), Some(DEFAULT_ENTRANCE_MS));
    }
}
