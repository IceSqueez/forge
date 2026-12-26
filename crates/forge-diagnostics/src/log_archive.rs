use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use time::OffsetDateTime;
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::{self, MakeWriter};
use tracing_subscriber::registry::LookupSpan;

use crate::log_scrub::scrub;

pub const LOG_FILE_PREFIX: &str = "forge.log";

#[derive(Debug, thiserror::Error)]
pub enum LogArchiveError {
    #[error(transparent)]
    File(#[from] io::Error),
}

pub fn log_file_layer<S, W>(writer: W) -> impl Layer<S>
where
    S: Subscriber + for<'span> LookupSpan<'span>,
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
}

pub fn log_line_target(line: &str) -> Option<&str> {
    let mut fields = line.split_whitespace();
    fields.next()?;
    fields.next()?;
    fields.next()?.strip_suffix(':')
}

fn files(dir: &Path) -> Result<Vec<PathBuf>, LogArchiveError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };

    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_log_file(path))
        .collect();
    paths.sort();
    Ok(paths)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogCorpus {
    pub text: String,
    pub elided_bytes: u64,
    pub files_kept: usize,
}

pub fn log_corpus(dir: &Path, budget: usize) -> Result<LogCorpus, LogArchiveError> {
    let mut remaining = budget;
    let mut elided_bytes = 0u64;
    let mut blocks: Vec<String> = Vec::new();

    for path in files(dir)?.iter().rev() {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let header = format!("\n---- {} ----\n", name.to_string_lossy());

        if remaining <= header.len() {
            elided_bytes += fs::metadata(path).map_or(0, |metadata| metadata.len());
            continue;
        }

        let body = match fs::read_to_string(path) {
            Ok(text) => scrub(&text).into_owned(),
            Err(e) => format!("<unreadable: {e}>\n"),
        };
        let room = remaining - header.len();
        if body.len() <= room {
            remaining -= header.len() + body.len();
            blocks.push(header + body.as_str());
        } else {
            let start = line_start_at_or_after(&body, body.len() - room);
            elided_bytes += start as u64;
            remaining = 0;
            blocks.push(header + &body[start..]);
        }
    }

    blocks.reverse();
    Ok(LogCorpus {
        files_kept: blocks.len(),
        text: blocks.concat(),
        elided_bytes,
    })
}

pub fn line_start_at_or_after(text: &str, from: usize) -> usize {
    let mut idx = from.min(text.len());
    while idx < text.len() && !text.is_char_boundary(idx) {
        idx += 1;
    }
    match text[idx..].find('\n') {
        Some(offset) => idx + offset + 1,
        None => text.len(),
    }
}

