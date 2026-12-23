use std::path::{Path, PathBuf};

use forge_registry::SandboxRefusal;
use forge_types::MessageRef;

use crate::sub_action_runners::step_messages;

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

    #[test]
    fn glob_matches_table() {
        let cases = [
            ("*", "anything.txt", true),
            ("", "anything.txt", true),
            ("file.txt", "file.txt", true),
            ("file.txt", "other.txt", false),
            ("File", "file", false),
            ("abcdef", "abc", false),
            ("*.txt", "file.txt", true),
            ("*.txt", "file.md", false),
            ("file.*", "file.txt", true),
            ("file.*", "other.txt", false),
            ("a*b", "axxxb", true),
            ("a*b", "ab", true),
            ("a*b", "a", false),
            ("a*b", "axbq", false),
            ("a*b*c", "axbyc", true),
            ("a*b*c", "axyc", false),
            ("*mid*", "xxmidyy", true),
            ("*mid*", "xxxyy", false),
            ("f?le", "f?le", true),
            ("f?le", "file", false),
        ];
        for (pattern, name, expected) in cases {
            assert_eq!(
                glob_matches(pattern, name),
                expected,
                "glob_matches({pattern:?}, {name:?})"
            );
        }
    }
}
