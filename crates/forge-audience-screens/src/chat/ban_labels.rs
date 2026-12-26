use forge_components::{DateShape, fmt_display, fmt_display_relative, tr};
use forge_events::Event;
use forge_platform_core::{BanDuration, BanListUnavailable, UnbanRefusal};
use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::chat::restrictions::restriction_platform;
use crate::chat_drawer::DASH;
use crate::event_categories::EventCategories;
use forge_ui_base::platform_display_name;

pub(crate) fn changed_platforms(events: &[Event], catalog: &EventCategories) -> Vec<PlatformId> {
    let mut platforms = Vec::new();
    for platform in events
        .iter()
        .filter_map(|event| restriction_platform(event, catalog))
    {
        if !platforms.contains(&platform) {
            platforms.push(platform);
        }
    }
    platforms
}

pub(crate) fn unavailable_label(reason: BanListUnavailable) -> String {
    match reason {
        BanListUnavailable::NotConnected => tr!("chat_banned_not_connected"),
        BanListUnavailable::MissingScope => tr!("chat_banned_missing_permission"),
        BanListUnavailable::Transport => tr!("chat_banned_try_later"),
    }
}

pub(crate) fn status_unavailable_notice(
    platform: PlatformId,
    reason: BanListUnavailable,
) -> Option<String> {
    let platform = platform_display_name(platform);
    match reason {
        BanListUnavailable::NotConnected => Some(tr!(
            "chat_restriction_status_not_connected",
            platform = platform
        )),
        BanListUnavailable::MissingScope => Some(tr!(
            "chat_restriction_status_missing_permission",
            platform = platform
        )),
        BanListUnavailable::Transport => None,
    }
}

pub(crate) fn refusal_label(refusal: UnbanRefusal) -> String {
    match refusal {
        UnbanRefusal::BannedOutsideForge => tr!("chat_banned_outside_forge"),
    }
}

pub(crate) fn expiry_label(duration: BanDuration) -> String {
    match duration {
        BanDuration::Permanent => tr!("chat_banned_permanent"),
        BanDuration::Until(at) => tr!(
            "chat_banned_until",
            time = fmt_display(DateShape::DateTime, at)
        ),
    }
}

pub(crate) fn banned_at_label(created_at: Option<OffsetDateTime>) -> String {
    match created_at {
        Some(at) => fmt_display_relative(Some(at)),
        None => DASH.to_owned(),
    }
}

pub(crate) fn optional_label(value: Option<&str>) -> String {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DASH)
        .to_owned()
}
