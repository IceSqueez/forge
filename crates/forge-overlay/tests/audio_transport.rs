#![expect(clippy::panic, reason = "test fixtures assert directly")]
use crate::common;

use std::collections::BTreeSet;

use forge_overlay::{
    AudioAnnouncement, AudioCommand, OverlayConfig, RUNTIME_SOURCE, announcement_content,
    command_content,
};
use forge_types::Variant;
use rstest::rstest;
use serde_json::{Value, json};

const DURATION_KEY: &str = "clip_duration_ms";

const CLIP: &str = "5f2a";
const CLIP_PATH: &str = "/audio/v1/clip/n3Zq";
const REPORT_PATH: &str = "/audio/v1/report/n3Zq";
const MEDIA_TYPE: &str = "audio/wav";
const DURATION_MS: u64 = 2_500;

const AUDIO_SECTION_START: &str = "function textOf(";
const AUDIO_SECTION_END: &str = "function deliver(";
const AUDIO_SECTION_MIN_LINES: usize = 100;

const TIMERS: &[&str] = &["setTimeout", "setInterval", "requestAnimationFrame"];
const DOM_SINKS: &[&str] = &[
    "console.",
    "warn(",
    "innerHTML",
    "innerText",
    "textContent",
    "document.write",
    "appendChild",
    "setAttribute",
    "localStorage",
    "sessionStorage",
];

fn plain(content: &OverlayConfig) -> Value {
    Value::Object(
        content
            .iter()
            .map(|(key, value)| (key.clone(), value.to_plain_json()))
            .collect(),
    )
}

fn announced(duration_ms: u64) -> OverlayConfig {
    announcement_content(&AudioAnnouncement {
        clip_id: CLIP,
        clip_path: CLIP_PATH,
        report_path: REPORT_PATH,
        media_type: MEDIA_TYPE,
        duration_ms,
    })
}

fn at(source: &str, needle: &str) -> usize {
    source
        .find(needle)
        .unwrap_or_else(|| panic!("the runtime no longer contains '{needle}'"))
}

fn audio_section() -> &'static str {
    let start = at(RUNTIME_SOURCE, AUDIO_SECTION_START);
    let end = start + at(&RUNTIME_SOURCE[start..], AUDIO_SECTION_END);
    let section = &RUNTIME_SOURCE[start..end];
    assert!(
        section.lines().count() >= AUDIO_SECTION_MIN_LINES,
        "the audited audio section shrank to {} lines, so its negative checks scan almost nothing",
        section.lines().count()
    );
    section
}

fn receive_body() -> &'static str {
    common::js_function(RUNTIME_SOURCE, "receive")
}

