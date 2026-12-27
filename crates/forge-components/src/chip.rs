use crate::{ActivePresentation, FONT_META};
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Rems,
    RenderOnce, Rgba, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::icons::{Icon, icon};
use crate::key_activation::KeyActivated;
use crate::palette::ForgePalette;
use crate::status::status_dot;
use crate::tokens::{design_rems, scaled};

type ChipClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

const CHIP_DOT: Rems = design_rems(5.0);
const CHIP_GAP: Pixels = px(5.0);
const CHIP_PAD_Y: Pixels = px(3.0);
const CHIP_PAD_X: Pixels = px(9.0);
const CHIP_RADIUS: Rems = design_rems(11.0);
const CHIP_FS: Rems = FONT_META;

#[derive(Clone, Copy)]
pub enum ChipGlyph {
    None,
    Dot(Rgba),
    Icon(Icon, Rgba),
    DotIcon(Rgba, Icon),
}

#[derive(IntoElement)]
pub struct Chip {
    label: SharedString,
    glyph: ChipGlyph,
    background: Option<Rgba>,
    text_color: Rgba,
    id: Option<ElementId>,
    on_click: Option<ChipClick>,
}

pub fn chip(
    label: impl Into<SharedString>,
    glyph: ChipGlyph,
    active: bool,
    palette: &ForgePalette,
) -> Chip {
    let background = if active {
        Some(palette.surface_overlay)
    } else {
        None
    };
    let text_color = if active {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    Chip {
        label: label.into(),
        glyph,
        background,
        text_color,
        id: None,
        on_click: None,
    }
}

impl Chip {
    pub fn on_click(
        mut self,
        id: impl Into<ElementId>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.id = Some(id.into());
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let text_color = self.text_color;

        let mut root = div()
            .flex()
            .items_center()
            .gap(scaled(CHIP_GAP, density))
            .py(scaled(CHIP_PAD_Y, density))
            .px(scaled(CHIP_PAD_X, density))
            .rounded(CHIP_RADIUS);

        if let Some(background) = self.background {
            root = root.bg(background);
        }

        match self.glyph {
            ChipGlyph::None => {}
            ChipGlyph::Dot(color) => root = root.child(status_dot(color, CHIP_DOT)),
            ChipGlyph::Icon(glyph, color) => root = root.child(icon(glyph, CHIP_FS, color)),
            ChipGlyph::DotIcon(dot_color, glyph) => {
                root = root
                    .child(status_dot(dot_color, CHIP_DOT))
                    .child(icon(glyph, CHIP_FS, text_color));
            }
        }

        root = root.child(
            div()
                .font_family(cx.body_family())
                .text_size(CHIP_FS)
                .text_color(text_color)
                .child(self.label),
        );

        match (self.id, self.on_click) {
            (Some(id), Some(handler)) => root
                .id(id)
                .key_activated(text_color)
                .cursor_pointer()
                .on_click(handler)
                .into_any_element(),
            _ => root.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::Rgba;
    use rstest::rstest;

    use super::*;
    use crate::palette::FORGE_DEFAULT;

    mod chip_colors {
        use super::*;

        #[rstest]
        #[case::active(true, Some(FORGE_DEFAULT.surface_overlay), FORGE_DEFAULT.text_primary)]
        #[case::inactive(false, None, FORGE_DEFAULT.text_secondary)]
        fn follow_active_state(
            #[case] active: bool,
            #[case] background: Option<Rgba>,
            #[case] ink: Rgba,
        ) {
            let c = chip("filter", ChipGlyph::None, active, &FORGE_DEFAULT);

            assert_eq!((c.background, c.text_color), (background, ink));
        }
    }
}
