use forge_overlay::{OverlayConfig, OverlayKindDescriptor, OverlayKindRegistry};
use forge_types::SubActionStep;

use crate::bundle::CancelFlag;
use crate::documents::overlay_content_backfill;
use crate::error::TransferError;
use crate::full::{ScheduledBackupRequest, ScheduledWrite};

pub const INCLUDED_DIRS: [&str; 4] = crate::bundle::layout::INCLUDED_DIRS;
pub const MAX_DECRYPT_SCRYPT_WORK_FACTOR: u8 =
    crate::bundle::limits::MAX_DECRYPT_SCRYPT_WORK_FACTOR;

pub async fn write_scheduled_backup_cancellable(
    request: ScheduledBackupRequest,
    unchanged_since: Option<String>,
    cancel: CancelFlag,
) -> Result<ScheduledWrite, TransferError> {
    crate::full::write_scheduled_backup_cancellable(request, unchanged_since, cancel).await
}

pub const OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION: u32 =
    overlay_content_backfill::OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION;

pub type OverlayFallbacks = overlay_content_backfill::OverlayFallbacks;

pub fn delivered_content_keys(descriptor: &dyn OverlayKindDescriptor) -> Vec<String> {
    overlay_content_backfill::delivered_content_keys(descriptor)
}

pub fn overlay_content_fallback(
    descriptor: &dyn OverlayKindDescriptor,
    stored: &OverlayConfig,
) -> OverlayConfig {
    overlay_content_backfill::overlay_content_fallback(descriptor, stored)
}

pub fn overlay_content_fallbacks<'o>(
    kinds: &OverlayKindRegistry,
    overlays: impl IntoIterator<Item = (&'o str, &'o str, &'o OverlayConfig)>,
) -> OverlayFallbacks {
    overlay_content_backfill::overlay_content_fallbacks(kinds, overlays)
}

pub fn backfill_overlay_content(steps: &mut [SubActionStep], fallbacks: &OverlayFallbacks) -> bool {
    overlay_content_backfill::backfill_overlay_content(steps, fallbacks)
}
