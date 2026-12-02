use forge_components::{
    DateShape, ForgePalette, Icon, badge, fmt_display, fmt_time_left, tooltip_builder, tr,
};
use forge_platform_core::BanDuration;
use forge_types::PlatformId;
use gpui::{
    ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement,
    Styled, div,
};
use time::OffsetDateTime;

use super::book::Restriction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestrictionTone {
    TimedOut,
    Banned,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RestrictionBadge {
    pub tone: RestrictionTone,
    pub label: String,
    pub detail: String,
}

impl RestrictionBadge {
    pub(crate) fn of(
        platform: PlatformId,
        restriction: Restriction,
        now: OffsetDateTime,
    ) -> Option<Self> {
        let Restriction::Restricted { duration, .. } = restriction else {
            return None;
        };
        match duration {
            BanDuration::Until(end) if end <= now => None,
            BanDuration::Until(end) => Some(Self {
                tone: RestrictionTone::TimedOut,
                label: fmt_time_left(u64::try_from((end - now).whole_seconds()).unwrap_or(0)),
                detail: tr!(
                    "chat_restriction_timed_out_until",
                    time = fmt_display(DateShape::DateTime, end)
                ),
            }),
            BanDuration::Permanent => Some(Self {
                tone: RestrictionTone::Banned,
                label: tr!("chat_restriction_banned"),
                detail: if platform == PlatformId::YouTube {
                    tr!("chat_restriction_banned_permanently_as_recorded")
                } else {
                    tr!("chat_restriction_banned_permanently")
                },
            }),
        }
    }

    pub(crate) fn render(
        &self,
        id: ElementId,
        size: Pixels,
        palette: &ForgePalette,
    ) -> impl IntoElement + use<> {
        let (glyph, color) = match self.tone {
            RestrictionTone::TimedOut => (Icon::Clock, palette.warning),
            RestrictionTone::Banned => (Icon::Ban, palette.danger),
        };
        div()
            .id(id)
            .flex_none()
            .tooltip(tooltip_builder(self.detail.clone()))
            .child(
                badge(
                    palette.surface_overlay,
                    color,
                    self.label.clone(),
                    false,
                    size,
                )
                .glyph(glyph),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_components::{DateShape, fmt_display};
    use forge_platform_core::{BanDuration, UnbanAbility};
    use forge_storage::Language;
    use forge_types::PlatformId;
    use time::OffsetDateTime;

    use super::{RestrictionBadge, RestrictionTone};
    use crate::app::i18n::{install_language, message_in};
    use crate::audience::chat::restrictions::book::Restriction;

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid instant")
    }

    fn restricted(duration: BanDuration) -> Restriction {
        Restriction::Restricted {
            duration,
            unban: UnbanAbility::Allowed,
        }
    }

    fn plain(text: &str) -> String {
        text.replace(['\u{2068}', '\u{2069}'], "")
    }

    fn badge_for(duration: BanDuration) -> RestrictionBadge {
        RestrictionBadge::of(PlatformId::Twitch, restricted(duration), now())
            .expect("a running restriction shows a badge")
    }

    #[test]
    fn a_timeout_shows_the_time_left_rounded_up_to_a_whole_minute() {
        install_language(Language::En);
        for (left, expected) in [
            (Duration::from_secs(8 * 60 + 1), "9 min"),
            (Duration::from_millis(500), "1 min"),
        ] {
            let badge = badge_for(BanDuration::Until(now() + left));

            assert_eq!(
                (badge.tone, plain(&badge.label)),
                (RestrictionTone::TimedOut, expected.to_owned()),
                "{left:?}"
            );
        }
    }

    #[test]
    fn a_timeout_tooltip_names_the_moment_it_ends() {
        install_language(Language::En);
        let end = now() + Duration::from_secs(3 * 3600);

        let badge = badge_for(BanDuration::Until(end));

        assert!(
            plain(&badge.detail).contains(&plain(&fmt_display(DateShape::DateTime, end))),
            "{}",
            badge.detail
        );
    }

    #[test]
    fn no_badge_shows_for_a_clear_viewer_or_a_timeout_that_has_ended() {
        install_language(Language::En);
        for restriction in [
            Restriction::Clear,
            restricted(BanDuration::Until(now())),
            restricted(BanDuration::Until(now() - Duration::from_secs(1))),
        ] {
            assert_eq!(
                RestrictionBadge::of(PlatformId::Twitch, restriction, now()),
                None,
                "{restriction:?}"
            );
        }
    }

    #[test]
    fn a_permanent_ban_reads_banned_and_only_youtube_says_it_is_as_recorded_by_forge() {
        install_language(Language::En);
        for (platform, detail) in [
            (PlatformId::Twitch, "chat_restriction_banned_permanently"),
            (PlatformId::Kick, "chat_restriction_banned_permanently"),
            (
                PlatformId::YouTube,
                "chat_restriction_banned_permanently_as_recorded",
            ),
        ] {
            let badge = RestrictionBadge::of(platform, restricted(BanDuration::Permanent), now())
                .expect("a permanent ban shows a badge");

            assert_eq!(
                (badge.tone, plain(&badge.label), plain(&badge.detail)),
                (
                    RestrictionTone::Banned,
                    "Banned".to_owned(),
                    plain(&message_in(Language::En, detail)),
                ),
                "{platform:?}"
            );
        }
    }
}
