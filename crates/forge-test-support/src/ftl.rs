use std::collections::{BTreeMap, BTreeSet};

pub fn ftl_variables(source: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in source.lines() {
        if let Some((id, _)) = line.split_once(" = ").filter(|_| line.starts_with("msg-")) {
            let id = id.trim().to_owned();
            found.entry(id.clone()).or_default();
            current = Some(id);
        }
        let Some(id) = &current else { continue };
        let mut rest = line;
        while let Some(at) = rest.find('$') {
            rest = &rest[at + 1..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            found.entry(id.clone()).or_default().insert(name);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_on_continuation_lines_belong_to_the_message_above_them() {
        let source = "# $ignored before any message\n\
                      msg-a = plain\n\
                      msg-b = { $first } and\n    { $second-name }\n";

        let found = ftl_variables(source);

        assert_eq!(
            found,
            BTreeMap::from([
                ("msg-a".to_owned(), BTreeSet::new()),
                (
                    "msg-b".to_owned(),
                    BTreeSet::from(["first".to_owned(), "second-name".to_owned()])
                ),
            ])
        );
    }
}
