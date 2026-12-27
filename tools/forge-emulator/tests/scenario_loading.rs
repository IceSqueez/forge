use std::path::{Path, PathBuf};
use std::process::Command;

use forge_emulator::harness::scenario::{Scenario, load_scenario, parse_scenario};
use forge_emulator::{EXIT_INPUT_INVALID, EXIT_INPUT_SYNTAX, EXIT_INPUT_UNREADABLE, EmulatorError};

use rstest::rstest;

use crate::support;
use support::{EMULATOR, shipped_json};

fn scenarios_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios")
}

fn example_files() -> Vec<PathBuf> {
    shipped_json("scenarios")
}

const VALID: &str = r#"{
  "name": "n",
  "purpose": "p",
  "fixture": {},
  "steps": [
    { "do": { "forge_ready": { "within_ms": 1000 } } }
  ]
}"#;

mod parse_error {
    use super::*;

    #[rstest]
    #[case::unknown_step(
        r#"{"name": "n", "purpose": "p", "fixture": {},
"steps": [{"do": {"wait_for": {}}}]}"#,
        (2, 28),
        "unknown variant `wait_for`"
    )]
    #[case::unknown_step_field(
        r#"{"name": "n", "purpose": "p", "fixture": {},
"steps": [{"do": {"pause": {"ms": 5, "reason": "r",
  "jitter": 2}}}]}"#,
        (3, 10),
        "unknown field `jitter`"
    )]
    #[case::unknown_expectation(
        r#"{"name": "n", "purpose": "p", "fixture": {},
"steps": [{"do": {"forge_ready": {"within_ms": 1}},
  "expect": [{"event_seen": {}}]}]}"#,
        (3, 26),
        "unknown variant `event_seen`"
    )]
    #[case::unknown_top_level_field(
        r#"{"name": "n", "purpose": "p", "fixture": {}, "steps": [],
"timeout": 5}"#,
        (2, 9),
        "unknown field `timeout`"
    )]
    #[case::unknown_fixture_field(
        r#"{"name": "n", "purpose": "p",
"fixture": {"twich": {}}, "steps": []}"#,
        (2, 19),
        "unknown field `twich`"
    )]
    #[case::missing_deadline(
        r#"{"name": "n", "purpose": "p", "fixture": {},
"steps": [{"do": {"forge_ready": {}}}]}"#,
        (2, 35),
        "missing field `within_ms`"
    )]
    #[case::repeated_payload_pointer(
        r#"{"name": "n", "purpose": "p", "fixture": {},
"steps": [{"do": {"forge_ready": {"within_ms": 1}}, "expect": [{"event": {"kind": "k", "within_ms": 1,
"payload": {"/a": {"equals": 1}, "/a": {"equals": 2}}}}]}]}"#,
        (3, 37),
        "duplicate key `/a`"
    )]
    #[case::unknown_badge(
        r#"{"name": "n", "purpose": "p", "fixture": {}, "steps": [{"do": {"chat": {
"viewer": {"user_id": "1", "login": "a", "badges": ["founder"]}, "text": "t"}}}]}"#,
        (2, 61),
        "unknown variant `founder`"
    )]
    #[case::trailing_comma(
        "{\"name\": \"n\",\n}",
        (2, 1),
        "trailing comma"
    )]
    fn carries_location(
        #[case] text: &str,
        #[case] location: (usize, usize),
        #[case] reason: &str,
    ) {
        let path = Path::new("cases/bug-1234.json");
        match parse_scenario(path, text) {
            Err(EmulatorError::ScenarioSyntax {
                path: reported,
                line,
                column,
                reason: got_reason,
            }) => {
                assert_eq!(reported, path);
                assert_eq!((line, column), location);
                assert!(got_reason.starts_with(reason), "{got_reason}");
            }
            other => panic!("expected a syntax error, got {other:?}"),
        }
    }

    #[test]
    fn display_leads_with_location() {
        let error = parse_scenario(Path::new("s.json"), "{\n  \"nam\": 1\n}").unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("s.json:2:7: unknown field `nam`"),
            "{error}"
        );
    }
}

mod semantic {
    use super::*;

