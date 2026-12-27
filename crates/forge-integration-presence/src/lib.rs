mod connections_tally;
mod hub_card;
mod hub_crumb;
mod integration_catalog;
mod integration_disabled;
mod integration_failed;
mod integration_lifecycle;
mod integration_references;
mod integration_switch;
mod limitation_banners;
mod locale_fragment;
mod platform_visuals;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod unavailable_builtin;

pub use connections_tally::ConnectionsTally;
pub use hub_card::{
    BadgeMarker, CompactTone, HUB_TILE_SIZE, HubCard, HubNote, HubTileGlyph, card_status_badge,
    compact_button, hub_card, hub_note, hub_section_header, hub_tile, keeping_card_click,
    lifecycle_badge,
};
pub use hub_crumb::{core_category, hub_crumb};
pub use integration_catalog::{
    CoreFeature, IntegrationLook, activity_key, catalog_text, chat_platform_of, connection_roster,
    connection_strip_mark, core_features, detail_warning_of, identity_of, look_of, notice_summary,
    notice_text, notices_of, sign_in_texts_of, tint_color,
};
pub use integration_disabled::{DisabledLaunch, IntegrationDisabledView, disclaimer_line};
pub use integration_failed::{IntegrationFailedView, LiveDetailRequested};
pub use integration_lifecycle::{CardStatus, IntegrationLifecycle, is_desired_on};
pub use integration_references::load_references;
pub use integration_switch::{
    ClosedGate, IntegrationSwitch, SwitchWatch, category_inactive_badge, inactive_badge,
};
pub use limitation_banners::LimitationBanners;
pub use locale_fragment::locale_fragment;
pub use platform_visuals::{
    BadgeKind, PlatformMark, RoleBadge, SendTarget, badge_color, badge_label, platform_color,
    platform_letter, platform_mark, role_badge, send_target, send_target_id, send_target_platforms,
};
pub use unavailable_builtin::unavailable_builtin;
