use gpui::{AnyElement, App, IntoElement, Rems, SharedString, div, prelude::*};

use crate::icons::{Icon, icon};
use crate::palette::ForgePalette;
use crate::tokens::{Density, FONT_SM, Spacing, design_rems, spacing};
use crate::{ActivePresentation, tr};

const SAVED_ICON: Rems = design_rems(13.0);

#[derive(Default)]
pub enum SaveState {
    #[default]
    Saved,
    Unsaved,
    Saving,
    Error(SharedString),
}

impl SaveState {
    pub fn mark_dirty(&mut self) {
        if !matches!(self, SaveState::Error(_)) {
            *self = SaveState::Unsaved;
        }
    }
}

pub fn save_indicator(
    state: &SaveState,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    match state {
        SaveState::Error(message) => div()
            .font_family(cx.body_family())
            .text_size(FONT_SM)
            .text_color(palette.danger)
            .child(tr!("widget_save_failed", error = message.as_ref()))
            .into_any_element(),
        SaveState::Saving => div()
            .font_family(cx.body_family())
            .text_size(FONT_SM)
            .text_color(palette.text_faint)
            .child(tr!("widget_save_saving"))
            .into_any_element(),
        SaveState::Saved => div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(icon(Icon::CircleCheck, SAVED_ICON, palette.success))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_SM)
                    .text_color(palette.success)
                    .child(tr!("widget_save_all_saved")),
            )
            .into_any_element(),
        SaveState::Unsaved => div()
            .font_family(cx.body_family())
            .text_size(FONT_SM)
            .text_color(palette.warning)
            .child(tr!("widget_save_unsaved"))
            .into_any_element(),
    }
}
