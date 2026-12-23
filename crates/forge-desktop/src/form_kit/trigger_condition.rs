use forge_components::{ActivePresentation, Density, ForgePalette, Spacing, spacing, tr};
use forge_registry::{TriggerCategory, TriggerKindDescriptor};
use forge_types::TriggerConfig;
use gpui::{AnyElement, App, div, prelude::*};

use crate::form_kit::config_form::FILL_VAL_FS;
use crate::shared::user_text::resolve_user_text;

fn is_timer(descriptor: &dyn TriggerKindDescriptor) -> bool {
    descriptor.category() == TriggerCategory::Timer
}

pub(crate) fn cooldown_applies(descriptor: Option<&dyn TriggerKindDescriptor>) -> bool {
    !descriptor.is_some_and(is_timer)
}

pub(crate) fn condition_display(
    descriptor: Option<&dyn TriggerKindDescriptor>,
    config: &TriggerConfig,
) -> String {
    descriptor
        .map(|d| resolve_user_text(&d.condition_display(config)).primary)
        .unwrap_or_default()
}

pub(crate) fn timer_field_hints(
    descriptor: Option<&dyn TriggerKindDescriptor>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    if !descriptor.is_some_and(is_timer) {
        return None;
    }
    let hints = [
        tr!("triggers_timer_hint_interval"),
        tr!("triggers_timer_hint_live"),
        tr!("triggers_timer_hint_messages"),
    ];
    Some(
        div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Xxs, density))
            .font_family(cx.body_family())
            .text_size(FILL_VAL_FS)
            .text_color(palette.text_faint)
            .children(hints.into_iter().map(|hint| div().child(hint)))
            .into_any_element(),
    )
}
