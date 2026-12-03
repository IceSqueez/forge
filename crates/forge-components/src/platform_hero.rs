use crate::FONT_XXL;
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Rems, RenderOnce, Rgba, SharedString,
    Styled, Window, div, px,
};

use crate::avatar::{AvatarTile, avatar_tile};
use crate::palette::ForgePalette;
use crate::presentation::ActivePresentation;
use crate::tokens::{
    BORDER_THIN, Density, FONT_MD, FONT_XS, Radius, Spacing, design_rems, radius, scaled, spacing,
};

const HERO_TILE_SIZE: Rems = design_rems(48.0);
const HERO_TILE_CORNER: Rems = design_rems(11.0);
const HERO_TILE_FONT: Rems = FONT_XXL;
const NAME_BADGE_GAP: Pixels = px(8.0);
const INFO_GAP: Pixels = px(2.0);
const HERO_PAD_H: Pixels = px(18.0);

#[derive(IntoElement)]
pub struct PlatformHero {
    tile: AvatarTile,
    name: SharedString,
    name_badges: Vec<AnyElement>,
    description: SharedString,
    right: Option<AnyElement>,
    density: Option<Density>,
    name_color: Rgba,
    description_color: Rgba,
    border: Rgba,
    background: Rgba,
}

pub fn platform_hero(
    letter: impl Into<SharedString>,
    brand: Rgba,
    name: impl Into<SharedString>,
    description: impl Into<SharedString>,
    palette: &ForgePalette,
) -> PlatformHero {
    PlatformHero {
        tile: avatar_tile(letter, brand, palette)
            .size(HERO_TILE_SIZE)
            .corner(HERO_TILE_CORNER)
            .font(HERO_TILE_FONT),
        name: name.into(),
        name_badges: Vec::new(),
        description: description.into(),
        right: None,
        density: None,
        name_color: palette.text_primary,
        description_color: palette.text_muted,
        border: palette.border_regular,
        background: palette.elevated,
    }
}

impl PlatformHero {
    #[must_use]
    pub fn right(mut self, right: impl IntoElement) -> Self {
        self.right = Some(right.into_any_element());
        self
    }

    #[must_use]
    pub fn name_badges(mut self, badges: Vec<AnyElement>) -> Self {
        self.name_badges = badges;
        self
    }

    #[must_use]
    pub fn density(mut self, density: Density) -> Self {
        self.density = Some(density);
        self
    }
}

impl RenderOnce for PlatformHero {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let d = self.density.unwrap_or_else(|| cx.density());

        let name_el = div()
            .font_family(cx.body_family())
            .text_size(FONT_MD)
            .text_color(self.name_color)
            .child(self.name);
        let name_row: AnyElement = if self.name_badges.is_empty() {
            name_el.into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(scaled(NAME_BADGE_GAP, d))
                .child(name_el)
                .children(self.name_badges)
                .into_any_element()
        };

        let info = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(scaled(INFO_GAP, d))
            .child(name_row)
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(self.description_color)
                    .child(self.description),
            );

        let mut root = div()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Md, d))
            .py(spacing(Spacing::Md, d))
            .px(scaled(HERO_PAD_H, d))
            .rounded(radius(Radius::Lg))
            .border(BORDER_THIN)
            .border_color(self.border)
            .bg(self.background)
            .child(self.tile)
            .child(info);

        if let Some(right) = self.right {
            root = root.child(right);
        }

        root
    }
}