    #[test]
    fn lists_every_problem_under_path() {
        let text = VALID
            .replace(r#""name": "n""#, r#""name": """#)
            .replace(r#""within_ms": 1000"#, r#""within_ms": 0"#);
        let error = parse_scenario(Path::new("cases/empty.json"), &text).unwrap_err();
        assert!(
            matches!(&error, EmulatorError::ScenarioInvalid { problems, .. } if problems.len() == 2),
            "got {error:?}"
        );
        assert_eq!(
            error.to_string(),
            "cases/empty.json: invalid scenario\n  name: must not be blank\n  steps[0].do.forge_ready.within_ms: must be between 1 and 300000, got 0"
        );
    }
}

mod parse {
    use super::*;

    #[rstest]
    #[case::byte_order_mark(format!("\u{feff}{VALID}"))]
    #[case::crlf(VALID.replace('\n', "\r\n"))]
    fn accepts(#[case] text: String) {
        let scenario = parse_scenario(Path::new("windows.json"), &text).unwrap();
        assert_eq!(scenario.name, "n");
    }
}

mod read {
    use super::*;

    #[test]
    fn reports_missing_file_by_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("absent.json");
        let error = load_scenario(&path).unwrap_err();
        assert!(
            matches!(&error, EmulatorError::ScenarioUnreadable { path: reported, .. } if reported == &path),
            "got {error:?}"
        );
    }
}

mod examples {
    use super::*;

    #[test]
    fn every_shipped_scenario_validates() {
        let files = example_files();
        assert!(
            !files.is_empty(),
            "no example scenarios under {:?}",
            scenarios_dir()
        );
        for file in files {
            if let Err(error) = load_scenario(&file) {
                panic!("{error}");
            }
        }
    }

    #[test]
    fn round_trip_unchanged() {
        for file in example_files() {
            let loaded = load_scenario(&file).unwrap();
            let written = serde_json::to_string_pretty(&loaded).unwrap();
            let reloaded: Scenario = parse_scenario(&file, &written).unwrap();
            assert_eq!(reloaded, loaded, "{}", file.display());
        }
    }

    #[test]
    fn keywords_match_serialized_tags() {
        fn tag(value: serde_json::Value) -> String {
            value.as_object().unwrap().keys().next().unwrap().clone()
        }
        for file in example_files() {
            let scenario = load_scenario(&file).unwrap();
            for step in &scenario.steps {
                let action = serde_json::to_value(&step.action).unwrap();
                assert_eq!(tag(action), step.action.keyword(), "{}", file.display());
                for expectation in &step.expect {
                    let value = serde_json::to_value(expectation).unwrap();
                    assert_eq!(tag(value), expectation.keyword(), "{}", file.display());
                }
            }
        }
    }
}

fn blank_name() -> String {
    VALID.replace(r#""name": "n""#, r#""name": """#)
}

fn scenario_file(dir: &tempfile::TempDir, name: &str, content: Option<String>) -> PathBuf {
    let file = dir.path().join(name);
    if let Some(content) = content {
        std::fs::write(&file, content).unwrap();
    }
    file
}

mod check_command {
    use super::*;

    #[rstest]
    #[case::valid("valid.json", Some(VALID.to_owned()), 0, "ok, `n` with 1 step(s)")]
    #[case::unreadable(
        "absent.json",
        None,
        i32::from(EXIT_INPUT_UNREADABLE),
        "cannot read scenario"
    )]
    #[case::syntax(
        "syntax.json",
        Some("{".to_owned()),
        i32::from(EXIT_INPUT_SYNTAX),
        "syntax.json:1:1: EOF while parsing an object"
    )]
    #[case::invalid(
        "invalid.json",
        Some(blank_name()),
        i32::from(EXIT_INPUT_INVALID),
        "name: must not be blank"
    )]
    fn exit_code_names_failure_class(
        #[case] name: &str,
        #[case] content: Option<String>,
        #[case] code: i32,
        #[case] stream_fragment: &str,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = scenario_file(&dir, name, content);

        let output = Command::new(EMULATOR)
            .args(["scenario", "check"])
            .arg(&file)
            .output()
            .unwrap();

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{stderr}");
        let stream = if code == 0 { &stdout } else { &stderr };
        assert!(
            stream.contains(stream_fragment),
            "expected {stream_fragment:?} in {stream:?}"
        );
    }
}

mod run_command {
    use super::*;

    #[rstest]
    #[case::unreadable("absent.json", None, i32::from(EXIT_INPUT_UNREADABLE))]
    #[case::invalid("invalid.json", Some(blank_name()), i32::from(EXIT_INPUT_INVALID))]
    fn refuses_before_launch(
        #[case] name: &str,
        #[case] content: Option<String>,
        #[case] code: i32,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = scenario_file(&dir, name, content);
        let run_root = dir.path().join("run");

        let output = Command::new(EMULATOR)
            .args(["scenario", "run"])
            .arg(&file)
            .arg("--forge")
            .arg(dir.path().join("no-forge-here"))
            .arg("--run-root")
            .arg(&run_root)
            .output()
            .unwrap();

        assert_eq!(
            output.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!run_root.exists(), "a run root was prepared");
    }
}
