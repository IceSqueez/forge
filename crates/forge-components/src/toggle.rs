use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Rems, RenderOnce,
    Rgba, StatefulInteractiveElement, Styled, Window, div,
};

use crate::key_activation::KeyActivated;
use crate::palette::ForgePalette;
use crate::tokens::{Radius, design_rems, radius};

type ToggleClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

const TRACK_WIDTH: Rems = design_rems(32.0);
const TRACK_HEIGHT: Rems = design_rems(18.0);
const THUMB_SIZE: Rems = design_rems(14.0);
const THUMB_INSET: Rems = design_rems(2.0);
const THUMB_ON_OFFSET: Rems = design_rems(16.0);

#[derive(Clone, Copy)]
pub(crate) struct ToggleColors {
    pub(crate) track: Rgba,
    pub(crate) thumb: Rgba,
}

pub(crate) fn toggle_colors(on: bool, on_track: Rgba, palette: &ForgePalette) -> ToggleColors {
    if on {
        ToggleColors {
            track: on_track,
            thumb: palette.shell,
        }
    } else {
        ToggleColors {
            track: palette.surface_overlay,
            thumb: palette.text_faint,
        }
    }
}

#[derive(IntoElement)]
pub struct Toggle {
    on: bool,
    colors: ToggleColors,
    id: Option<ElementId>,
    on_click: Option<ToggleClick>,
}

pub fn toggle(on: bool, palette: &ForgePalette) -> Toggle {
    Toggle {
        on,
        colors: toggle_colors(on, palette.success, palette),
        id: None,
        on_click: None,
    }
}

impl Toggle {
    #[must_use]
    pub fn on_color(mut self, color: Rgba) -> Self {
        if self.on {
            self.colors.track = color;
        }
        self
    }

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

impl RenderOnce for Toggle {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let thumb_offset = if self.on {
            THUMB_ON_OFFSET
        } else {
            THUMB_INSET
        };

        let track = div()
            .relative()
            .flex_none()
            .w(TRACK_WIDTH)
            .h(TRACK_HEIGHT)
            .rounded(radius(Radius::Pill))
            .bg(self.colors.track)
            .child(
                div()
                    .absolute()
                    .top(THUMB_INSET)
                    .left(thumb_offset)
                    .size(THUMB_SIZE)
                    .rounded(radius(Radius::Pill))
                    .bg(self.colors.thumb),
            );

        match (self.id, self.on_click) {
            (Some(id), Some(handler)) => track
                .id(id)
                .cursor_pointer()
                .key_activated(self.colors.thumb)
                .on_click(handler)
                .into_any_element(),
            _ => track.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::Rgba;
    use rstest::rstest;

    use super::*;
    use crate::palette::FORGE_DEFAULT;

    mod toggle_colors {
        use super::*;

        #[rstest]
        #[case::on(true, FORGE_DEFAULT.brand, FORGE_DEFAULT.shell)]
        #[case::off(false, FORGE_DEFAULT.surface_overlay, FORGE_DEFAULT.text_faint)]
        fn apply_accent_only_when_on(#[case] on: bool, #[case] track: Rgba, #[case] thumb: Rgba) {
            let c = toggle_colors(on, FORGE_DEFAULT.brand, &FORGE_DEFAULT);

            assert_eq!((c.track, c.thumb), (track, thumb));
        }
    }
}
