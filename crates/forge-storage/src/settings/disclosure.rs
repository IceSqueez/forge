use std::collections::BTreeMap;

use forge_types::REDACTION_STAMP;

use super::row::SettingRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingDisclosure {
    Verbatim,
    Kind,
    Presence,
    Withheld,
}

impl SettingDisclosure {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Verbatim => "verbatim",
            Self::Kind => "kind",
            Self::Presence => "presence",
            Self::Withheld => "withheld",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [Self::Verbatim, Self::Kind, Self::Presence, Self::Withheld]
            .into_iter()
            .find(|class| class.code() == code)
    }

    pub fn render(self, value: &str) -> Option<String> {
        match self {
            Self::Verbatim => Some(value.to_owned()),
            Self::Kind => Some(shape_of(value)),
            Self::Presence => Some(if value.is_empty() { "unset" } else { "set" }.to_owned()),
            Self::Withheld => None,
        }
    }
}

pub fn disclose_rows(rows: &[SettingRow]) -> BTreeMap<String, String> {
    rows.iter()
        .filter_map(|row| {
            row.classes()
                .disclosure
                .render(row.value())
                .map(|shown| (row.key().to_owned(), shown))
        })
        .collect()
}

fn shape_of(value: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(value) {
        Ok(serde_json::Value::Array(items)) => format!("list({})", items.len()),
        Ok(serde_json::Value::Object(fields)) => format!("map({})", fields.len()),
        _ => format!("{REDACTION_STAMP} len={}>", value.chars().count()),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::SettingDisclosure;

    const SECRET: &str = "nova_the_broadcaster";

    mod kind {
        use super::*;

        #[rstest]
        #[case::list(r#"["a.com","b.com"]"#, "list(2)")]
        #[case::empty_list("[]", "list(0)")]
        #[case::map(r#"{"a":1,"b":2}"#, "map(2)")]
        #[case::empty_map("{}", "map(0)")]
        fn renders_container_shape(#[case] value: &str, #[case] expected: &str) {
            assert_eq!(
                SettingDisclosure::Kind.render(value).as_deref(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::ascii(SECRET, "<redacted len=20>")]
        #[case::cyrillic("Привіт", "<redacted len=6>")]
        #[case::empty("", "<redacted len=0>")]
        fn redacts_scalar_with_length(#[case] value: &str, #[case] expected: &str) {
            assert_eq!(
                SettingDisclosure::Kind.render(value).as_deref(),
                Some(expected)
            );
        }
    }

    mod presence {
        use super::*;

        #[rstest]
        #[case::empty("", "unset")]
        #[case::whitespace(" ", "set")]
        #[case::value(SECRET, "set")]
        fn renders_set_or_unset(#[case] value: &str, #[case] expected: &str) {
            assert_eq!(
                SettingDisclosure::Presence.render(value).as_deref(),
                Some(expected)
            );
        }
    }

    mod verbatim {
        use super::*;

        #[test]
        fn renders_value() {
            assert_eq!(
                SettingDisclosure::Verbatim.render(SECRET).as_deref(),
                Some(SECRET)
            );
        }
    }

    mod withheld {
        use super::*;

        #[test]
        fn renders_nothing() {
            assert_eq!(SettingDisclosure::Withheld.render(SECRET), None);
        }
    }

    mod disclose_rows {
        use std::collections::BTreeMap;

        use super::*;
        use crate::settings::portability::SettingPortability;
        use crate::settings::row::{RowClasses, SettingRow};

        fn row(key: &str, value: &str, disclosure: SettingDisclosure) -> SettingRow {
            SettingRow::new(
                key.to_owned(),
                value.to_owned(),
                RowClasses {
                    portability: SettingPortability::MachineLocal,
                    disclosure,
                },
            )
        }

        #[test]
        fn renders_each_row_by_its_stored_class() {
            let rows = [
                row("server.port", "8080", SettingDisclosure::Verbatim),
                row(
                    "server.overlay_root",
                    "/home/nova",
                    SettingDisclosure::Presence,
                ),
                row(
                    "script.domains",
                    r#"["nova.example"]"#,
                    SettingDisclosure::Kind,
                ),
                row("twitch.account_login", SECRET, SettingDisclosure::Withheld),
            ];

            let disclosed = crate::settings::disclosure::disclose_rows(&rows);

            assert_eq!(
                disclosed,
                BTreeMap::from([
                    ("script.domains".to_owned(), "list(1)".to_owned()),
                    ("server.overlay_root".to_owned(), "set".to_owned()),
                    ("server.port".to_owned(), "8080".to_owned()),
                ])
            );
        }
    }
}
