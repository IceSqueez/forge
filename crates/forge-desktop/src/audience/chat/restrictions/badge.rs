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
