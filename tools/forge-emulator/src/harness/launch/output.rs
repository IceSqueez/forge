use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::sync::watch;

use super::signals::{BootStop, boot_stop, strip_ansi};
use crate::EmulatorError;

const RETAINED_LINES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputLine {
    pub stream: OutputStream,
    pub text: String,
}

#[derive(Clone)]
pub struct CapturedOutput {
    inner: Arc<Mutex<Captured>>,
    changes: Arc<watch::Sender<u64>>,
}

struct Captured {
    capacity: usize,
    lines: VecDeque<OutputLine>,
    dropped: u64,
    boot_stop: Option<(BootStop, String)>,
}

impl CapturedOutput {
    pub(crate) fn new() -> Self {
        Self::with_capacity(RETAINED_LINES)
    }

    fn with_capacity(capacity: usize) -> Self {
        let (changes, _) = watch::channel(0);
        Self {
            inner: Arc::new(Mutex::new(Captured {
                capacity,
                lines: VecDeque::new(),
                dropped: 0,
                boot_stop: None,
            })),
            changes: Arc::new(changes),
        }
    }

    pub fn lines(&self) -> Vec<OutputLine> {
        self.lock().lines.iter().cloned().collect()
    }

    pub fn dropped(&self) -> u64 {
        self.lock().dropped
    }

    pub fn tail(&self, stream: OutputStream, count: usize) -> Vec<String> {
        let captured = self.lock();
        let mut tail: Vec<String> = captured
            .lines
            .iter()
            .rev()
            .filter(|line| line.stream == stream)
            .take(count)
            .map(|line| line.text.clone())
            .collect();
        tail.reverse();
        tail
    }

