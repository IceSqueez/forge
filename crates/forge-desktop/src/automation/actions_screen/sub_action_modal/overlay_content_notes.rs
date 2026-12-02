use super::EditSubActionForm;
use super::field_grid::{with_field_helper, with_field_warning};
use crate::shared::config_form::ConfigField;
use forge_components::{Density, ForgePalette, tr};
use forge_overlay::OVERLAY_SEND_KIND_ID;
use gpui::{AnyElement, App, Context, IntoElement, div};

impl EditSubActionForm {
    pub(super) fn watch_delivered_content(&mut self, cx: &mut Context<Self>) {
        self.content_watch.clear();
        if self.kind_id != OVERLAY_SEND_KIND_ID {
            return;
        }
        let mut watched = Vec::new();
        for field in &self.fields[self.base_field_count..] {
            match field {
                ConfigField::Input { input, .. } => {
                    watched.push(cx.observe(input, |_, _, cx| cx.notify()));
                }
                ConfigField::Area { area, .. } => {
                    watched.push(cx.observe(area, |_, _, cx| cx.notify()));
                }
                _ => {}
            }
        }
        self.content_watch = watched;
    }

    pub(super) fn delivered_content_is_blank(&self, cx: &App) -> Option<bool> {
        if self.kind_id != OVERLAY_SEND_KIND_ID {
            return None;
        }
        let mut any_field = false;
        for field in &self.fields[self.base_field_count..] {
            let text = match field {
                ConfigField::Input { input, .. } => input.read(cx).content().to_owned(),
                ConfigField::Area { area, .. } => area.read(cx).content().to_owned(),
                _ => continue,
            };
            any_field = true;
            if !text.trim().is_empty() {
                return Some(false);
            }
        }
        any_field.then_some(true)
    }

    pub(super) fn overlay_content_notes(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Vec<AnyElement> {
        let Some(all_blank) = self.delivered_content_is_blank(cx) else {
            return Vec::new();
        };
        let mut notes = vec![with_field_helper(
            div().into_any_element(),
            tr!("actions_overlay_content_helper"),
            palette,
            density,
            cx,
        )];
        if all_blank {
            notes.push(with_field_warning(
                div().into_any_element(),
                tr!("actions_overlay_content_blank_warning"),
                palette,
                density,
                cx,
            ));
        }
        notes
    }
}