pub fn clear_log_archive(dir: &Path) -> Result<(), LogArchiveError> {
    let active = active_file_name();
    for path in files(dir)? {
        if path.file_name().and_then(|name| name.to_str()) == Some(active.as_str()) {
            OpenOptions::new().write(true).truncate(true).open(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn is_log_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(LOG_FILE_PREFIX))
}

fn active_file_name() -> String {
    let today = OffsetDateTime::now_utc().date();
    format!(
        "{LOG_FILE_PREFIX}.{:04}-{:02}-{:02}",
        today.year(),
        u8::from(today.month()),
        today.day(),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "forge_qa_logs_{tag}_{}_{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::remove_dir_all(&path).ok();
            fs::create_dir_all(&path).expect("create scratch dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn write(&self, name: &str, contents: &[u8]) {
            fs::write(self.0.join(name), contents).expect("write fixture file");
        }

        fn absent_child(&self) -> PathBuf {
            self.0.join("no-such-subdir")
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn file_names(dir: &Path) -> Vec<String> {
        files(dir)
            .expect("list log files")
            .into_iter()
            .map(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .expect("fixture names are utf-8")
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn files_lists_only_forge_log_regular_files_oldest_first() {
        let dir = ScratchDir::new("files");
        dir.write("forge.log.2026-08-01", b"newest");
        dir.write("other.txt", b"unrelated");
        dir.write("forge.log", b"undated");
        dir.write("app.log", b"a foreign log");
        dir.write("forge.log.2026-01-05", b"oldest");
        fs::create_dir(dir.path().join("forge.log.archive")).expect("create decoy directory");

        assert_eq!(
            file_names(dir.path()),
            vec![
                "forge.log".to_owned(),
                "forge.log.2026-01-05".to_owned(),
                "forge.log.2026-08-01".to_owned(),
            ],
        );
    }

    #[test]
    fn files_is_empty_for_a_missing_or_empty_directory() {
        let dir = ScratchDir::new("empty");

        for probe in [dir.path().to_owned(), dir.absent_child()] {
            assert_eq!(
                files(&probe).expect("listing must not fail"),
                Vec::<PathBuf>::new(),
                "probe {}",
                probe.display(),
            );
        }
    }

    #[test]
    fn corpus_attributes_each_log_file_to_its_name_oldest_first() {
        let dir = ScratchDir::new("bundle");
        dir.write("forge.log.2026-08-01", b"newest-marker");
        dir.write("forge.log.2026-01-05", b"oldest-marker");
        dir.write("other.txt", b"unrelated-marker");

        let out = log_corpus(dir.path(), usize::MAX).expect("corpus").text;
        let at = |needle: &str| {
            out.find(needle)
                .unwrap_or_else(|| panic!("missing {needle}"))
        };

        assert!(
            at("forge.log.2026-01-05") < at("oldest-marker")
                && at("oldest-marker") < at("forge.log.2026-08-01")
                && at("forge.log.2026-08-01") < at("newest-marker"),
            "each file's name must precede its own contents, oldest first:\n{out}",
        );
        assert!(
            !out.contains("unrelated-marker"),
            "a non-log file must not be pulled into the corpus:\n{out}",
        );
    }

    #[test]
    fn corpus_names_each_file_without_disclosing_the_directory_holding_it() {
        let dir = ScratchDir::new("nova_the_broadcaster");
        dir.write("forge.log.2026-08-01", b"body\n");

        let out = log_corpus(dir.path(), usize::MAX).expect("corpus").text;

        assert!(
            out.contains("forge.log.2026-08-01"),
            "the file name still attributes its lines:\n{out}",
        );
        assert!(
            !out.contains("nova_the_broadcaster"),
            "the enclosing directory reached the corpus:\n{out}",
        );
    }

    #[test]
    fn corpus_marks_an_unreadable_file_inline_and_keeps_the_remaining_ones() {
        let dir = ScratchDir::new("unreadable");
        dir.write("forge.log.2026-01-05", &[0xff, 0xfe, 0x00, 0xff]);
        dir.write("forge.log.2026-08-01", b"still-included");

        let out = log_corpus(dir.path(), usize::MAX)
            .expect("an unreadable file must not fail the whole corpus")
            .text;

        assert!(out.contains("<unreadable:"), "no inline marker:\n{out}");
        assert!(
            out.contains("still-included"),
            "the readable file must survive an unreadable neighbour:\n{out}",
        );
    }

    #[test]
    fn corpus_of_a_missing_directory_matches_the_corpus_of_an_empty_one() {
        let dir = ScratchDir::new("bundle_missing");

        assert_eq!(
            log_corpus(&dir.absent_child(), usize::MAX)
                .expect("a missing log directory is not an error"),
            log_corpus(dir.path(), usize::MAX).expect("corpus of an empty directory"),
        );
    }

    fn framing_len(dir: &ScratchDir, bodies: usize) -> usize {
        log_corpus(dir.path(), usize::MAX)
            .expect("corpus")
            .text
            .len()
            - bodies
    }

    #[test]
    fn corpus_fills_the_budget_from_the_newest_file_backwards() {
        let dir = ScratchDir::new("budget_newest");
        let old = "old-line\n";
        let new = "new-line\n";
        dir.write("forge.log.2026-01-05", old.as_bytes());
        dir.write("forge.log.2026-08-01", new.as_bytes());
        let framing = framing_len(&dir, old.len() + new.len());

        let out = log_corpus(dir.path(), framing + new.len()).expect("corpus");

        assert!(
            out.text.contains("new-line"),
            "newest body dropped:\n{out:?}"
        );
        assert!(
            !out.text.contains("old-line"),
            "the oldest body must be the one left out:\n{out:?}",
        );
        assert_eq!(out.files_kept, 1);
        assert_eq!(out.elided_bytes, old.len() as u64);
    }

    const OLD_LINES: &str = "WARN hyper at /home/bob/.cargo/registry/src/a/conn.rs:1 log.line=3\nINFO forge token=abcdef123456 ok\n";
    const SCRUBBED_LINES: &str =
        "WARN hyper at <dependency>\nINFO forge token=<redacted:token> ok\n";

    #[test]
    fn corpus_scrubs_a_file_written_before_the_current_rules_line_by_line() {
        let dir = ScratchDir::new("scrubbed");
        dir.write("forge.log.2026-01-05", OLD_LINES.as_bytes());

        let out = log_corpus(dir.path(), usize::MAX).expect("corpus");

        assert!(
            out.text.ends_with(SCRUBBED_LINES),
            "unscrubbed body:\n{}",
            out.text,
        );
    }

    #[test]
    fn corpus_measures_the_budget_on_the_scrubbed_text() {
        let dir = ScratchDir::new("scrubbed_budget");
        dir.write("forge.log.2026-01-05", OLD_LINES.as_bytes());
        let budget = framing_len(&dir, SCRUBBED_LINES.len()) + SCRUBBED_LINES.len();

        let out = log_corpus(dir.path(), budget).expect("corpus");

        assert_eq!(out.elided_bytes, 0, "{out:?}");
        assert!(out.text.ends_with(SCRUBBED_LINES), "{out:?}");
    }

    #[test]
    fn corpus_cuts_a_partial_file_on_a_line_start_past_a_multibyte_character() {
        let dir = ScratchDir::new("budget_multibyte");
        let body = "a\nПривіт\nz\n";
        dir.write("forge.log.2026-08-01", body.as_bytes());
        let framing = framing_len(&dir, body.len());

        let out = log_corpus(dir.path(), framing + 12).expect("corpus");

        assert!(out.text.ends_with("z\n"), "tail lost:\n{out:?}");
        assert!(
            !out.text.contains('П') && !out.text.contains('и'),
            "a partially-cut line survived:\n{out:?}",
        );
        assert_eq!(
            out.elided_bytes,
            (body.len() - "z\n".len()) as u64,
            "elided bytes must count everything before the surviving line",
        );
        assert_eq!(out.files_kept, 1);
    }

    #[test]
    fn corpus_of_a_budget_too_small_for_any_framing_keeps_no_file() {
        let dir = ScratchDir::new("budget_zero");
        dir.write("forge.log.2026-08-01", b"body\n");

        let out = log_corpus(dir.path(), 0).expect("corpus");

        assert_eq!(out.text, "");
        assert_eq!(out.files_kept, 0);
        assert_eq!(out.elided_bytes, 5);
    }

    #[cfg(unix)]
    fn deny_reads(path: &Path) {
        use std::os::unix::fs::PermissionsExt;

        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).expect("deny reads");
    }

    #[cfg(not(unix))]
    fn deny_reads(_: &Path) {}

    #[test]
    fn corpus_counts_a_file_past_the_budget_from_its_metadata_without_reading_it() {
        let dir = ScratchDir::new("budget_metadata");
        let newest = "new-line\n";
        dir.write("forge.log.2026-08-01", newest.as_bytes());
        let budget = framing_len(&dir, newest.len()) + newest.len();
        let skipped = "forge.log.2026-01-05";
        let undecodable = [0xff_u8; 4096];
        dir.write(skipped, &undecodable);
        deny_reads(&dir.path().join(skipped));

        let out = log_corpus(dir.path(), budget).expect("corpus");

        assert_eq!(out.elided_bytes, undecodable.len() as u64);
        assert_eq!(out.files_kept, 1);
    }

    #[test]
    fn clear_truncates_the_active_log_and_deletes_the_rotated_ones() {
        let (dir, active) = loop {
            let dir = ScratchDir::new("clear_logs");
            let active = active_file_name();
            dir.write(&active, b"today's entries");
            dir.write("forge.log.2026-01-05", b"rotated");
            dir.write("forge.log", b"undated");

            clear_log_archive(dir.path()).expect("clear");
            if active_file_name() == active {
                break (dir, active);
            }
        };

        assert_eq!(
            fs::read_to_string(dir.path().join(&active)).expect(
                "the appender still holds the active log open - it must be truncated, not unlinked"
            ),
            "",
        );
        assert_eq!(file_names(dir.path()), vec![active]);
    }

    #[test]
    fn clear_leaves_files_outside_the_forge_log_family_untouched() {
        let dir = ScratchDir::new("clear_foreign");
        dir.write("app.log", b"a foreign log");
        dir.write("other.txt", b"unrelated");

        clear_log_archive(dir.path()).expect("clear");

        for name in ["app.log", "other.txt"] {
            assert!(
                fs::read(dir.path().join(name)).is_ok(),
                "{name} was removed by clear",
            );
        }
    }

    #[test]
    fn clear_on_a_missing_directory_succeeds() {
        let dir = ScratchDir::new("clear_missing");

        assert!(clear_log_archive(&dir.absent_child()).is_ok());
    }

    #[derive(Clone, Default)]
    struct CapturedLines(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for CapturedLines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn line_target_reads_what_the_production_file_layer_writes() {
        const TARGET: &str = "forge::probe";
        forge_test_support::install_tracing_interest_floor();
        let captured = CapturedLines::default();
        let writer = captured.clone();
        let subscriber =
            tracing_subscriber::registry().with(log_file_layer(move || writer.clone()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            tracing::info!(target: TARGET, message = "from a script");
        });

        let bytes = captured.0.lock().unwrap().clone();
        let text = String::from_utf8(bytes).unwrap();
        let line = text.lines().next().expect("the layer wrote one line");
        assert_eq!(log_line_target(line), Some(TARGET), "line {line:?}");
    }
}
