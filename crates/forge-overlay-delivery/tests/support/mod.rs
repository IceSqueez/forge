use std::sync::Arc;

use forge_overlay::{OverlayKindRegistry, register_builtin_kinds};
use forge_storage::{OverlayConfig, OverlayDefinition, OverlayId};
use forge_types::OverlayCredential;
use time::OffsetDateTime;

const PAGE_CREDENTIAL: &str = "2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d";

pub(crate) fn overlay_definition(
    id: &str,
    kind_id: &str,
    config: OverlayConfig,
) -> OverlayDefinition {
    OverlayDefinition {
        id: OverlayId::new(id),
        display_name: id.to_owned(),
        kind_id: kind_id.to_owned(),
        enabled: true,
        position: 0,
        config,
        config_schema_version: 1,
        generator_version: 0,
        source_overrides: Vec::new(),
        credential: OverlayCredential::new(PAGE_CREDENTIAL),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
    }
}

#[expect(clippy::expect_used, reason = "test fixture")]
pub(crate) fn builtin_kinds() -> Arc<OverlayKindRegistry> {
    let mut kinds = OverlayKindRegistry::new();
    register_builtin_kinds(&mut kinds).expect("the builtin overlay kinds register");
    Arc::new(kinds)
}
