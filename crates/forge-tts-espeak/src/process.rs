use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;

use forge_tts_core::SEMITONES_PER_OCTAVE;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Child;

use crate::error::EspeakError;

const SUBPROCESS_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const ESPEAK_BINARY: &str = "espeak-ng";
const DEFAULT_RATE_WPM: u32 = 175;
const DEFAULT_PITCH: u32 = 50;
const MIN_RATE_WPM: f32 = 50.0;
const MAX_RATE_WPM: f32 = 450.0;
const MAX_PITCH: f32 = 99.0;

pub(crate) struct SynthesisInvocation<'a> {
    pub(crate) voice_id: &'a str,
    pub(crate) text: &'a str,
    pub(crate) rate_wpm: u32,
    pub(crate) pitch_0_99: u32,
}

fn timeout_error(timeout: Duration) -> EspeakError {
    EspeakError::Timeout {
        ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
    }
}

pub(crate) fn check_espeak_version(binary: &Path) -> Result<(), EspeakError> {
    let status = std::process::Command::new(binary)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => EspeakError::BinaryNotFound,
            _ => EspeakError::VersionProbeFailed(error.to_string()),
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(EspeakError::VersionProbeFailed(format!(
            "--version exited with {status}"
        )))
    }
}

pub(crate) fn rate_wpm_from_multiplier(rate_multiplier: f32) -> u32 {
    if rate_multiplier.is_nan() {
        return DEFAULT_RATE_WPM;
    }
    (DEFAULT_RATE_WPM as f32 * rate_multiplier)
        .round()
        .clamp(MIN_RATE_WPM, MAX_RATE_WPM) as u32
}

pub(crate) fn pitch_from_semitones(pitch_semitones: f32) -> u32 {
    if pitch_semitones.is_nan() {
        return DEFAULT_PITCH;
    }
    (DEFAULT_PITCH as f32 + pitch_semitones * (DEFAULT_PITCH as f32 / SEMITONES_PER_OCTAVE))
        .round()
        .clamp(0.0, MAX_PITCH) as u32
}

pub(crate) async fn list_voices_from_binary(binary: &Path) -> Result<String, EspeakError> {
    list_voices_via(binary, SUBPROCESS_TIMEOUT).await
}

