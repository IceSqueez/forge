use forge_emulator::EmulatorError;
use forge_emulator::harness::scenario::MAX_KEEPALIVE_MS;
use forge_emulator::harness::stress::{StressProfile, load_profile};
use rstest::rstest;
use serde_json::{Value, json};

use crate::support;

fn base() -> Value {
    json!({
        "name": "n",
        "purpose": "p",
        "fixture": {
            "twitch": {},
            "queues": [{ "name": "Chat", "concurrency": 4 }],
            "overlays": [{ "display_name": "Chat Box", "kind_id": "overlay.chat" }],
            "chat_commands": [{ "phrase": "!hype", "action_name": "Hype" }],
            "event_triggers": [
                { "trigger_kind": "twitch.chat.message", "action_name": "Chat", "queue": "Chat" }
            ]
        },
        "pages": ["Chat Box"],
        "senders": 10,
        "stimuli": [
            { "kind": "chat", "weight": 9, "runs": ["Chat"] },
            { "kind": "command", "weight": 1, "text": "!hype", "runs": ["Chat", "Hype"] },
            { "kind": "follow", "per_minute": 6, "runs": ["Hype"] }
        ],
        "ramp": { "rates": [10, 20], "hold_secs": 5 },
        "burst": { "multiplier": 2.0, "secs": 5 },
        "recovery_secs": 5,
        "knee": { "watch": ["Chat"], "max_backlog_secs": 5.0, "min_achieved_share": 0.9 }
    })
}

fn problems(profile: Value) -> Vec<String> {
    serde_json::from_value::<StressProfile>(profile)
        .unwrap()
        .problems()
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn with(mutate: impl FnOnce(&mut Value)) -> Value {
    let mut profile = base();
    mutate(&mut profile);
    profile
}

mod validate {
    use super::*;

    #[test]
    fn accepts_base_profile() {
        assert_eq!(problems(base()), Vec::<String>::new());
    }

    #[rstest]
    #[case::no_senders(
        with(|p| p["senders"] = json!(0)),
        "senders: must be between 1"
    )]
    #[case::empty_ramp(
        with(|p| p["ramp"]["rates"] = json!([])),
        "ramp.rates: is empty"
    )]
    #[case::zero_rate(
        with(|p| p["ramp"]["rates"] = json!([10, 0])),
        "ramp.rates[1]"
    )]
    #[case::rate_over_ceiling(
        with(|p| p["ramp"]["rates"] = json!([100_001])),
        "ramp.rates[0]"
    )]
    #[case::zero_hold(
        with(|p| p["ramp"]["hold_secs"] = json!(0)),
        "ramp.hold_secs"
    )]
    #[case::burst_below_last_step(
        with(|p| p["burst"]["multiplier"] = json!(0.5)),
        "burst.multiplier"
    )]
    #[case::no_twitch_account(
        with(|p| p["fixture"]["twitch"] = Value::Null),
        "fixture.twitch: is required"
    )]
    #[case::page_not_seeded(
        with(|p| p["pages"] = json!(["Alert Box"])),
        "pages: names `Alert Box`"
    )]
    #[case::knee_watches_nothing(
        with(|p| p["knee"]["watch"] = json!([])),
        "knee.watch: names no action"
    )]
    #[case::knee_watches_ghost(
        with(|p| p["knee"]["watch"] = json!(["Ghost"])),
        "knee.watch: names `Ghost`"
    )]
    #[case::share_over_one(
        with(|p| p["knee"]["min_achieved_share"] = json!(1.5)),
        "min_achieved_share"
    )]
    #[case::run_of_unseeded_action(
        with(|p| p["stimuli"][0]["runs"] = json!(["Ghost"])),
        "runs `Ghost`"
    )]
    #[case::stimulus_that_runs_nothing(
        with(|p| p["stimuli"][0]["runs"] = json!([])),
        "runs no action"
    )]
    #[case::weight_with_rate(
        with(|p| p["stimuli"][2]["weight"] = json!(1)),
        "exactly one of weight or per_minute"
    )]
    #[case::neither_weight_nor_rate(
        with(|p| p["stimuli"][2]["per_minute"] = Value::Null),
        "exactly one of weight or per_minute"
    )]
    #[case::zero_weight(
        with(|p| p["stimuli"][1]["weight"] = json!(0)),
        "is zero"
    )]
    #[case::command_without_phrase(
        with(|p| p["stimuli"][1]["text"] = Value::Null),
        "needs the command phrase"
    )]
    #[case::repeated_kind(
        with(|p| p["stimuli"][2]["kind"] = json!("chat")),
        "repeats a kind"
    )]
    #[case::nothing_weighted(
        with(|p| {
                p["stimuli"] = json!([{ "kind": "follow", "per_minute": 6, "runs": ["Hype"] }]);
            }),
        "no stimulus has a weight"
    )]
    #[case::fixture_refuses_its_queue(
        with(|p| p["fixture"]["event_triggers"][0]["queue"] = json!("Alerts")),
        "runs on queue `Alerts`, which the fixture does not declare"
    )]
    fn refuses_naming_problem(#[case] profile: Value, #[case] expected: &str) {
        let found = problems(profile);
        assert!(
            found.iter().any(|problem| problem.contains(expected)),
            "expected a problem containing {expected:?}, got {found:?}"
        );
    }

    fn keepalive(ms: u64) -> Vec<String> {
        problems(with(|p| {
            p["fakes"] = json!({ "keepalive_interval_ms": ms });
        }))
    }

    #[rstest]
    #[case::minimum(1)]
    #[case::maximum(MAX_KEEPALIVE_MS)]
    fn accepts_twitch_keepalive_within_limits(#[case] ms: u64) {
        assert_eq!(keepalive(ms), Vec::<String>::new());
    }

    #[rstest]
    #[case::zero(0)]
    #[case::one_over_maximum(MAX_KEEPALIVE_MS + 1)]
    fn refuses_twitch_keepalive_outside_limits(#[case] ms: u64) {
        assert_eq!(
            keepalive(ms),
            [format!(
                "fakes.keepalive_interval_ms: must be between 1 and {MAX_KEEPALIVE_MS}, got {ms}"
            )]
        );
    }
}

