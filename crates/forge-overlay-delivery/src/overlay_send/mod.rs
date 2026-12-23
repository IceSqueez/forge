mod runner;
mod targets;

pub use targets::{OverlaySendTarget, feeds_overlay, overlay_send_targets};

use forge_registry::{RegistryError, SubActionRegistry};

use crate::overlay_service::OverlayServiceHandle;
use runner::OverlaySendRunner;

pub fn register_overlay_sub_actions(
    reg: &mut SubActionRegistry,
    overlays: OverlayServiceHandle,
) -> Result<(), RegistryError> {
    reg.register(Box::new(OverlaySendRunner::new(overlays)))
}
