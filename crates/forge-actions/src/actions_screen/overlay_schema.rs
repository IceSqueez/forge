use std::collections::HashMap;
use std::sync::Arc;

use forge_overlay::{ContentFeed, ContentSchemaByIdentity, OverlayKindRegistry};
use forge_registry::{FormField, FormSchemaSource};

pub(crate) struct OverlayContentSchema {
    kinds: Arc<OverlayKindRegistry>,
    content: ContentSchemaByIdentity<Arc<OverlayKindRegistry>>,
}

impl OverlayContentSchema {
    pub(crate) fn new(kinds: Arc<OverlayKindRegistry>) -> Self {
        Self::over(kinds, HashMap::new())
    }

    pub(crate) fn with_identities(&self, kind_by_identity: HashMap<String, String>) -> Self {
        Self::over(Arc::clone(&self.kinds), kind_by_identity)
    }

    fn over(kinds: Arc<OverlayKindRegistry>, kind_by_identity: HashMap<String, String>) -> Self {
        Self {
            content: ContentSchemaByIdentity::new(Arc::clone(&kinds), kind_by_identity),
            kinds,
        }
    }

    pub(super) fn is_order_sensitive(&self, identity: &str) -> bool {
        self.content
            .kind_of(identity)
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
        self.content.fields_for(schema_key, selector_value)
    }
}

#[cfg(test)]
mod tests {
    use forge_overlay::register_builtin_kinds;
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
}
