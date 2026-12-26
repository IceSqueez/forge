mod crash_hook;
mod crash_record;
mod issue_link;
mod log_archive;
mod log_level;
mod log_scrub;
mod log_tail;
mod system_info;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(debug_assertions)]
pub use crash_hook::panic_if_requested;
pub use crash_hook::{install_crash_hook, remember_system_info, snapshot_system_info};
pub use crash_record::{CrashRecord, latest_pending_crash, mark_crashes_handled};
pub use issue_link::{
    CRASH_REPORT_FILE_NAME, ISSUE_URL_MAX_BYTES, IssueForm, SYSTEM_INFO_FILE_NAME,
};
pub use log_archive::{
    LOG_FILE_PREFIX, LogArchiveError, LogCorpus, clear_log_archive, line_start_at_or_after,
    log_corpus, log_file_layer, log_line_target,
};
pub use log_level::{
    SELECTABLE_LOG_LEVELS, apply_log_level, default_log_filter, log_level_env_overridden,
    reloadable_log_filter,
};
pub use log_scrub::{ScrubbingMakeWriter, ScrubbingWriter, scrubbed_writer};
pub use log_tail::{LogLine, LogTail, LogTailLayer};
pub use system_info::{
    AudioOutputs, DisplaySize, GpuFacts, HostFacts, IdentityScrubber, InfoField, SpeechOutput,
    SystemInfo, WindowFacts, format_bytes,
};