pub(crate) async fn list_voices_via(
    binary: &Path,
    timeout: Duration,
) -> Result<String, EspeakError> {
    let listing = tokio::process::Command::new(binary)
        .arg("--voices")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(timeout, listing)
        .await
        .map_err(|_| timeout_error(timeout))?
        .map_err(EspeakError::Io)?;
    if !output.status.success() {
        return Err(EspeakError::VoiceListingFailed(format!(
            "espeak-ng --voices exited with {}",
            output.status
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(crate) async fn run_synthesis(
    binary: &Path,
    invocation: &SynthesisInvocation<'_>,
) -> Result<Vec<u8>, EspeakError> {
    run_synthesis_via(binary, SUBPROCESS_TIMEOUT, invocation).await
}

pub(crate) async fn run_synthesis_via(
    binary: &Path,
    timeout: Duration,
    invocation: &SynthesisInvocation<'_>,
) -> Result<Vec<u8>, EspeakError> {
    let mut args: Vec<std::ffi::OsString> =
        vec!["--stdout".into(), "-v".into(), invocation.voice_id.into()];
    if invocation.rate_wpm != DEFAULT_RATE_WPM {
        args.push("-s".into());
        args.push(invocation.rate_wpm.to_string().into());
    }
    if invocation.pitch_0_99 != DEFAULT_PITCH {
        args.push("-p".into());
        args.push(invocation.pitch_0_99.to_string().into());
    }

    let mut child = tokio::process::Command::new(binary)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(EspeakError::Io)?;

    let mut input = invocation.text.as_bytes().to_vec();
    if input.last() != Some(&b'\n') {
        input.push(b'\n');
    }

    let output = match tokio::time::timeout(timeout, exchange(&mut child, input)).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => {
            kill_and_reap(&mut child).await;
            return Err(EspeakError::Io(e));
        }
        Err(_) => {
            kill_and_reap(&mut child).await;
            return Err(timeout_error(timeout));
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(EspeakError::SubprocessFailed(stderr));
    }
    Ok(output.stdout)
}

async fn read_all(pipe: Option<impl AsyncRead + Unpin>) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        pipe.read_to_end(&mut bytes).await?;
    }
    Ok(bytes)
}

async fn exchange(child: &mut Child, input: Vec<u8>) -> std::io::Result<Output> {
    let stdin = child.stdin.take();
    let write = async move {
        if let Some(mut stdin) = stdin {
            stdin.write_all(&input).await?;
        }
        Ok::<(), std::io::Error>(())
    };
    let (written, stdout, stderr) = tokio::join!(
        write,
        read_all(child.stdout.take()),
        read_all(child.stderr.take())
    );
    let status = child.wait().await?;
    if status.success() {
        written?;
    }
    Ok(Output {
        status,
        stdout: stdout?,
        stderr: stderr?,
    })
}

async fn kill_and_reap(child: &mut Child) {
    if let Err(e) = child.kill().await {
        tracing::debug!(error = %e, "espeak-ng process already gone");
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[cfg(unix)]
    const LARGER_THAN_A_PIPE_BUFFER: usize = 1 << 20;

    #[cfg(unix)]
    const GENEROUS_TIMEOUT: Duration = Duration::from_secs(60);

    const SHORT_TIMEOUT: Duration = Duration::from_millis(50);

    #[cfg(target_os = "linux")]
    const BLOCKS_FOREVER: &str = "mkfifo \"$0.fifo\" && read -r _ < \"$0.fifo\"";

    #[cfg(unix)]
    fn piped_shell(script: &str) -> Child {
        tokio::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn /bin/sh")
    }

    #[cfg(unix)]
    fn patterned_input(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    #[cfg(unix)]
    fn fake_espeak(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        let path = dir.join("fake-espeak-ng");
        let status = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("printf '%s' \"$1\" > \"$0\" && chmod 755 \"$0\"")
            .arg(&path)
            .arg(format!("#!/bin/sh\n{body}\n"))
            .status()
            .expect("run /bin/sh");
        assert!(status.success(), "could not install {}", path.display());
        path
    }

    fn invocation(text: &str) -> SynthesisInvocation<'_> {
        SynthesisInvocation {
            voice_id: "en-us",
            text,
            rate_wpm: DEFAULT_RATE_WPM,
            pitch_0_99: DEFAULT_PITCH,
        }
    }

    #[cfg(target_os = "linux")]
    fn live_processes_mentioning(marker: &std::path::Path) -> usize {
        let needle = marker.to_string_lossy().into_owned();
        std::fs::read_dir("/proc")
            .expect("procfs")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().parse::<u32>().is_ok())
            .filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok())
            .filter(|cmdline| String::from_utf8_lossy(cmdline).contains(&needle))
            .count()
    }

    #[cfg(target_os = "linux")]
    async fn wait_until_no_process_mentions(marker: &std::path::Path) {
        tokio::time::timeout(GENEROUS_TIMEOUT, async {
            while live_processes_mentioning(marker) > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("timed-out espeak-ng process is still alive");
    }

    mod rate_wpm {
        use super::*;

        #[rstest]
        #[case::neutral(1.0, 175)]
        #[case::half(0.5, 88)]
        #[case::double(2.0, 350)]
        fn scales_default_rate_by_multiplier(#[case] multiplier: f32, #[case] expected: u32) {
            assert_eq!(rate_wpm_from_multiplier(multiplier), expected);
        }

        #[rstest]
        #[case::below_minimum(0.25, 50)]
        #[case::above_maximum(4.0, 450)]
        fn clamps_into_espeak_range(#[case] multiplier: f32, #[case] expected: u32) {
            assert_eq!(rate_wpm_from_multiplier(multiplier), expected);
        }

        #[test]
        fn falls_back_to_default_when_multiplier_is_nan() {
            assert_eq!(rate_wpm_from_multiplier(f32::NAN), DEFAULT_RATE_WPM);
        }
    }

    mod pitch {
        use super::*;

        #[rstest]
        #[case::neutral(0.0, 50)]
        #[case::half_octave_up(6.0, 75)]
        #[case::half_octave_down(-6.0, 25)]
        #[case::octave_down(-12.0, 0)]
        fn scales_semitones_around_default_pitch(#[case] semitones: f32, #[case] expected: u32) {
            assert_eq!(pitch_from_semitones(semitones), expected);
        }

        #[rstest]
        #[case::octave_up(12.0, 99)]
        #[case::two_octaves_down(-24.0, 0)]
        fn clamps_into_zero_to_ninety_nine(#[case] semitones: f32, #[case] expected: u32) {
            assert_eq!(pitch_from_semitones(semitones), expected);
        }

        #[test]
        fn falls_back_to_default_when_semitones_are_nan() {
            assert_eq!(pitch_from_semitones(f32::NAN), DEFAULT_PITCH);
        }
    }

    #[cfg(unix)]
    mod exchange {
        use super::*;

        #[rstest]
        #[case::echoes_stdin("cat".to_owned(), patterned_input(LARGER_THAN_A_PIPE_BUFFER))]
        #[case::floods_stdout_before_reading_stdin(
            format!("head -c {LARGER_THAN_A_PIPE_BUFFER} /dev/zero; cat > /dev/null"),
            vec![0_u8; LARGER_THAN_A_PIPE_BUFFER]
        )]
        #[tokio::test]
        async fn survives_output_larger_than_pipe_buffer(
            #[case] script: String,
            #[case] expected_stdout: Vec<u8>,
        ) {
            let mut child = piped_shell(&script);

            let exchanged = tokio::time::timeout(
                SUBPROCESS_TIMEOUT,
                exchange(&mut child, patterned_input(LARGER_THAN_A_PIPE_BUFFER)),
            )
            .await
            .expect("exchange deadlocked")
            .expect("exchange failed");

            assert!(exchanged.status.success(), "exit {}", exchanged.status);
            assert!(exchanged.stdout == expected_stdout, "stdout differs");
        }

        #[tokio::test]
        async fn keeps_stderr_when_child_exits_without_reading_input() {
            let mut child = piped_shell("echo unknown voice >&2; exit 2");

            let exchanged = exchange(&mut child, patterned_input(LARGER_THAN_A_PIPE_BUFFER))
                .await
                .expect("failed exit is an output, not an io error");

            assert_eq!(exchanged.status.code(), Some(2));
            assert!(
                String::from_utf8_lossy(&exchanged.stderr).contains("unknown voice"),
                "stderr was lost"
            );
        }
    }

    mod synthesis {
        use super::*;

        #[cfg(unix)]
        #[rstest]
        #[case::plain("hello", "hello\n")]
        #[case::already_terminated("hello\n", "hello\n")]
        #[case::empty("", "\n")]
        #[case::cyrillic("привіт", "привіт\n")]
        #[tokio::test]
        async fn writes_text_as_one_newline_terminated_line(
            #[case] text: &str,
            #[case] expected: &str,
        ) {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(dir.path(), "cat");

            let out = run_synthesis_via(&binary, GENEROUS_TIMEOUT, &invocation(text))
                .await
                .expect("synthesis");

            assert_eq!(String::from_utf8_lossy(&out), expected);
        }

        #[cfg(unix)]
        #[rstest]
        #[case::defaults(DEFAULT_RATE_WPM, DEFAULT_PITCH, "--stdout -v en-us ")]
        #[case::rate_only(200, DEFAULT_PITCH, "--stdout -v en-us -s 200 ")]
        #[case::pitch_only(DEFAULT_RATE_WPM, 0, "--stdout -v en-us -p 0 ")]
        #[case::rate_and_pitch(88, 99, "--stdout -v en-us -s 88 -p 99 ")]
        #[tokio::test]
        async fn passes_only_non_default_prosody_flags(
            #[case] rate_wpm: u32,
            #[case] pitch_0_99: u32,
            #[case] expected: &str,
        ) {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(dir.path(), "cat > /dev/null; printf '%s ' \"$@\"");
            let call = SynthesisInvocation {
                rate_wpm,
                pitch_0_99,
                ..invocation("hi")
            };

            let out = run_synthesis_via(&binary, GENEROUS_TIMEOUT, &call)
                .await
                .expect("synthesis");

            assert_eq!(String::from_utf8_lossy(&out), expected);
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn reports_engine_stderr_when_engine_fails() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(
                dir.path(),
                "cat > /dev/null; echo unknown voice >&2; exit 1",
            );

            let result = run_synthesis_via(&binary, GENEROUS_TIMEOUT, &invocation("hi")).await;

            assert!(
                matches!(&result, Err(EspeakError::SubprocessFailed(stderr)) if stderr.contains("unknown voice")),
                "{result:?}"
            );
        }

        #[tokio::test]
        async fn returns_io_error_when_binary_cannot_start() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let missing = dir.path().join("no-such-espeak");

            let result = run_synthesis_via(&missing, SHORT_TIMEOUT, &invocation("hi")).await;

            assert!(matches!(result, Err(EspeakError::Io(_))), "{result:?}");
        }

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn returns_timeout_carrying_budget_when_never_finishing() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(dir.path(), BLOCKS_FOREVER);

            let result = run_synthesis_via(&binary, SHORT_TIMEOUT, &invocation("hi")).await;

            assert!(
                matches!(result, Err(EspeakError::Timeout { ms: 50 })),
                "{result:?}"
            );
        }

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn kills_process_when_timing_out() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(dir.path(), BLOCKS_FOREVER);

            let result = run_synthesis_via(&binary, SHORT_TIMEOUT, &invocation("hi")).await;

            assert!(result.is_err(), "{result:?}");
            assert_eq!(live_processes_mentioning(&binary), 0);
        }
    }

    mod listing {
        use super::*;

        #[cfg(unix)]
        #[tokio::test]
        async fn returns_stdout_of_voices_query() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(
                dir.path(),
                "[ \"$1\" = --voices ] || exit 9; printf 'Pty Language Age/Gender VoiceName\\n 5  uk  --/M  Ukrainian\\n'",
            );

            let listing = list_voices_via(&binary, GENEROUS_TIMEOUT)
                .await
                .expect("listing");

            assert_eq!(
                listing,
                "Pty Language Age/Gender VoiceName\n 5  uk  --/M  Ukrainian\n"
            );
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn reports_listing_failed_when_program_exits_with_failure() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(dir.path(), "echo partial; exit 1");

            let result = list_voices_via(&binary, GENEROUS_TIMEOUT).await;

            assert!(
                matches!(&result, Err(EspeakError::VoiceListingFailed(detail)) if detail.contains("--voices")),
                "{result:?}"
            );
        }

        #[tokio::test]
        async fn returns_io_error_when_binary_cannot_start() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let missing = dir.path().join("no-such-espeak");

            let result = list_voices_via(&missing, SHORT_TIMEOUT).await;

            assert!(matches!(result, Err(EspeakError::Io(_))), "{result:?}");
        }

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn returns_timeout_carrying_budget_when_never_finishing() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(dir.path(), BLOCKS_FOREVER);

            let result = list_voices_via(&binary, SHORT_TIMEOUT).await;

            assert!(
                matches!(result, Err(EspeakError::Timeout { ms: 50 })),
                "{result:?}"
            );
        }

        #[cfg(target_os = "linux")]
        #[tokio::test]
        async fn kills_process_when_timing_out() {
            let dir = tempfile::tempdir().expect("tmpdir");
            let binary = fake_espeak(dir.path(), BLOCKS_FOREVER);

            let result = list_voices_via(&binary, SHORT_TIMEOUT).await;

            assert!(result.is_err(), "{result:?}");
            wait_until_no_process_mentions(&binary).await;
        }
    }

    #[cfg(unix)]
    mod version_probe {
        use super::*;

        #[test]
        fn accepts_program_answering_successfully() {
            assert!(check_espeak_version(Path::new("true")).is_ok());
        }

        #[test]
        fn reports_binary_not_found_when_program_is_missing() {
            assert!(matches!(
                check_espeak_version(Path::new("forge-no-such-binary")),
                Err(EspeakError::BinaryNotFound)
            ));
        }

        #[test]
        fn reports_probe_failure_when_version_query_exits_failing() {
            assert!(matches!(
                check_espeak_version(Path::new("false")),
                Err(EspeakError::VersionProbeFailed(detail)) if detail.contains("--version exited")
            ));
        }

        #[test]
        fn reports_probe_failure_when_file_is_not_executable() {
            let not_executable = tempfile::NamedTempFile::new().expect("temp file");

            assert!(matches!(
                check_espeak_version(not_executable.path()),
                Err(EspeakError::VersionProbeFailed(_))
            ));
        }
    }
}
