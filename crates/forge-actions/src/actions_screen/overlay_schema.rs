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