fn members_after(source: &str, marker: &str) -> BTreeSet<String> {
    source
        .match_indices(marker)
        .map(|(start, _)| {
            source[start + marker.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect()
        })
        .filter(|member: &String| !member.is_empty())
        .collect()
}

fn between(source: &str, opening: &str, closing: &str) -> String {
    let start = at(source, opening) + opening.len();
    let rest = &source[start..];
    let end = rest
        .find(closing)
        .unwrap_or_else(|| panic!("'{opening}' is never closed by '{closing}'"));
    rest[..end].to_owned()
}

mod announcement {
    use super::*;

    #[test]
    fn carries_clip_addresses_without_command() {
        assert_eq!(
            plain(&announced(DURATION_MS)),
            json!({
                "clip_id": "5f2a",
                "clip_path": "/audio/v1/clip/n3Zq",
                "report_path": "/audio/v1/report/n3Zq",
                "clip_media_type": "audio/wav",
                "clip_duration_ms": 2_500,
            })
        );
    }

    #[rstest]
    #[case::zero(0, 0)]
    #[case::one(1, 1)]
    #[case::just_under_hour(3_599_999, 3_599_999)]
    #[case::hour(3_600_000, 3_600_000)]
    #[case::just_over_hour(3_600_001, 3_600_000)]
    #[case::u64_max(u64::MAX, 3_600_000)]
    fn clamps_duration_to_one_hour(#[case] duration_ms: u64, #[case] expected: i64) {
        assert_eq!(
            announced(duration_ms).get(DURATION_KEY),
            Some(&Variant::Int(expected))
        );
    }
}

mod command {
    use super::*;

    #[rstest]
    #[case::stop_one(AudioCommand::Stop, Some(CLIP), json!({ "command": "stop", "clip_id": "5f2a" }))]
    #[case::stop_all(AudioCommand::Stop, None, json!({ "command": "stop", "clip_id": "" }))]
    #[case::pause_one(AudioCommand::Pause, Some(CLIP), json!({ "command": "pause", "clip_id": "5f2a" }))]
    #[case::resume_all(AudioCommand::Resume, None, json!({ "command": "resume", "clip_id": "" }))]
    fn addresses_clip_or_all(
        #[case] command: AudioCommand,
        #[case] clip_id: Option<&str>,
        #[case] expected: Value,
    ) {
        assert_eq!(plain(&command_content(command, clip_id)), expected);
    }
}

mod runtime {
    use super::*;

    #[rstest]
    #[case::stop(AudioCommand::Stop, "COMMAND_STOP")]
    #[case::pause(AudioCommand::Pause, "COMMAND_PAUSE")]
    #[case::resume(AudioCommand::Resume, "COMMAND_RESUME")]
    fn declares_command_word(#[case] command: AudioCommand, #[case] constant: &str) {
        let declaration = format!("var {constant} = \"{}\";", command.as_str());

        assert!(RUNTIME_SOURCE.contains(&declaration), "{declaration}");
    }

    #[rstest]
    #[case::stop("COMMAND_STOP")]
    #[case::pause("COMMAND_PAUSE")]
    #[case::resume("COMMAND_RESUME")]
    fn branches_on_command(#[case] constant: &str) {
        assert!(audio_section().contains(&format!("command === {constant}")));
    }

    #[test]
    fn returns_before_deliver() {
        let body = receive_body();
        let gate = at(body, "if (isAudioTransport(values))");
        let returned = gate + at(&body[gate..], "return;");

        assert!(
            returned < at(body, "deliver(values"),
            "an announcement falls through to deliver(), so the look shows or clears on a sound"
        );
    }

    #[rstest]
    #[case::clip_path("values.clip_path")]
    #[case::command("values.command")]
    fn detects_audio_frame_by(#[case] key: &str) {
        let check = between(audio_section(), "function isAudioTransport(values) {", "}");

        assert!(check.contains(key));
    }

    #[test]
    fn preview_tab_skips_playback() {
        let body = receive_body();
        let gate = at(body, "if (isAudioTransport(values))");
        let branch = &body[gate..gate + at(&body[gate..], "return;")];

        assert!(
            at(branch, "if (!previewing)") < at(branch, "audioTransport(values)"),
            "a preview tab fetches and plays the clip, spending the capability and doubling the sound"
        );
    }

    #[test]
    fn arms_no_timer() {
        for timer in TIMERS {
            assert!(!audio_section().contains(timer), "{timer}");
        }
    }

    #[test]
    fn reads_only_announced_keys() {
        assert_eq!(
            members_after(audio_section(), "values."),
            [
                "clip_id",
                "clip_media_type",
                "clip_path",
                "command",
                "report_path"
            ]
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<String>>()
        );
    }

    #[test]
    fn writes_nothing_to_dom_or_console() {
        for sink in DOM_SINKS {
            assert!(!audio_section().contains(sink), "{sink}");
        }
    }
}

mod report {
    use super::*;

    #[rstest]
    #[case::verdict("verdict")]
    #[case::reason("reason")]
    fn body_carries(#[case] expected: &str) {
        assert!(between(audio_section(), "var body =", ";").contains(expected));
    }

    #[test]
    fn body_omits_capability() {
        let built = between(audio_section(), "var body =", ";");

        for capability in ["clip", "path", "Path", "src", "objectUrl"] {
            assert!(!built.contains(capability), "{capability}");
        }
    }

    #[test]
    fn serializes_only_verdict_body() {
        let section = audio_section();

        let serialized: Vec<&str> = section
            .match_indices("JSON.stringify(")
            .filter_map(|(start, _)| section[start..].split(')').next())
            .collect();

        assert_eq!(serialized, ["JSON.stringify(body"]);
    }

    #[rstest]
    #[case::played("var VERDICT_PLAYED = \"played\";")]
    #[case::refused("var VERDICT_REFUSED = \"refused\";")]
    fn declares_verdict(#[case] declaration: &str) {
        assert!(RUNTIME_SOURCE.contains(declaration));
    }
}
