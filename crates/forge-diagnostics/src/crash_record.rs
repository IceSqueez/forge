use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::crash_hook::CRASH_HOOK_MODULE;
use crate::system_info::IdentityScrubber;

const CRASH_FILE_PREFIX: &str = "crash-";
const CRASH_FILE_EXTENSION: &str = "json";
const PENDING_CRASH_EXTENSION: &str = "json.tmp";
const HANDLED_DIR_NAME: &str = "handled";
const KEPT_HANDLED_CRASHES: usize = 20;
const SUMMARY_MAX_CHARS: usize = 80;
const DETAILS_MESSAGE_MAX_CHARS: usize = 1000;
const UNKNOWN: &str = "unknown";
const PANIC_MACHINERY_FRAMES: [&str; 7] = [
    CRASH_HOOK_MODULE,
    "<alloc::boxed::Box<dyn",
    "std::backtrace",
    "std::panicking::",
    "std::sys::backtrace::",
    "__rustc::",
    "core::panicking::",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashRecord {
    pub message: String,
    pub location: Option<String>,
    pub thread: Option<String>,
    pub backtrace: String,
    pub forge_version: String,
    pub build_commit: String,
    pub occurred_at_utc: String,
    pub process_id: u32,
    pub system_info: Option<String>,
}

impl CrashRecord {
    #[must_use]
    pub(crate) fn scrubbed(self, scrubber: &IdentityScrubber) -> Self {
        Self {
            message: scrubber.scrub(&self.message),
            location: self.location.map(|location| scrubber.scrub(&location)),
            thread: self.thread.map(|thread| scrubber.scrub(&thread)),
            backtrace: scrubber.scrub(&self.backtrace),
            system_info: self.system_info.map(|info| scrubber.scrub(&info)),
            ..self
        }
    }

    pub fn summary(&self) -> String {
        capped(
            self.message.lines().next().unwrap_or_default().trim(),
            SUMMARY_MAX_CHARS,
        )
    }

    pub(crate) fn version_line(&self) -> String {
        format!("v{} ({})", self.forge_version, self.build_commit)
    }

    pub(crate) fn details_text(&self) -> String {
        self.details(&capped(&self.message, DETAILS_MESSAGE_MAX_CHARS))
    }

    fn details(&self, message: &str) -> String {
        [
            format!("Message: {message}"),
            format!("Location: {}", self.location.as_deref().unwrap_or(UNKNOWN)),
            format!("Thread: {}", self.thread.as_deref().unwrap_or(UNKNOWN)),
            format!("Time: {}", self.occurred_at_utc),
        ]
        .join("\n")
    }

    pub fn to_text(&self) -> String {
        let system_info = self.system_info.as_deref().unwrap_or(UNKNOWN);
        format!(
            "forge {}\n\n{}\n\nSystem info at crash time:\n{system_info}\n\nBacktrace:\n{}\n",
            self.version_line(),
            self.details(&self.message),
            self.backtrace
        )
    }
}

fn frame_symbol(line: &str) -> Option<&str> {
    let (index, symbol) = line.trim_start().split_once(": ")?;
    index
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then_some(symbol)
        .filter(|_| !index.is_empty())
}

pub(crate) fn without_panic_machinery(backtrace: &str) -> String {
    let lines: Vec<&str> = backtrace.lines().collect();
    let first_kept_frame = lines.iter().position(|line| {
        frame_symbol(line).is_some_and(|symbol| {
            !PANIC_MACHINERY_FRAMES
                .iter()
                .any(|machinery| symbol.starts_with(machinery))
        })
    });
    match first_kept_frame {
        Some(start) => lines[start..].join("\n"),
        None => backtrace.to_owned(),
    }
}

fn capped(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max_chars).collect();
    cut.push_str("...");
    cut
}

pub(crate) fn crash_file_name(unix_millis: u128, process_id: u32) -> String {
    format!("{CRASH_FILE_PREFIX}{unix_millis:020}-{process_id}.{CRASH_FILE_EXTENSION}")
}

fn is_crash_file_name(name: &str) -> bool {
    name.starts_with(CRASH_FILE_PREFIX)
        && Path::new(name)
            .extension()
            .is_some_and(|extension| extension == CRASH_FILE_EXTENSION)
}

