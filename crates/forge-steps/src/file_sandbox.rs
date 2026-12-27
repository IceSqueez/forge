use std::path::{Path, PathBuf};

use forge_registry::SandboxRefusal;
use forge_types::MessageRef;

use crate::step_messages;

pub(super) async fn resolve_sandboxed(root: &Path, rel: &str) -> Result<PathBuf, MessageRef> {
    forge_registry::resolve_sandboxed(root, rel)
        .await
        .map_err(refusal_message)
}

fn refusal_message(refusal: SandboxRefusal) -> MessageRef {
    match refusal {
        SandboxRefusal::Empty => step_messages::file_path_empty(),
        SandboxRefusal::Absolute => step_messages::file_path_absolute(),
        SandboxRefusal::Parent => step_messages::file_path_parent(),
        SandboxRefusal::Escapes => step_messages::file_path_escapes(),
        SandboxRefusal::Io(cause) => step_messages::file_io_failed(cause),
    }
}

pub(super) fn glob_matches(pattern: &str, name: &str) -> bool {
    if pattern.is_empty() || pattern == "*" {
        return true;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return name == pattern;
    }
    if !name.starts_with(parts[0]) {
        return false;
    }
    let suffix = parts[parts.len() - 1];
    if name.len() < parts[0].len() + suffix.len() {
        return false;
    }
    if !suffix.is_empty() && !name.ends_with(suffix) {
        return false;
    }
    let search_end = name.len() - suffix.len();
    let mut pos = parts[0].len();
    for part in &parts[1..parts.len() - 1] {
        match name[pos..search_end].find(part) {
            Some(i) => pos += i + part.len(),
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod glob {
        use super::*;

        #[rstest]
        #[case::star("*", "anything.txt")]
        #[case::empty_pattern("", "anything.txt")]
        #[case::exact("file.txt", "file.txt")]
        #[case::star_prefix("*.txt", "file.txt")]
        #[case::star_suffix("file.*", "file.txt")]
        #[case::star_between("a*b", "axxxb")]
        #[case::star_matching_nothing("a*b", "ab")]
        #[case::two_stars("a*b*c", "axbyc")]
        #[case::star_on_both_sides("*mid*", "xxmidyy")]
        #[case::question_mark_literal("f?le", "f?le")]
        fn matches_name(#[case] pattern: &str, #[case] name: &str) {
            assert!(glob_matches(pattern, name));
        }

        #[rstest]
        #[case::different_name("file.txt", "other.txt")]
        #[case::case_differs("File", "file")]
        #[case::name_shorter_than_pattern("abcdef", "abc")]
        #[case::other_extension("*.txt", "file.md")]
        #[case::other_stem("file.*", "other.txt")]
        #[case::missing_tail("a*b", "a")]
        #[case::trailing_extra("a*b", "axbq")]
        #[case::missing_middle("a*b*c", "axyc")]
        #[case::missing_infix("*mid*", "xxxyy")]
        #[case::question_mark_not_wildcard("f?le", "file")]
        fn rejects_name(#[case] pattern: &str, #[case] name: &str) {
            assert!(!glob_matches(pattern, name));
        }
    }
}