    pub async fn wait_for<T>(
        &self,
        what: &str,
        timeout: Duration,
        mut probe: impl FnMut(&[OutputLine]) -> Option<T>,
    ) -> Result<T, EmulatorError> {
        let mut changes = self.changes.subscribe();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let found = {
                let mut captured = self.lock();
                probe(captured.lines.make_contiguous())
            };
            if let Some(found) = found {
                return Ok(found);
            }
            if !matches!(
                tokio::time::timeout_at(deadline, changes.changed()).await,
                Ok(Ok(()))
            ) {
                return Err(EmulatorError::WaitTimeout {
                    what: what.to_owned(),
                });
            }
        }
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) fn boot_stop(&self) -> Option<(BootStop, String)> {
        self.lock().boot_stop.clone()
    }

    pub(crate) fn has_boot_stop(&self) -> bool {
        self.lock().boot_stop.is_some()
    }

    pub(crate) fn push(&self, stream: OutputStream, raw: &str) {
        let text = strip_ansi(raw.trim_end_matches(['\n', '\r']));
        {
            let mut captured = self.lock();
            if captured.boot_stop.is_none()
                && let Some(stop) = boot_stop(&text)
            {
                captured.boot_stop = Some((stop, text.clone()));
            }
            if captured.lines.len() == captured.capacity {
                captured.lines.pop_front();
                captured.dropped += 1;
            }
            captured.lines.push_back(OutputLine { stream, text });
        }
        self.changes.send_modify(|generation| *generation += 1);
    }

    pub(crate) async fn capture(self, stream: OutputStream, pipe: impl AsyncRead + Unpin) {
        let mut reader = BufReader::new(pipe);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(_) => self.push(stream, &String::from_utf8_lossy(&buffer)),
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Captured> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn texts(output: &CapturedOutput) -> Vec<String> {
        output.lines().into_iter().map(|line| line.text).collect()
    }

    mod capacity {
        use super::*;

        #[rstest]
        #[case::at_capacity(&["a", "b", "c"], &["a", "b", "c"], 0)]
        #[case::one_over(&["a", "b", "c", "d"], &["b", "c", "d"], 1)]
        fn keeps_lines(#[case] pushed: &[&str], #[case] kept: &[&str], #[case] dropped: u64) {
            let output = CapturedOutput::with_capacity(3);
            for text in pushed {
                output.push(OutputStream::Stdout, text);
            }
            assert_eq!(texts(&output), kept);
            assert_eq!(output.dropped(), dropped);
        }
    }

    mod tail {
        use super::*;

        #[test]
        fn is_per_stream_in_arrival_order() {
            let output = CapturedOutput::new();
            for (stream, text) in [
                (OutputStream::Stderr, "e1"),
                (OutputStream::Stdout, "o1"),
                (OutputStream::Stderr, "e2"),
                (OutputStream::Stderr, "e3"),
            ] {
                output.push(stream, text);
            }
            assert_eq!(output.tail(OutputStream::Stderr, 2), ["e2", "e3"]);
            assert_eq!(output.tail(OutputStream::Stdout, 5), ["o1"]);
        }
    }

    mod signals {
        use super::*;

        #[test]
        fn classifies_coloured_bind_failure_as_taken_port() {
            let output = CapturedOutput::new();
            output.push(
                OutputStream::Stdout,
                "\u{1b}[2m2026-10-28T10:00:00.468045Z\u{1b}[0m \u{1b}[31mERROR\u{1b}[0m server failed to start, leaving it off \u{1b}[3msignal\u{1b}[0m\u{1b}[2m=\u{1b}[0mserver_bind \u{1b}[3moutcome\u{1b}[0m\u{1b}[2m=\u{1b}[0mfailed \u{1b}[3mcause\u{1b}[0m\u{1b}[2m=\u{1b}[0maddress_unavailable \u{1b}[3maddr\u{1b}[0m\u{1b}[2m=\u{1b}[0m127.0.0.1:40647 \u{1b}[3mport\u{1b}[0m\u{1b}[2m=\u{1b}[0m40647 \u{1b}[3merror\u{1b}[0m\u{1b}[2m=\u{1b}[0mcould not bind to 127.0.0.1:40647: Address already in use (os error 98)\n",
            );
            assert_eq!(
                output.boot_stop().map(|(stop, _)| stop),
                Some(BootStop::ServerPortTaken)
            );
        }

        #[test]
        fn remembers_first_boot_stop_after_its_line_is_evicted() {
            let refusal = "ERROR platform endpoint override refused; exiting signal=startup_refused outcome=endpoint_override_refused variable=FORGE_TWITCH_API_BASE_URL error=endpoint override FORGE_TWITCH_API_BASE_URL refused: malformed";
            let output = CapturedOutput::with_capacity(1);
            output.push(
                OutputStream::Stdout,
                &format!("\u{1b}[31m{refusal}\u{1b}[0m\r\n"),
            );
            output.push(
                OutputStream::Stdout,
                "ERROR boot failed signal=readiness outcome=failed failure=retry",
            );
            assert_eq!(
                output.boot_stop(),
                Some((
                    BootStop::EndpointOverrideRefused {
                        variable: "FORGE_TWITCH_API_BASE_URL".to_owned()
                    },
                    refusal.to_owned()
                ))
            );
        }
    }

    mod capture {
        use super::*;

        async fn captured(pipe: &'static [u8]) -> Vec<String> {
            let output = CapturedOutput::new();
            output.clone().capture(OutputStream::Stderr, pipe).await;
            texts(&output)
        }

        #[tokio::test]
        async fn splits_lines() {
            assert_eq!(
                captured(b"first\r\nsecond\nunterminated").await,
                ["first", "second", "unterminated"]
            );
        }

        #[tokio::test]
        async fn keeps_lines_with_invalid_utf8() {
            assert_eq!(captured(b"bad \xff byte\n").await, ["bad \u{fffd} byte"]);
        }
    }

    mod wait_for {
        use super::*;

        #[tokio::test]
        async fn wakes_on_line_pushed_while_parked() {
            let output = CapturedOutput::new();
            let pusher = output.clone();
            let waiter = tokio::spawn(async move {
                output
                    .wait_for("ready line", Duration::from_secs(10), |lines| {
                        lines.iter().position(|line| line.text == "ready")
                    })
                    .await
            });
            tokio::task::yield_now().await;
            pusher.push(OutputStream::Stdout, "noise");
            pusher.push(OutputStream::Stdout, "ready");
            assert_eq!(waiter.await.unwrap().unwrap(), 1);
        }

        #[tokio::test]
        async fn times_out_when_no_line_matches() {
            let output = CapturedOutput::new();
            output.push(OutputStream::Stdout, "noise");
            let outcome = output
                .wait_for("absent line", Duration::from_millis(20), |lines| {
                    lines.iter().find(|line| line.text == "absent").map(drop)
                })
                .await;
            assert!(
                matches!(outcome, Err(EmulatorError::WaitTimeout { what }) if what == "absent line")
            );
        }
    }
}