pub(crate) fn write_crash(
    dir: &Path,
    file_name: &str,
    record: &CrashRecord,
) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(file_name);
    let bytes = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
    let pending = path.with_extension(PENDING_CRASH_EXTENSION);
    fs::write(&pending, bytes)?;
    fs::rename(&pending, &path)?;
    Ok(path)
}

fn crash_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter(|entry| is_crash_file_name(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}

fn read_record(path: &Path) -> Option<CrashRecord> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn earlier_process_files(
    dir: &Path,
    current_process_id: u32,
) -> Vec<(PathBuf, Option<CrashRecord>)> {
    crash_files(dir)
        .into_iter()
        .map(|path| {
            let record = read_record(&path);
            (path, record)
        })
        .filter(|(_, record)| {
            record
                .as_ref()
                .is_none_or(|record| record.process_id != current_process_id)
        })
        .collect()
}

pub fn latest_pending_crash(dir: &Path, current_process_id: u32) -> Option<CrashRecord> {
    earlier_process_files(dir, current_process_id)
        .into_iter()
        .rev()
        .find_map(|(_, record)| record)
}

pub fn mark_crashes_handled(dir: &Path, current_process_id: u32) -> io::Result<()> {
    let handled_dir = dir.join(HANDLED_DIR_NAME);
    fs::create_dir_all(&handled_dir)?;
    let mut first_failure = Ok(());
    for (path, _) in earlier_process_files(dir, current_process_id) {
        if let Some(name) = path.file_name() {
            let moved = fs::rename(&path, handled_dir.join(name));
            first_failure = first_failure.and(moved);
        }
    }
    let handled = crash_files(&handled_dir);
    let excess = handled.len().saturating_sub(KEPT_HANDLED_CRASHES);
    for stale in handled.into_iter().take(excess) {
        first_failure = first_failure.and(fs::remove_file(stale));
    }
    first_failure
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use rstest::rstest;

    use super::{
        CrashRecord, capped, crash_file_name, is_crash_file_name, latest_pending_crash,
        mark_crashes_handled, without_panic_machinery, write_crash,
    };
    use crate::system_info::IdentityScrubber;

    const OTHER_PROCESS: u32 = 100;
    const CURRENT_PROCESS: u32 = 999;
    const KEPT_HANDLED: usize = 20;

    fn record(message: &str, process_id: u32) -> CrashRecord {
        CrashRecord {
            message: message.to_owned(),
            location: Some("crates/forge-desktop/src/root.rs:42:9".to_owned()),
            thread: Some("main".to_owned()),
            backtrace: "  10: forge::root::Root::render\n  11: main".to_owned(),
            forge_version: "0.6.2".to_owned(),
            build_commit: "abc1234".to_owned(),
            occurred_at_utc: "2026-10-16T10:00:00Z".to_owned(),
            process_id,
            system_info: Some("OS: Arch Linux".to_owned()),
        }
    }

    fn write(dir: &Path, unix_millis: u128, process_id: u32, message: &str) {
        write_crash(
            dir,
            &crash_file_name(unix_millis, process_id),
            &record(message, process_id),
        )
        .unwrap();
    }

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_type().unwrap().is_file())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    const CAPTURED_BACKTRACE: &str = "   0: std::backtrace_rs::backtrace::libunwind::trace
             at /rustc/abc/library/std/src/../../backtrace/src/backtrace/libunwind.rs:116:5
   1: std::backtrace::Backtrace::force_capture
   2: forge_diagnostics::crash_hook::record_first_crash
   3: forge_diagnostics::crash_hook::install::{{closure}}
   4: <alloc::boxed::Box<dyn core::ops::function::Fn<(&std::panic::PanicHookInfo,)>+Output = ()> as core::ops::function::Fn<Args>>::call
   5: std::panicking::rust_panic_with_hook
   6: std::panicking::begin_panic_handler::{{closure}}
   7: std::sys::backtrace::__rust_end_short_backtrace
   8: __rustc::rust_begin_unwind
   9: core::panicking::panic_fmt
  10: forge::root::Root::render
             at ./crates/forge-desktop/src/root.rs:42:9
  11: std::panicking::try
  12: main";

    fn write_torn(dir: &Path, unix_millis: u128, process_id: u32) {
        fs::write(dir.join(crash_file_name(unix_millis, process_id)), "{ torn").unwrap();
    }

    mod scrubbed {
        use super::*;

        #[test]
        fn redacts_identities_in_every_field() {
            let scrubber = IdentityScrubber::new(["/home/alice".to_owned(), "alicebox".to_owned()]);
            let crash = CrashRecord {
                message: "cannot open /home/alice/.local/share/forge/forge.db".to_owned(),
                location: Some("/home/alice/src/forge/root.rs:1:1".to_owned()),
                thread: Some("alicebox-worker".to_owned()),
                backtrace: "   0: forge::main\n             at /home/alice/src/forge/main.rs:9:5"
                    .to_owned(),
                system_info: Some("Host: ALICEBOX".to_owned()),
                ..record("", OTHER_PROCESS)
            }
            .scrubbed(&scrubber);

            let serialized = serde_json::to_string(&crash).unwrap().to_lowercase();
            assert!(!serialized.contains("alice"), "{serialized}");
        }
    }

    mod summary {
        use super::*;

        #[test]
        fn trims_first_message_line() {
            let crash = record("  index out of bounds  \nsecond line", OTHER_PROCESS);

            assert_eq!(crash.summary(), "index out of bounds");
        }

        #[test]
        fn caps_long_first_line() {
            let crash = record(&"x".repeat(200), OTHER_PROCESS);

            assert_eq!(crash.summary(), format!("{}...", "x".repeat(80)));
        }

        #[test]
        fn empty_when_message_empty() {
            assert_eq!(record("", OTHER_PROCESS).summary(), "");
        }
    }

    mod capped {
        use super::*;

        #[rstest]
        #[case::keeps_text_at_limit("abcd", "abcd")]
        #[case::cuts_one_over_limit("abcde", "abcd...")]
        #[case::keeps_multibyte_text_at_limit("ґґґґ", "ґґґґ")]
        #[case::counts_characters_not_bytes("ґґґґ🎙", "ґґґґ...")]
        fn limits_to_four_characters(#[case] text: &str, #[case] expected: &str) {
            assert_eq!(capped(text, 4), expected);
        }
    }

    mod details_text {
        use super::*;

        #[test]
        fn caps_message() {
            let crash = record(&"m".repeat(1500), OTHER_PROCESS);

            assert!(
                crash
                    .details_text()
                    .contains(&format!("Message: {}...\n", "m".repeat(1000)))
            );
        }

        #[rstest]
        #[case::location("Location: unknown")]
        #[case::thread("Thread: unknown")]
        fn reports_unknown(#[case] expected: &str) {
            let crash = CrashRecord {
                location: None,
                thread: None,
                ..record("boom", OTHER_PROCESS)
            };

            let details = crash.details_text();

            assert!(details.contains(expected), "{details}");
        }
    }

    mod to_text {
        use super::*;

        #[test]
        fn keeps_whole_message() {
            let message = "m".repeat(1500);
            let crash = record(&message, OTHER_PROCESS);

            assert!(crash.to_text().contains(&format!("Message: {message}\n")));
        }

        #[rstest]
        #[case::version("forge v0.6.2 (abc1234)")]
        #[case::crash_time("Time: 2026-10-16T10:00:00Z")]
        #[case::system_info("OS: Arch Linux")]
        #[case::backtrace("  10: forge::root::Root::render\n  11: main")]
        fn carries(#[case] expected: &str) {
            let text = record("boom", OTHER_PROCESS).to_text();

            assert!(text.contains(expected), "missing {expected:?} in {text}");
        }

        #[test]
        fn unknown_without_system_info() {
            let crash = CrashRecord {
                system_info: None,
                ..record("boom", OTHER_PROCESS)
            };

            assert!(
                crash
                    .to_text()
                    .contains("System info at crash time:\nunknown\n")
            );
        }
    }

    mod without_panic_machinery {
        use super::*;

        #[test]
        fn starts_at_first_app_frame() {
            let trimmed = without_panic_machinery(CAPTURED_BACKTRACE);

            assert!(
                trimmed.starts_with("  10: forge::root::Root::render\n"),
                "{trimmed}"
            );
        }

        #[test]
        fn keeps_std_frames_after_app_frame() {
            let trimmed = without_panic_machinery(CAPTURED_BACKTRACE);

            assert!(
                trimmed.ends_with("  11: std::panicking::try\n  12: main"),
                "{trimmed}"
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::disabled("disabled backtrace")]
        #[case::machinery_only(
            "   0: std::panicking::begin_panic\n   1: core::panicking::panic_fmt"
        )]
        fn returns_input_without_app_frame(#[case] backtrace: &str) {
            assert_eq!(without_panic_machinery(backtrace), backtrace);
        }
    }

    mod crash_file_name {
        use super::*;

        #[test]
        fn sorts_in_time_order() {
            assert!(crash_file_name(9, 7) < crash_file_name(10, 7));
        }
    }

    mod is_crash_file_name {
        use super::*;

        #[test]
        fn accepts_generated_name() {
            assert!(is_crash_file_name(&crash_file_name(1_760_000_000_000, 42)));
        }

        #[rstest]
        #[case::txt("crash-00000000000000000001-2.txt")]
        #[case::tmp("crash-00000000000000000001-2.json.tmp")]
        #[case::no_extension("crash-00000000000000000001-2")]
        #[case::capitalised("Crash-00000000000000000001-2.json")]
        #[case::report_prefix("report-00000000000000000001-2.json")]
        #[case::other_json("forge.json")]
        fn rejects(#[case] name: &str) {
            assert!(!is_crash_file_name(name));
        }
    }

    mod latest_pending_crash {
        use super::*;

        #[test]
        fn none_for_missing_directory() {
            let temp = tempfile::tempdir().unwrap();

            assert!(latest_pending_crash(&temp.path().join("crashes"), CURRENT_PROCESS).is_none());
        }

        #[test]
        fn returns_newest_earlier_crash() {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path().join("crashes");
            write(&dir, 10, OTHER_PROCESS, "older");
            write(&dir, 9, OTHER_PROCESS + 1, "oldest");
            write(&dir, 11, OTHER_PROCESS + 2, "newest");

            let pending = latest_pending_crash(&dir, CURRENT_PROCESS).unwrap();

            assert_eq!(pending, record("newest", OTHER_PROCESS + 2));
        }

        #[test]
        fn skips_running_process() {
            let temp = tempfile::tempdir().unwrap();
            write(temp.path(), 1, OTHER_PROCESS, "previous run");
            write(temp.path(), 2, CURRENT_PROCESS, "this run");

            let pending = latest_pending_crash(temp.path(), CURRENT_PROCESS).unwrap();

            assert_eq!(pending.message, "previous run");
        }

        #[test]
        fn none_when_only_running_process_crashed() {
            let temp = tempfile::tempdir().unwrap();
            write(temp.path(), 1, CURRENT_PROCESS, "this run");

            assert!(latest_pending_crash(temp.path(), CURRENT_PROCESS).is_none());
        }

        #[test]
        fn ignores_foreign_files() {
            let temp = tempfile::tempdir().unwrap();
            write_crash(temp.path(), "notes.json", &record("stray", OTHER_PROCESS)).unwrap();

            assert!(latest_pending_crash(temp.path(), CURRENT_PROCESS).is_none());
        }

        #[test]
        fn skips_unreadable_newer_crash() {
            let temp = tempfile::tempdir().unwrap();
            write(temp.path(), 1, OTHER_PROCESS, "readable");
            write_torn(temp.path(), 2, OTHER_PROCESS);

            let pending = latest_pending_crash(temp.path(), CURRENT_PROCESS).unwrap();

            assert_eq!(pending.message, "readable");
        }

        #[test]
        fn ignores_torn_tmp_write() {
            let temp = tempfile::tempdir().unwrap();
            fs::write(
                temp.path()
                    .join(format!("{}.tmp", crash_file_name(1, OTHER_PROCESS))),
                "{ torn",
            )
            .unwrap();

            assert!(latest_pending_crash(temp.path(), CURRENT_PROCESS).is_none());
        }
    }

    mod write_crash {
        use super::*;

        fn blocked_rewrite(dir: &Path) -> std::io::Result<std::path::PathBuf> {
            write(dir, 1, OTHER_PROCESS, "the first record");
            let name = crash_file_name(1, OTHER_PROCESS);
            fs::create_dir(dir.join(format!("{name}.tmp"))).unwrap();
            write_crash(dir, &name, &record("replacement", OTHER_PROCESS))
        }

        #[test]
        fn returns_error_when_staging_blocked() {
            let temp = tempfile::tempdir().unwrap();

            assert!(blocked_rewrite(temp.path()).is_err());
        }

        #[test]
        fn failure_keeps_existing_record() {
            let temp = tempfile::tempdir().unwrap();

            blocked_rewrite(temp.path()).unwrap_err();

            let kept = latest_pending_crash(temp.path(), CURRENT_PROCESS).unwrap();
            assert_eq!(kept.message, "the first record");
        }
    }

    mod mark_crashes_handled {
        use super::*;

        fn marked_with_running_crash(dir: &Path) {
            write(dir, 1, OTHER_PROCESS, "previous run");
            write_torn(dir, 2, OTHER_PROCESS);
            write(dir, 3, CURRENT_PROCESS, "this run");
            mark_crashes_handled(dir, CURRENT_PROCESS).unwrap();
        }

        fn with_unmovable_crash(dir: &Path) -> std::io::Result<()> {
            write(dir, 1, OTHER_PROCESS, "blocked");
            write(dir, 2, OTHER_PROCESS, "movable");
            let blocker = dir.join("handled").join(crash_file_name(1, OTHER_PROCESS));
            fs::create_dir_all(blocker.join("occupied")).unwrap();
            mark_crashes_handled(dir, CURRENT_PROCESS)
        }

        #[test]
        fn moves_earlier_crashes() {
            let temp = tempfile::tempdir().unwrap();

            marked_with_running_crash(temp.path());

            assert_eq!(
                file_names(&temp.path().join("handled")),
                vec![
                    crash_file_name(1, OTHER_PROCESS),
                    crash_file_name(2, OTHER_PROCESS)
                ]
            );
        }

        #[test]
        fn keeps_running_process_crash() {
            let temp = tempfile::tempdir().unwrap();

            marked_with_running_crash(temp.path());

            assert_eq!(
                file_names(temp.path()),
                vec![crash_file_name(3, CURRENT_PROCESS)]
            );
        }

        #[test]
        fn reports_error_for_unmovable_crash() {
            let temp = tempfile::tempdir().unwrap();

            assert!(with_unmovable_crash(temp.path()).is_err());
        }

        #[test]
        fn continues_past_unmovable_crash() {
            let temp = tempfile::tempdir().unwrap();

            with_unmovable_crash(temp.path()).unwrap_err();

            assert_eq!(
                (
                    file_names(temp.path()),
                    file_names(&temp.path().join("handled")),
                ),
                (
                    vec![crash_file_name(1, OTHER_PROCESS)],
                    vec![crash_file_name(2, OTHER_PROCESS)],
                )
            );
        }

        mod prune {
            use super::*;

            #[test]
            fn keeps_all_at_limit() {
                let temp = tempfile::tempdir().unwrap();
                let handled = temp.path().join("handled");
                for millis in 1..KEPT_HANDLED as u128 {
                    write(&handled, millis, OTHER_PROCESS, "handled");
                }
                write(temp.path(), KEPT_HANDLED as u128, OTHER_PROCESS, "pending");

                mark_crashes_handled(temp.path(), CURRENT_PROCESS).unwrap();

                assert_eq!(file_names(&handled).len(), KEPT_HANDLED);
            }

            #[test]
            fn drops_oldest_over_limit() {
                let temp = tempfile::tempdir().unwrap();
                let handled = temp.path().join("handled");
                for millis in 1..=KEPT_HANDLED as u128 {
                    write(&handled, millis, OTHER_PROCESS, "handled");
                }
                write(temp.path(), 100, OTHER_PROCESS, "pending");

                mark_crashes_handled(temp.path(), CURRENT_PROCESS).unwrap();

                let mut expected: Vec<String> = (2..=KEPT_HANDLED as u128)
                    .map(|millis| crash_file_name(millis, OTHER_PROCESS))
                    .collect();
                expected.push(crash_file_name(100, OTHER_PROCESS));
                assert_eq!(file_names(&handled), expected);
            }
        }
    }
}
