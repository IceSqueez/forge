use forge_components::{
    DateShape, ForgePalette, Icon, badge, fmt_display, fmt_time_left, tooltip_builder, tr,
};
use forge_platform_core::BanDuration;
use forge_types::PlatformId;
use gpui::{
    ElementId, InteractiveElement, IntoElement, ParentElement, Rems, StatefulInteractiveElement,
    Styled, div,
};
use time::OffsetDateTime;

use super::book::Restriction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestrictionTone {
    TimedOut,
    Banned,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RestrictionBadge {
    tone: RestrictionTone,
    label: String,
    detail: String,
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
        size: Rems,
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
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::{RestrictionBadge, RestrictionTone};
    use crate::chat::restrictions::book::Restriction;
    use crate::test_support::{install_language, message_in};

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

    fn badge_for(platform: PlatformId, duration: BanDuration) -> RestrictionBadge {
        RestrictionBadge::of(platform, restricted(duration), now())
            .expect("running restriction shows badge")
    }

    mod timeout {
        use super::*;

        #[rstest]
        #[case::eight_minutes_one_second(Duration::from_secs(8 * 60 + 1), "9 min")]
        #[case::half_second(Duration::from_millis(500), "1 min")]
        fn label_shows_time_left_in_whole_minutes(#[case] left: Duration, #[case] expected: &str) {
            install_language(Language::En);

            let badge = badge_for(PlatformId::Twitch, BanDuration::Until(now() + left));

            assert_eq!(plain(&badge.label), expected);
        }

        #[test]
        fn reads_as_timed_out() {
            install_language(Language::En);

            let badge = badge_for(
                PlatformId::Twitch,
                BanDuration::Until(now() + Duration::from_secs(60)),
            );

            assert_eq!(badge.tone, RestrictionTone::TimedOut);
        }

        #[test]
        fn tooltip_names_end_moment() {
            install_language(Language::En);
            let end = now() + Duration::from_secs(3 * 3600);

            let badge = badge_for(PlatformId::Twitch, BanDuration::Until(end));

            assert!(
                plain(&badge.detail).contains(&plain(&fmt_display(DateShape::DateTime, end))),
                "{}",
                badge.detail
            );
        }
    }

    mod permanent_ban {
        use super::*;

        #[test]
        fn reads_as_banned() {
            install_language(Language::En);

            let badge = badge_for(PlatformId::Twitch, BanDuration::Permanent);

            assert_eq!(
                (badge.tone, plain(&badge.label)),
                (RestrictionTone::Banned, "Banned".to_owned())
            );
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch, "chat_restriction_banned_permanently")]
        #[case::kick(PlatformId::Kick, "chat_restriction_banned_permanently")]
        #[case::youtube_as_recorded(
            PlatformId::YouTube,
            "chat_restriction_banned_permanently_as_recorded"
        )]
        fn detail_per_platform(#[case] platform: PlatformId, #[case] detail: &str) {
            install_language(Language::En);

            let badge = badge_for(platform, BanDuration::Permanent);

            assert_eq!(
                plain(&badge.detail),
                plain(&message_in(Language::En, detail))
            );
        }
    }

    #[rstest]
    #[case::clear(Restriction::Clear)]
    #[case::timeout_ending_now(restricted(BanDuration::Until(now())))]
    #[case::timeout_ended(restricted(BanDuration::Until(now() - Duration::from_secs(1))))]
    fn no_badge_without_running_restriction(#[case] restriction: Restriction) {
        install_language(Language::En);

        assert_eq!(
            RestrictionBadge::of(PlatformId::Twitch, restriction, now()),
            None
        );
    }
}
