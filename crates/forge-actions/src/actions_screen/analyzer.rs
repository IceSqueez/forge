use forge_registry::SubActionRegistry;
use forge_types::SubActionStep;

pub(super) fn sends_order_sensitive_overlay(
    steps: &[SubActionStep],
    registry: &SubActionRegistry,
    order_sensitive: &dyn Fn(&str) -> bool,
) -> bool {
    forge_overlay_delivery::overlay_send_targets(steps, registry)
        .iter()
        .filter_map(forge_overlay_delivery::OverlaySendTarget::overlay)
        .any(order_sensitive)
}
