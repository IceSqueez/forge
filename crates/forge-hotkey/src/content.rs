use forge_platform_core::{BuiltinContent, CollectionRevisions, DetailSection};

use crate::client::HotkeyClient;

impl BuiltinContent for HotkeyClient {
    fn sections(&self) -> Vec<DetailSection> {
        Vec::new()
    }

    fn content_revisions(&self) -> Option<CollectionRevisions> {
        None
    }
}
