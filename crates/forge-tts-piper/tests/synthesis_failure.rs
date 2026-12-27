#![cfg(unix)]
#![expect(clippy::expect_used, reason = "test fixtures")]

use std::path::{Path, PathBuf};
use std::time::Duration;

use forge_speech_types::VoiceId;
use forge_tts_core::{SynthesisRequest, TtsEngine, TtsError};
use forge_tts_piper::PiperEngine;

const VOICE_STEM: &str = "en_US-amy-medium";

static ONE_FAKE_BINARY_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn install_voice(dir: &Path) {
    std::fs::write(dir.join(format!("{VOICE_STEM}.onnx")), b"fake onnx").expect("write onnx");
    std::fs::write(
        dir.join(format!("{VOICE_STEM}.onnx.json")),
        r#"{"language":{"code":"en_US","family":"en","name_native":"English"},"audio":{"sample_rate":22050},"num_speakers":1}"#,
    )
    .expect("write sidecar");
}

fn install_piper(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("piper");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write fake binary");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake binary");
    path
}

fn request() -> SynthesisRequest {
    SynthesisRequest {
        text: "hello".into(),
        voice_id: VoiceId(VOICE_STEM.into()),
        pitch_semitones: 0.0,
        rate_multiplier: 1.0,
    }
}

struct Rig {
    tmp: tempfile::TempDir,
    engine: PiperEngine,
}

fn rig_with_budget(body: &str, budget: Duration) -> Rig {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let voices_dir = tmp.path().join("voices");
    std::fs::create_dir(&voices_dir).expect("mkdir voices");
    install_voice(&voices_dir);
    std::fs::write(voices_dir.join("en_US-multi.onnx"), b"fake onnx").expect("write onnx");
    std::fs::write(
        voices_dir.join("en_US-multi.onnx.json"),
        r#"{"language":{"code":"en_US"},"audio":{"sample_rate":16000},"num_speakers":3}"#,
    )
    .expect("write sidecar");
    let script = body.replace("$OUT", &tmp.path().display().to_string());
    let piper = install_piper(tmp.path(), &script);
    let engine = PiperEngine::new(piper, voices_dir, budget).expect("engine");
    Rig { tmp, engine }
}

fn rig(body: &str) -> Rig {
    rig_with_budget(body, Duration::from_secs(30))
}

const RECORD_ARGV: &str = r#"printf '%s\n' "$@" > $OUT/argv; cat > /dev/null"#;

impl Rig {
    fn argv(&self) -> Vec<String> {
        std::fs::read_to_string(self.tmp.path().join("argv"))
            .expect("recorded argv")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn flag_value(&self, flag: &str) -> Option<String> {
        let argv = self.argv();
        let at = argv.iter().position(|arg| arg == flag)?;
        argv.get(at + 1).cloned()
    }
}

mod synthesize {
    use rstest::rstest;

    use super::*;

    #[tokio::test]
    async fn returns_stdout_samples_at_voice_rate() {
        let _exclusive = ONE_FAKE_BINARY_AT_A_TIME.lock().await;
        let rig = rig(r"cat > /dev/null; printf '\001\000\377\177\000\200'");

        let pcm = rig.engine.synthesize(request()).await.expect("pcm");

        assert_eq!(
            (pcm.samples, pcm.sample_rate),
            (vec![1, i16::MAX, i16::MIN], 22_050)
        );
    }

    #[rstest]
    #[case::with_stderr(
        "cat > /dev/null; echo 'model is corrupt' >&2; exit 3",
        "model is corrupt"
    )]
    #[case::without_stderr("cat > /dev/null; exit 3", "piper exited with")]
    #[tokio::test]
    async fn returns_synthesis_failure_when_piper_exits_failing(
        #[case] body: &str,
        #[case] detail_part: &str,
    ) {
        let _exclusive = ONE_FAKE_BINARY_AT_A_TIME.lock().await;
        let rig = rig(body);

        let result = rig.engine.synthesize(request()).await;

        assert!(
            matches!(&result, Err(TtsError::SynthesisFailed { id, detail }) if id.0 == "piper" && detail.contains(detail_part)),
            "{result:?}"
        );
    }

    #[rstest]
    #[case::double_speed(2.0, Some("0.500"))]
    #[case::neutral_speed(1.0, None)]
    #[tokio::test]
    async fn passes_inverse_length_scale_for_speed(
        #[case] rate_multiplier: f32,
        #[case] expected: Option<&str>,
    ) {
        let _exclusive = ONE_FAKE_BINARY_AT_A_TIME.lock().await;
        let rig = rig(RECORD_ARGV);

        rig.engine
            .synthesize(SynthesisRequest {
                rate_multiplier,
                ..request()
            })
            .await
            .expect("pcm");

        assert_eq!(rig.flag_value("--length_scale").as_deref(), expected);
    }

    #[rstest]
    #[case::multi_speaker("en_US-multi#2", Some("2"))]
    #[case::single_speaker(VOICE_STEM, None)]
    #[tokio::test]
    async fn passes_speaker_index_of_voice(#[case] voice: &str, #[case] expected: Option<&str>) {
        let _exclusive = ONE_FAKE_BINARY_AT_A_TIME.lock().await;
        let rig = rig(RECORD_ARGV);

        rig.engine
            .synthesize(SynthesisRequest {
                voice_id: VoiceId(voice.into()),
                ..request()
            })
            .await
            .expect("pcm");

        assert_eq!(rig.flag_value("--speaker").as_deref(), expected);
    }

    #[rstest]
    #[case::plain("hello")]
    #[case::already_terminated("hello\n")]
    #[tokio::test]
    async fn writes_text_to_stdin_ending_in_one_newline(#[case] text: &str) {
        let _exclusive = ONE_FAKE_BINARY_AT_A_TIME.lock().await;
        let rig = rig("cat > $OUT/stdin");

        rig.engine
            .synthesize(SynthesisRequest {
                text: text.to_owned(),
                ..request()
            })
            .await
            .expect("pcm");

        assert_eq!(
            std::fs::read_to_string(rig.tmp.path().join("stdin")).expect("recorded stdin"),
            "hello\n"
        );
    }

    #[tokio::test]
    async fn refuses_voice_outside_catalog_before_starting_process() {
        let _exclusive = ONE_FAKE_BINARY_AT_A_TIME.lock().await;
        let rig = rig("touch $OUT/started");

        let result = rig
            .engine
            .synthesize(SynthesisRequest {
                voice_id: VoiceId("missing".into()),
                ..request()
            })
            .await;

        assert!(matches!(result, Err(TtsError::InvalidVoice { id }) if id.0 == "missing"));
        assert!(!rig.tmp.path().join("started").exists());
    }
}
