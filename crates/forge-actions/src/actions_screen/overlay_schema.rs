use std::collections::HashMap;
use std::sync::Arc;

use forge_overlay::{CONTENT_SCHEMA_KEY, ContentFeed, OverlayKindRegistry, content_fields};
use forge_registry::{FormField, FormSchemaSource};

pub(crate) struct OverlayContentSchema {
    kinds: Arc<OverlayKindRegistry>,
    kind_by_identity: HashMap<String, String>,
}

impl OverlayContentSchema {
    pub(crate) fn new(kinds: Arc<OverlayKindRegistry>) -> Self {
        Self {
            kinds,
            kind_by_identity: HashMap::new(),
        }
    }

    pub(crate) fn with_identities(&self, kind_by_identity: HashMap<String, String>) -> Self {
        Self {
            kinds: Arc::clone(&self.kinds),
            kind_by_identity,
        }
    }

    pub(super) fn is_order_sensitive(&self, identity: &str) -> bool {
        self.kind_by_identity
            .get(identity.trim())
            .and_then(|kind_id| self.kinds.get(kind_id))
            .is_some_and(|descriptor| descriptor.order_sensitive())
    }

    pub(super) fn takes_sends(&self, kind_id: &str) -> bool {
        self.kinds
            .get(kind_id)
            .is_none_or(|descriptor| descriptor.content_feed() == ContentFeed::Deliveries)
    }
}

impl FormSchemaSource for OverlayContentSchema {
    fn fields_for(&self, schema_key: &str, selector_value: &str) -> Vec<FormField> {
        if schema_key != CONTENT_SCHEMA_KEY {
            return Vec::new();
        }
        self.kind_by_identity
            .get(selector_value.trim())
            .and_then(|kind_id| self.kinds.get(kind_id))
            .map(content_fields)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use forge_overlay::config::{
        AUTHOR, AUTHOR_COLOR, AVATAR, BADGES, EVENT, HEADLINE, LABEL, MESSAGE, MESSAGE_ID,
        PLACEHOLDER, PLATFORM, SPEECH, SUBLINE, TARGET, USER_ID, VALUE,
    };
    use forge_overlay::{SHOW_IMAGE, SHOW_SOUND, register_builtin_kinds};
    use rstest::rstest;

    use super::*;

    fn schema() -> OverlayContentSchema {
        let mut kinds = OverlayKindRegistry::new();
        register_builtin_kinds(&mut kinds).expect("register the builtin overlay kinds");
        OverlayContentSchema::new(Arc::new(kinds))
    }

    #[rstest]
    #[case::slot_fed_look("overlay.latest", false)]
    #[case::delivery_fed_look("overlay.alert", true)]
    #[case::unknown_look("overlay.removed_in_a_later_build", true)]
    fn takes_sends_by_content_feed(#[case] kind_id: &str, #[case] expected: bool) {
        assert_eq!(schema().takes_sends(kind_id), expected);
    }

    #[rstest]
    #[case::alert(
        "overlay.alert",
        vec![HEADLINE, SUBLINE, SPEECH, SHOW_IMAGE, SHOW_SOUND]
    )]
    #[case::blank("overlay.blank", vec![SPEECH, SHOW_SOUND])]
    #[case::card(
        "overlay.card",
        vec![HEADLINE, SUBLINE, SPEECH, SHOW_IMAGE, SHOW_SOUND]
    )]
    #[case::chat(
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
        ]
    )]
    #[case::frame("overlay.frame", vec![HEADLINE, SUBLINE, SPEECH, SHOW_SOUND])]
    #[case::goal("overlay.goal", vec![LABEL, VALUE, TARGET, SPEECH, SHOW_SOUND])]
    #[case::latest(
        "overlay.latest",
        vec![LABEL, HEADLINE, SUBLINE, PLACEHOLDER, SHOW_SOUND]
    )]
    #[case::ticker("overlay.ticker", vec![HEADLINE, SUBLINE, SPEECH, SHOW_SOUND])]
    fn send_form_lists_show_fields_in_order(#[case] kind_id: &str, #[case] expected: Vec<&str>) {
        let schema =
            schema().with_identities(HashMap::from([(kind_id.to_owned(), kind_id.to_owned())]));

        let offered: Vec<String> = schema
            .fields_for(CONTENT_SCHEMA_KEY, kind_id)
            .iter()
            .map(|field| field.key().to_owned())
            .collect();

        assert_eq!(offered, expected);
    }
}
