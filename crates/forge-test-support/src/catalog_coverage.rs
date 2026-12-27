use std::collections::BTreeSet;

use forge_types::MessageCatalog;
use serde_json::Value;

pub fn emitted_codes(payload: &Value) -> BTreeSet<String> {
    let mut codes = BTreeSet::new();
    collect(payload, &mut codes);
    codes
}

fn collect(value: &Value, codes: &mut BTreeSet<String>) {
    match value {
        Value::Object(entries) => {
            if let Some(Value::String(code)) = entries.get("message").and_then(|m| m.get("code")) {
                codes.insert(code.clone());
            }
            entries.values().for_each(|nested| collect(nested, codes));
        }
        Value::Array(items) => items.iter().for_each(|nested| collect(nested, codes)),
        _ => {}
    }
}

fn declares(ftl: &str, key: &str) -> bool {
    ftl.lines().any(|line| {
        line.strip_prefix(key)
            .is_some_and(|rest| rest.starts_with(" ="))
    })
}

pub fn uncatalogued(emitted: &BTreeSet<String>, catalogs: &[MessageCatalog]) -> Vec<String> {
    emitted
        .iter()
        .filter(|code| {
            !catalogs.iter().any(|catalog| {
                catalog.codes.iter().any(|known| {
                    known.to_string() == **code
                        && declares(catalog.en_ftl, &known.ftl_key())
                        && declares(catalog.uk_ftl, &known.ftl_key())
                })
            })
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use forge_types::{MessageCode, UserText, VerbatimText};
    use rstest::rstest;

    use super::*;

    const KNOWN: MessageCode = MessageCode::from_static("demo", "known");
    const UNTRANSLATED: MessageCode = MessageCode::from_static("demo", "untranslated");
    const STRANGER: MessageCode = MessageCode::from_static("demo", "stranger");
    const CATALOG: MessageCatalog = MessageCatalog {
        namespace: "demo",
        codes: &[KNOWN, UNTRANSLATED],
        en_ftl: "msg-demo-known = Known\nmsg-demo-untranslated = Untranslated\n",
        uk_ftl: "msg-demo-known = Vidomo\n",
    };

    fn reported(text: UserText) -> Vec<String> {
        uncatalogued(&emitted_codes(&serde_json::json!([text])), &[CATALOG])
    }

    mod uncatalogued {
        use super::*;

        #[rstest]
        #[case::missing_from_catalog(STRANGER, "demo.stranger")]
        #[case::missing_from_one_language(UNTRANSLATED, "demo.untranslated")]
        fn reports_code(#[case] code: MessageCode, #[case] expected: &str) {
            assert_eq!(reported(UserText::from(code)), [expected]);
        }

        #[test]
        fn skips_code_declared_in_both_languages() {
            assert_eq!(reported(UserText::from(KNOWN)), Vec::<String>::new());
        }

        #[test]
        fn skips_verbatim_text() {
            assert_eq!(
                reported(VerbatimText::new("demo.verbatim").into()),
                Vec::<String>::new()
            );
        }
    }
}
