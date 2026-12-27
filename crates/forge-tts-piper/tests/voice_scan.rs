#![expect(clippy::expect_used, reason = "test fixtures")]

use std::path::PathBuf;
use std::time::Duration;

use forge_tts_core::TtsEngine;
use forge_tts_piper::PiperEngine;

fn sidecar_json(locale_code: &str, sample_rate: u32, num_speakers: u32) -> String {
    format!(
        r#"{{"language":{{"code":"{locale_code}","family":"test","name_native":"Test"}},"audio":{{"sample_rate":{sample_rate}}},"num_speakers":{num_speakers}}}"#
    )
}

fn synthetic_voice(
    dir: &std::path::Path,
    stem: &str,
    locale_code: &str,
    sample_rate: u32,
    num_speakers: u32,
) {
    let onnx = dir.join(format!("{stem}.onnx"));
    let sidecar = dir.join(format!("{stem}.onnx.json"));
    std::fs::write(&onnx, b"fake onnx content").expect("write onnx");
    std::fs::write(
        &sidecar,
        sidecar_json(locale_code, sample_rate, num_speakers),
    )
    .expect("write sidecar");
}

fn fake_piper_binary(dir: &std::path::Path) -> PathBuf {
    let path = dir.join("piper");
    std::fs::write(&path, b"placeholder").expect("write fake binary");
    path
}

mod list_voices {
    use super::*;

    #[tokio::test]
    async fn returns_voices_scanned_from_voices_dir() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let voices_dir = tmp.path().join("voices");
        std::fs::create_dir(&voices_dir).expect("mkdir voices");
        synthetic_voice(&voices_dir, "uk_UA-ukrainian-medium", "uk_UA", 22_050, 1);
        let piper = fake_piper_binary(tmp.path());

        let engine = PiperEngine::new(piper, voices_dir, Duration::from_secs(30)).expect("engine");
        let voices = engine.list_voices().await.expect("list_voices");

        let listed: Vec<(&str, &str)> = voices
            .iter()
            .map(|voice| (voice.locale.as_str(), voice.id.0.as_str()))
            .collect();
        assert_eq!(listed, [("uk-UA", "uk_UA-ukrainian-medium")]);
    }
}
