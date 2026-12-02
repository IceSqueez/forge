use crate::ActivePresentation;
use gpui::{
    AbsoluteLength, App, FontWeight, IntoElement, ParentElement, Rems, RenderOnce, Rgba,
    SharedString, Styled, Window, div,
};

use crate::palette::ForgePalette;
use crate::tokens::{FONT_XXS, Radius, design_rems, radius};

pub fn hash_accent(name: &str, palette: &ForgePalette) -> Rgba {
    let accents = [
        palette.theme_brand,
        palette.success,
        palette.warning,
        palette.info,
        palette.danger,
        palette.accent_peach,
        palette.accent_pink_light,
        palette.accent_teal,
    ];
    let hash = name
        .bytes()
        .fold(0u32, |acc, b| acc.wrapping_add(u32::from(b))) as usize;
    accents[hash % accents.len()]
}

const DEFAULT_TILE_SIZE: Rems = design_rems(24.0);

#[derive(IntoElement)]
pub struct AvatarTile {
    letter: SharedString,
    bg: Rgba,
    fg: Rgba,
    size: AbsoluteLength,
    corner: AbsoluteLength,
    font: AbsoluteLength,
    mono: bool,
}

pub fn avatar_tile(
    letter: impl Into<SharedString>,
    bg: Rgba,
    palette: &ForgePalette,
) -> AvatarTile {
    AvatarTile {
        letter: letter.into(),
        bg,
        fg: palette.shell,
        size: DEFAULT_TILE_SIZE.into(),
        corner: radius(Radius::Sm).into(),
        font: FONT_XXS.into(),
        mono: false,
    }
}

impl AvatarTile {
    #[must_use]
    pub fn size(mut self, size: impl Into<AbsoluteLength>) -> Self {
        self.size = size.into();
        self
    }

    #[must_use]
    pub fn corner(mut self, corner: impl Into<AbsoluteLength>) -> Self {
        self.corner = corner.into();
        self
    }

    #[must_use]
    pub fn font(mut self, font: impl Into<AbsoluteLength>) -> Self {
        self.font = font.into();
        self
    }

    #[must_use]
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    #[must_use]
    pub fn fg(mut self, fg: Rgba) -> Self {
        self.fg = fg;
        self
    }
}

impl RenderOnce for AvatarTile {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let family = if self.mono {
            cx.mono_family()
        } else {
            cx.body_family()
        };
        div()
            .flex_none()
            .size(self.size)
            .rounded(self.corner)
            .bg(self.bg)
            .flex()
            .items_center()
            .justify_center()
            .font_family(family)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(self.font)
            .text_color(self.fg)
            .child(self.letter)
    }
}

#[cfg(test)]
mod tests {
    use super::hash_accent;
    use crate::palette::{AccentColor, ThemeId};

    #[test]
    fn a_viewers_avatar_color_does_not_follow_the_app_accent() {
        for theme in ThemeId::ALL {
            let base = theme.palette();
            for accent in AccentColor::ALL {
                let accented = theme.accented_palette(accent);
                for name in ["a", "b", "c", "d", "e", "f", "g", "h"] {
                    assert_eq!(
                        hash_accent(name, &accented),
                        hash_accent(name, &base),
                        "{theme:?} {accent:?} {name}"
                    );
                }
            }
        }
    }
}
