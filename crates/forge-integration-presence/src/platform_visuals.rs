use forge_components::{ForgePalette, tr};

use forge_types::PlatformId;
use gpui::{Rgba, SharedString};

#[derive(Debug, Clone, PartialEq)]
pub struct PlatformMark {
    pub letter: SharedString,
    pub color: Rgba,
}

#[derive(Debug)]
pub struct RoleBadge {
    pub label: SharedString,
    pub color: Rgba,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SendTarget {
    pub id: SharedString,
    pub mark: PlatformMark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeKind {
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

pub fn platform_color(platform: PlatformId, palette: &ForgePalette) -> Rgba {
    match platform {
        PlatformId::Twitch => palette.platform_twitch,
        PlatformId::YouTube => palette.platform_youtube,
        PlatformId::Kick => palette.platform_kick,
    }
}

pub fn platform_letter(platform: PlatformId) -> &'static str {
    match platform {
        PlatformId::Twitch => "T",
        PlatformId::YouTube => "Y",
        PlatformId::Kick => "K",
    }
}

pub fn platform_mark(platform: PlatformId, palette: &ForgePalette) -> PlatformMark {
    PlatformMark {
        letter: SharedString::new_static(platform_letter(platform)),
        color: platform_color(platform, palette),
    }
}

pub fn send_target(platform: PlatformId, palette: &ForgePalette) -> SendTarget {
    SendTarget {
        id: send_target_id(platform),
        mark: platform_mark(platform, palette),
    }
}

pub fn send_target_id(platform: PlatformId) -> SharedString {
    SharedString::new_static(platform.as_str())
}

pub fn send_target_platforms(ids: &[SharedString]) -> Vec<PlatformId> {
    ids.iter()
        .filter_map(|id| PlatformId::from_canonical(id))
        .collect()
}

pub fn badge_color(kind: BadgeKind, palette: &ForgePalette) -> Rgba {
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

pub fn badge_label(kind: BadgeKind) -> String {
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

pub fn role_badge(kind: BadgeKind, palette: &ForgePalette) -> RoleBadge {
    RoleBadge {
        label: badge_label(kind).into(),
        color: badge_color(kind, palette),
    }
}

#[cfg(test)]
mod tests {
    use forge_components::{FORGE_DEFAULT, ForgePalette};
    use forge_types::PlatformId;
    use gpui::{SharedString, rgba};
    use rstest::rstest;

    use super::{platform_mark, send_target, send_target_id, send_target_platforms};

    const TWITCH_SENTINEL: u32 = 0x0a0b0cff;
    const YOUTUBE_SENTINEL: u32 = 0x1a1b1cff;
    const KICK_SENTINEL: u32 = 0x2a2b2cff;

    fn sentinel_palette() -> ForgePalette {
        ForgePalette {
            platform_twitch: rgba(TWITCH_SENTINEL),
            platform_youtube: rgba(YOUTUBE_SENTINEL),
            platform_kick: rgba(KICK_SENTINEL),
            ..FORGE_DEFAULT
        }
    }

    #[rstest]
    #[case::twitch(PlatformId::Twitch, "T", TWITCH_SENTINEL)]
    #[case::youtube(PlatformId::YouTube, "Y", YOUTUBE_SENTINEL)]
    #[case::kick(PlatformId::Kick, "K", KICK_SENTINEL)]
    fn platform_mark_pairs_letter_with_palette_color(
        #[case] platform: PlatformId,
        #[case] letter: &str,
        #[case] color: u32,
    ) {
        let mark = platform_mark(platform, &sentinel_palette());

        assert_eq!((mark.letter.as_ref(), mark.color), (letter, rgba(color)));
    }

    #[rstest]
    #[case::twitch(PlatformId::Twitch)]
    #[case::youtube(PlatformId::YouTube)]
    #[case::kick(PlatformId::Kick)]
    fn send_target_matches_platform_id_with_mark(#[case] platform: PlatformId) {
        let palette = sentinel_palette();

        let target = send_target(platform, &palette);

        assert_eq!(
            (target.id, target.mark),
            (send_target_id(platform), platform_mark(platform, &palette))
        );
    }

    #[test]
    fn send_target_ids_round_trip_in_order() {
        let ids: Vec<SharedString> = [PlatformId::Kick, PlatformId::Twitch, PlatformId::YouTube]
            .into_iter()
            .map(send_target_id)
            .collect();

        assert_eq!(
            send_target_platforms(&ids),
            vec![PlatformId::Kick, PlatformId::Twitch, PlatformId::YouTube]
        );
    }

    #[test]
    fn send_target_platforms_drops_inexact_platform_ids() {
        let ids: Vec<SharedString> = ["Twitch", "trovo", "", " kick", "youtube"]
            .into_iter()
            .map(SharedString::new_static)
            .collect();

        assert_eq!(send_target_platforms(&ids), vec![PlatformId::YouTube]);
    }
}
