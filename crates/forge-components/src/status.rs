use gpui::{
    AbsoluteLength, Animation, AnimationExt, App, ElementId, FontWeight, IntoElement,
    ParentElement, Pixels, Rems, RenderOnce, Rgba, SharedString, Styled, Window, div, px,
};
use std::time::Duration;

use crate::ActivePresentation;
use crate::icons::{Icon, icon};
use crate::tokens::{Radius, Spacing, design_rems, radius, scaled, spacing};

const BADGE_PAD_V: Pixels = px(1.0);
const BADGE_RADIUS: Rems = design_rems(8.0);
const PULSE_PERIOD: Duration = Duration::from_millis(1400);
const PULSE_DEPTH: f32 = 0.6;
const PULSE_FPS: f32 = 20.0;

pub fn status_dot(color: Rgba, size: impl Into<AbsoluteLength>) -> impl IntoElement {
    div()
        .flex_none()
        .size(size.into())
        .rounded(radius(Radius::Pill))
        .bg(color)
}

pub fn pulse_dot(
    id: impl Into<ElementId>,
    color: Rgba,
    size: impl Into<AbsoluteLength>,
) -> impl IntoElement {
    div()
        .flex_none()
        .size(size.into())
        .rounded(radius(Radius::Pill))
        .bg(color)
        .with_animation(
            id.into(),
            Animation::new(PULSE_PERIOD)
                .repeat_synced()
                .with_max_fps(PULSE_FPS),
            |el, delta| el.opacity(1.0 - (delta * 2.0 - 1.0).abs() * PULSE_DEPTH),
        )
}

#[derive(IntoElement)]
pub struct Badge {
    background: Rgba,
    text_color: Rgba,
    content: SharedString,
    mono: bool,
    size: AbsoluteLength,
    weight: FontWeight,
    padding: Option<(AbsoluteLength, AbsoluteLength)>,
    radius: AbsoluteLength,
    flex_none: bool,
    glyph: Option<Icon>,
}

pub fn badge(
    background: Rgba,
    text_color: Rgba,
    content: impl Into<SharedString>,
    mono: bool,
    size: impl Into<AbsoluteLength>,
) -> Badge {
    Badge {
        background,
        text_color,
        content: content.into(),
        mono,
        size: size.into(),
        weight: FontWeight::MEDIUM,
        padding: None,
        radius: BADGE_RADIUS.into(),
        flex_none: false,
        glyph: None,
    }
}

impl Badge {
    #[must_use]
    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    #[must_use]
    pub fn padding_xy(
        mut self,
        vertical: impl Into<AbsoluteLength>,
        horizontal: impl Into<AbsoluteLength>,
    ) -> Self {
        self.padding = Some((vertical.into(), horizontal.into()));
        self
    }

    #[must_use]
    pub fn radius(mut self, radius: impl Into<AbsoluteLength>) -> Self {
        self.radius = radius.into();
        self
    }

    #[must_use]
    pub fn flex_none(mut self) -> Self {
        self.flex_none = true;
        self
    }

    #[must_use]
    pub fn glyph(mut self, glyph: Icon) -> Self {
        self.glyph = Some(glyph);
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let (pad_v, pad_h) = self.padding.unwrap_or_else(|| {
            (
                scaled(BADGE_PAD_V, density).into(),
                spacing(Spacing::Xs, density).into(),
            )
        });
        let family = if self.mono {
            cx.mono_family()
        } else {
            cx.body_family()
        };
        let label = div()
            .font_family(family)
            .font_weight(self.weight)
            .text_size(self.size)
            .text_color(self.text_color)
            .child(self.content);
        let mut root = div()
            .py(pad_v)
            .px(pad_h)
            .rounded(self.radius)
            .bg(self.background);
        if self.flex_none {
            root = root.flex_none();
        }
        if let Some(glyph) = self.glyph {
            root = root
                .flex()
                .items_center()
                .gap(spacing(Spacing::Xxs, density))
                .child(icon(glyph, self.size, self.text_color));
        }
        root.child(label)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        Bounds, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Render, Styled,
        TestAppContext, Window, div, px,
    };

    use super::badge;
    use crate::icons::Icon;
    use crate::palette::FORGE_DEFAULT;
    use crate::test_support::install_presentation;

    const SLOT: &str = "badge-test-slot";
    const LABEL_SIZE: Pixels = px(12.0);

    struct Slot {
        glyph: Option<Icon>,
    }

    impl Render for Slot {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let shown = badge(
                FORGE_DEFAULT.surface_overlay,
                FORGE_DEFAULT.warning,
                "9 min",
                false,
                LABEL_SIZE,
            );
            let shown = match self.glyph {
                Some(glyph) => shown.glyph(glyph),
                None => shown,
            };
            div().size_full().flex().items_start().child(
                div()
                    .flex_none()
                    .debug_selector(|| SLOT.to_owned())
                    .child(shown),
            )
        }
    }

    fn painted(cx: &mut TestAppContext, glyph: Option<Icon>) -> Bounds<Pixels> {
        install_presentation(cx);
        let (_, vcx) = cx.add_window_view(move |_, _| Slot { glyph });
        vcx.run_until_parked();
        vcx.debug_bounds(SLOT).expect("the badge paints")
    }

    #[gpui::test]
    fn a_glyph_sits_beside_the_label_at_its_size_on_the_same_line(cx: &mut TestAppContext) {
        let plain = painted(cx, None);
        let with_glyph = painted(cx, Some(Icon::Clock));

        assert!(
            with_glyph.size.width >= plain.size.width + LABEL_SIZE,
            "{with_glyph:?} vs {plain:?}"
        );
        assert_eq!(with_glyph.size.height, plain.size.height);
    }
}
