use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use crate::diagnostics::crash_record::CrashRecord;

pub(crate) const ISSUE_URL_MAX_BYTES: usize = 8 * 1024;
const CRASH_TEMPLATE: &str = "crash.yml";
const BUG_TEMPLATE: &str = "bug_report.yml";
pub(crate) const FIELD_VERSION: &str = "version";
const FIELD_CRASH: &str = "crash";
const FIELD_SYSTEM_INFO: &str = "system-info";
const FIELD_BACKTRACE: &str = "backtrace";
pub(crate) const CRASH_REPORT_FILE_NAME: &str = "crash.txt";
pub(crate) const SYSTEM_INFO_FILE_NAME: &str = "system-info.txt";

const CRASH_TITLE_PREFIX: &str = "Crash: ";
const TRIM_ORDER: [(&str, &str); 2] = [
    (FIELD_SYSTEM_INFO, SYSTEM_INFO_FILE_NAME),
    (FIELD_CRASH, CRASH_REPORT_FILE_NAME),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IssueField {
    pub(crate) id: &'static str,
    pub(crate) value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IssueForm {
    template: &'static str,
    title: Option<String>,
    pub(crate) fields: Vec<IssueField>,
}

impl IssueForm {
    pub(crate) fn crash(record: &CrashRecord, system_info: &str) -> Self {
        Self {
            template: CRASH_TEMPLATE,
            title: Some(format!("{CRASH_TITLE_PREFIX}{}", record.summary())),
            fields: vec![
                IssueField {
                    id: FIELD_VERSION,
                    value: record.version_line(),
                },
                IssueField {
                    id: FIELD_CRASH,
                    value: record.details_text(),
                },
                IssueField {
                    id: FIELD_SYSTEM_INFO,
                    value: system_info.to_owned(),
                },
                IssueField {
                    id: FIELD_BACKTRACE,
                    value: record.backtrace.clone(),
                },
            ],
        }
    }

    pub(crate) fn problem(version_line: String, system_info: &str) -> Self {
        Self {
            template: BUG_TEMPLATE,
            title: None,
            fields: vec![
                IssueField {
                    id: FIELD_VERSION,
                    value: version_line,
                },
                IssueField {
                    id: FIELD_SYSTEM_INFO,
                    value: system_info.to_owned(),
                },
            ],
        }
    }

    pub(crate) fn url(&self, repo_url: &str) -> String {
        let mut url = format!(
            "{}/issues/new?template={}",
            repo_url.trim_end_matches('/'),
            encode(self.template)
        );
        if let Some(title) = &self.title {
            url.push_str("&title=");
            url.push_str(&encode(title));
        }
        for field in &self.fields {
            url.push('&');
            url.push_str(&encode(field.id));
            url.push('=');
            url.push_str(&encode(&field.value));
        }
        url
    }

    #[must_use]
    pub(crate) fn fitted(self, repo_url: &str, max_bytes: usize) -> Self {
        let mut form = self.with_fitted_backtrace(repo_url, max_bytes);
        for (id, full_text_file) in TRIM_ORDER {
            let url_len = form.url(repo_url).len();
            if url_len <= max_bytes {
                break;
            }
            if let Some(field) = form.fields.iter_mut().find(|field| field.id == id) {
                trim_to_free(&mut field.value, url_len - max_bytes, full_text_file);
            }
        }
        form
    }

    fn with_fitted_backtrace(self, repo_url: &str, max_bytes: usize) -> Self {
        if self.url(repo_url).len() <= max_bytes {
            return self;
        }
        let Some(index) = self
            .fields
            .iter()
            .position(|field| field.id == FIELD_BACKTRACE)
        else {
            return self;
        };
        let lines: Vec<String> = self.fields[index]
            .value
            .lines()
            .map(str::to_owned)
            .collect();
        let with_lines = |kept: usize| {
            let mut form = self.clone();
            form.fields[index].value = truncated_backtrace(&lines[..kept]);
            form
        };
        let (mut fits, mut overflows) = (0, lines.len());
        while overflows - fits > 1 {
            let middle = fits + (overflows - fits) / 2;
            if with_lines(middle).url(repo_url).len() <= max_bytes {
                fits = middle;
            } else {
                overflows = middle;
            }
        }
        with_lines(fits)
    }

    pub(crate) fn preview_text(&self) -> String {
        let mut sections = Vec::with_capacity(self.fields.len() + 1);
        if let Some(title) = &self.title {
            sections.push(format!("title:\n{title}"));
        }
        sections.extend(
            self.fields
                .iter()
                .map(|field| format!("{}:\n{}", field.id, field.value)),
        );
        sections.join("\n\n")
    }
}

fn truncated_backtrace(kept: &[String]) -> String {
    let mut text = kept.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(&backtrace_truncated_marker());
    text
}

fn trim_to_free(value: &mut String, excess_encoded_bytes: usize, full_text_file: &str) {
    let marker = field_truncated_marker(full_text_file);
    let needed = excess_encoded_bytes + encode(&marker).len();
    let mut freed = 0;
    let mut cut = value.len();
    for (index, ch) in value.char_indices().rev() {
        if freed >= needed {
            break;
        }
        freed += encode(ch.encode_utf8(&mut [0; 4])).len();
        cut = index;
    }
    value.truncate(cut);
    value.push_str(&marker);
}

fn field_truncated_marker(full_text_file: &str) -> String {
    format!("... [truncated - the full text is in {full_text_file} in the saved report folder]")
}

fn backtrace_truncated_marker() -> String {
    format!(
        "... [backtrace truncated - the full text is in {CRASH_REPORT_FILE_NAME} in the saved report folder]"
    )
}

fn encode(text: &str) -> String {
    utf8_percent_encode(text, NON_ALPHANUMERIC).to_string()
}
