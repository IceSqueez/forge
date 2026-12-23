use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use time::OffsetDateTime;
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::{self, MakeWriter};
use tracing_subscriber::registry::LookupSpan;

use crate::diagnostics::log_scrub::scrub;

pub(crate) const LOG_PREFIX: &str = "forge.log";

#[derive(Debug, thiserror::Error)]
pub(crate) enum LogArchiveError {
    #[error(transparent)]
    File(#[from] io::Error),
}

pub(crate) fn file_layer<S, W>(writer: W) -> impl Layer<S>
where
    S: Subscriber + for<'span> LookupSpan<'span>,
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
}

pub(crate) fn line_target(line: &str) -> Option<&str> {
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
pub(crate) struct Corpus {
    pub(crate) text: String,
    pub(crate) elided_bytes: u64,
    pub(crate) files_kept: usize,
}

pub(crate) fn corpus(dir: &Path, budget: usize) -> Result<Corpus, LogArchiveError> {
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
    Ok(Corpus {
        files_kept: blocks.len(),
        text: blocks.concat(),
        elided_bytes,
    })
}

pub(crate) fn line_start_at_or_after(text: &str, from: usize) -> usize {
    let mut idx = from.min(text.len());
    while idx < text.len() && !text.is_char_boundary(idx) {
        idx += 1;
    }
    match text[idx..].find('\n') {
        Some(offset) => idx + offset + 1,
        None => text.len(),
    }
}

pub(crate) fn clear(dir: &Path) -> Result<(), LogArchiveError> {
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
        .is_some_and(|name| name.starts_with(LOG_PREFIX))
}

fn active_file_name() -> String {
    let today = OffsetDateTime::now_utc().date();
    format!(
        "{LOG_PREFIX}.{:04}-{:02}-{:02}",
        today.year(),
        u8::from(today.month()),
        today.day(),
    )
}
