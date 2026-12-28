use std::borrow::Borrow;
use std::collections::BTreeMap;

use forge_registry::{FormField, FormSchemaSource};

use crate::catalog::descriptor::OverlayKindDescriptor;
use crate::catalog::registry::OverlayKindRegistry;
use crate::render::show_media::show_media_fields;

pub const CONTENT_SCHEMA_KEY: &str = "overlay.content_fields";

pub fn content_fields(descriptor: &dyn OverlayKindDescriptor) -> Vec<FormField> {
    let mut fields: Vec<FormField> = descriptor
        .config_fields()
        .into_iter()
        .filter(|sectioned| sectioned.delivered)
        .map(|sectioned| sectioned.field)
        .collect();
    fields.extend(show_media_fields(descriptor));
    fields
}

pub struct ContentSchemaByIdentity<K> {
    kinds: K,
    kind_by_identity: BTreeMap<String, String>,
}

impl<K: Borrow<OverlayKindRegistry>> ContentSchemaByIdentity<K> {
    pub fn new(kinds: K, kind_by_identity: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            kinds,
            kind_by_identity: kind_by_identity.into_iter().collect(),
        }
    }

    pub fn kind_of(&self, identity: &str) -> Option<&dyn OverlayKindDescriptor> {
        self.kind_by_identity
            .get(identity.trim())
            .and_then(|kind_id| self.kinds.borrow().get(kind_id))
    }
}

impl<K: Borrow<OverlayKindRegistry>> FormSchemaSource for ContentSchemaByIdentity<K> {
    fn fields_for(&self, schema_key: &str, selector_value: &str) -> Vec<FormField> {
        if schema_key != CONTENT_SCHEMA_KEY {
            return Vec::new();
        }
        self.kind_of(selector_value)
            .map(content_fields)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{
        AUTHOR, AUTHOR_COLOR, AVATAR, BADGES, EVENT, HEADLINE, LABEL, MESSAGE, MESSAGE_ID,
        PLACEHOLDER, PLATFORM, SPEECH, SUBLINE, TARGET, USER_ID, VALUE,
    };
    use crate::{SHOW_IMAGE, SHOW_SOUND, register_builtin_kinds};
    use rstest::rstest;

    use super::*;

    mod content_fields {
        use super::*;

        #[test]
        fn lists_send_fields_in_order() {
            let cases: [(&str, Vec<&str>); 8] = [
                (
                    "overlay.alert",
                    vec![HEADLINE, SUBLINE, SPEECH, SHOW_IMAGE, SHOW_SOUND],
                ),
                ("overlay.blank", vec![SPEECH, SHOW_SOUND]),
                (
                    "overlay.card",
                    vec![HEADLINE, SUBLINE, SPEECH, SHOW_IMAGE, SHOW_SOUND],
                ),
                (
                    "overlay.chat",
                    vec![
                        AUTHOR,
                        AUTHOR_COLOR,
                        BADGES,
                        MESSAGE,
                        PLATFORM,
                        MESSAGE_ID,
                        USER_ID,
                        EVENT,
                        AVATAR,
                        SPEECH,
                        SHOW_SOUND,
                    ],
                ),
                ("overlay.frame", vec![HEADLINE, SUBLINE, SPEECH, SHOW_SOUND]),
                (
                    "overlay.goal",
                    vec![LABEL, VALUE, TARGET, SPEECH, SHOW_SOUND],
                ),
                (
                    "overlay.latest",
                    vec![LABEL, HEADLINE, SUBLINE, PLACEHOLDER, SHOW_SOUND],
                ),
                (
                    "overlay.ticker",
                    vec![HEADLINE, SUBLINE, SPEECH, SHOW_SOUND],
                ),
            ];
            for (kind_id, expected) in cases {
                let mut kinds = OverlayKindRegistry::new();
                register_builtin_kinds(&mut kinds).unwrap();
                let descriptor = kinds.get(kind_id).unwrap();

                let offered: Vec<String> = content_fields(descriptor)
                    .iter()
                    .map(|field| field.key().to_owned())
                    .collect();

                assert_eq!(offered, expected);
            }
        }
    }

    mod content_schema_by_identity {
        use super::*;

        fn keys(fields: &[FormField]) -> Vec<String> {
            fields.iter().map(|field| field.key().to_owned()).collect()
        }

        fn offered(schema_key: &str, selector_value: &str) -> Vec<String> {
            let mut kinds = OverlayKindRegistry::new();
            register_builtin_kinds(&mut kinds).unwrap();
            let schema = ContentSchemaByIdentity::new(
                &kinds,
                [("Big alert".to_owned(), "overlay.alert".to_owned())],
            );
            keys(&schema.fields_for(schema_key, selector_value))
        }

        #[test]
        fn trimmed_identity_offers_fields_of_its_kind() {
            let mut kinds = OverlayKindRegistry::new();
            register_builtin_kinds(&mut kinds).unwrap();
            let alert = keys(&content_fields(kinds.get("overlay.alert").unwrap()));

            assert_eq!(offered(CONTENT_SCHEMA_KEY, " Big alert "), alert);
        }

        #[rstest]
        #[case::other_schema_key("other.schema", "Big alert")]
        #[case::unknown_identity(CONTENT_SCHEMA_KEY, "Small alert")]
        fn offers_nothing(#[case] schema_key: &str, #[case] selector_value: &str) {
            assert!(offered(schema_key, selector_value).is_empty());
        }
    }
}
