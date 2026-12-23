mod runner;
mod targets;

pub use runner::CONTENT_SCHEMA_KEY;
pub use targets::{
    OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY, OverlaySendTarget, feeds_overlay,
    overlay_send_targets,
};

use forge_registry::{RegistryError, SubActionRegistry};

use crate::overlays::overlay_service::OverlayServiceHandle;
use runner::OverlaySendRunner;

pub(crate) fn register_overlay_sub_actions(
    reg: &mut SubActionRegistry,
    overlays: OverlayServiceHandle,
) -> Result<(), RegistryError> {
    reg.register(Box::new(OverlaySendRunner::new(overlays)))
}