mod parse {
    use super::*;

    #[test]
    fn rejects_unknown_field() {
        let profile = with(|p| p["ramp"]["hold_sec"] = json!(5));
        assert!(serde_json::from_value::<StressProfile>(profile).is_err());
    }
}

mod load {
    use super::*;

    #[test]
    fn accepts_every_shipped_profile() {
        let files = support::shipped_json("stress");
        assert!(!files.is_empty(), "stress/ holds no profile");
        for file in files {
            if let Err(e) = load_profile(&file) {
                panic!("{}: {e}", file.display());
            }
        }
    }

    #[test]
    fn reports_every_problem_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        let profile = with(|p| {
            p["senders"] = json!(0);
            p["ramp"]["rates"] = json!([]);
        });
        std::fs::write(&path, profile.to_string()).unwrap();

        match load_profile(&path) {
            Err(EmulatorError::StressProfileInvalid { problems, .. }) => {
                assert_eq!(problems.len(), 2, "{problems:?}");
            }
            other => panic!(
                "expected an invalid profile, got {:?}",
                other.map(|p| p.name)
            ),
        }
    }

    #[test]
    fn names_json_error_location() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("broken.json");
        std::fs::write(&path, "{\n  \"name\": ,\n}").unwrap();

        match load_profile(&path) {
            Err(EmulatorError::StressProfileSyntax {
                line,
                column,
                reason,
                ..
            }) => {
                assert_eq!((line, column), (2, 11));
                assert!(!reason.contains("at line"), "{reason}");
            }
            other => panic!("expected a syntax error, got {:?}", other.map(|p| p.name)),
        }
    }

    #[test]
    fn reports_unreadable_file_apart_from_syntax_error() {
        let root = tempfile::tempdir().unwrap();

        assert!(matches!(
            load_profile(&root.path().join("absent.json")),
            Err(EmulatorError::StressProfileUnreadable { .. })
        ));
    }
}
