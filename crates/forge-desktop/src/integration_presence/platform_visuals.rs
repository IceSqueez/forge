use forge_components::{ForgePalette, tr};

use forge_types::PlatformId;
use gpui::{Rgba, SharedString};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlatformMark {
    pub(crate) letter: SharedString,
    pub(crate) color: Rgba,
}

#[derive(Debug)]
pub(crate) struct RoleBadge {
    pub(crate) label: SharedString,
    pub(crate) color: Rgba,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SendTarget {
    pub(crate) id: SharedString,
    pub(crate) mark: PlatformMark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeKind {
    Moderator,
    Vip,
    Subscriber,
    Bot,
    Broadcaster,
    Partner,
    Premium,
    Founder,
    Turbo,
    HypeTrain,
    Bits,
    BitsLeader,
}

pub(crate) fn platform_color(platform: PlatformId, palette: &ForgePalette) -> Rgba {
    match platform {
        PlatformId::Twitch => palette.platform_twitch,
        PlatformId::YouTube => palette.platform_youtube,
        PlatformId::Kick => palette.platform_kick,
    }
}

pub(crate) fn platform_letter(platform: PlatformId) -> &'static str {
    match platform {
        PlatformId::Twitch => "T",
        PlatformId::YouTube => "Y",
        PlatformId::Kick => "K",
    }
}

pub(crate) fn platform_mark(platform: PlatformId, palette: &ForgePalette) -> PlatformMark {
    PlatformMark {
        letter: SharedString::new_static(platform_letter(platform)),
        color: platform_color(platform, palette),
    }
}

pub(crate) fn send_target(platform: PlatformId, palette: &ForgePalette) -> SendTarget {
    SendTarget {
        id: send_target_id(platform),
        mark: platform_mark(platform, palette),
    }
}

pub(crate) fn send_target_id(platform: PlatformId) -> SharedString {
    SharedString::new_static(platform.as_str())
}

pub(crate) fn send_target_platforms(ids: &[SharedString]) -> Vec<PlatformId> {
    ids.iter()
        .filter_map(|id| PlatformId::from_canonical(id))
        .collect()
}

pub(crate) fn badge_color(kind: BadgeKind, palette: &ForgePalette) -> Rgba {
    match kind {
        BadgeKind::Broadcaster => palette.warning,
        BadgeKind::Moderator => palette.success,
        BadgeKind::Vip => palette.theme_brand,
        BadgeKind::Subscriber => palette.accent_peach,
        BadgeKind::Bot => palette.info,
        BadgeKind::Partner => palette.accent_teal,
        BadgeKind::Premium => palette.accent_pink_light,
        BadgeKind::Founder => palette.accent_pink_light,
        BadgeKind::Turbo => palette.theme_brand,
        BadgeKind::HypeTrain => palette.warning,
        BadgeKind::Bits => palette.accent_peach,
        BadgeKind::BitsLeader => palette.accent_peach,
    }
}

pub(crate) fn badge_label(kind: BadgeKind) -> String {
    match kind {
        BadgeKind::Broadcaster => tr!("chat_badge_broadcaster"),
        BadgeKind::Moderator => tr!("chat_badge_mod"),
        BadgeKind::Vip => tr!("chat_badge_vip"),
        BadgeKind::Subscriber => tr!("chat_badge_sub"),
        BadgeKind::Bot => tr!("chat_badge_bot"),
        BadgeKind::Partner => tr!("chat_badge_partner"),
        BadgeKind::Premium => tr!("chat_badge_prime"),
        BadgeKind::Founder => tr!("chat_badge_founder"),
        BadgeKind::Turbo => tr!("chat_badge_turbo"),
        BadgeKind::HypeTrain => tr!("chat_badge_hype"),
        BadgeKind::Bits => tr!("chat_badge_bits"),
        BadgeKind::BitsLeader => tr!("chat_badge_bits_leader"),
    }
}

pub(crate) fn role_badge(kind: BadgeKind, palette: &ForgePalette) -> RoleBadge {
    RoleBadge {
        label: badge_label(kind).into(),
        color: badge_color(kind, palette),
    }
}
