use std::path::Path;
use std::sync::Arc;

use forge_components::{ActivePresentation, ForgePalette};
use forge_overlay::config::ICON;
use forge_overlay::effective_overlay_config;
use forge_storage::OverlayDefinition;
use gpui::{App, Context, Entity, Rgba};

use super::OverlaysView;
use super::property_panel::{IconPickRequested, OverlayPropertyPanel};
use crate::form_kit::icon_choice::{IconChoice, IconPickResult, icon_art, icon_choice};
use crate::form_kit::icon_picker_host::{IconHostEvent, IconPickerHost};

impl OverlaysView {
    fn icon_accent(&self, palette: &ForgePalette) -> Rgba {
        self.selected_definition()
            .map(|definition| self.visuals(definition, palette).page_accent)
            .unwrap_or(palette.brand)
    }

    pub(super) fn on_icon_pick_requested(
        &mut self,
        _view: Entity<OverlayPropertyPanel>,
        event: &IconPickRequested,
        cx: &mut Context<Self>,
    ) {
        let key = event.key.clone();
        let palette = cx.palette();
        let accent = self.icon_accent(&palette);
        self.icon_host.update(cx, |host, cx| {
            host.open_picker(key, accent, cx);
            host.load_images(cx);
        });
    }

    pub(super) fn on_icon_host_event(
        &mut self,
        _host: Entity<IconPickerHost>,
        event: &IconHostEvent,
        cx: &mut Context<Self>,
    ) {
        if let IconHostEvent::ImagesChanged = event {
            self.sync_preview(cx);
            cx.notify();
        }
        let Some(panel) = self.editor.panel.as_ref().map(|open| open.view.clone()) else {
            return;
        };
        match event {
            IconHostEvent::ImagesChanged => {
                let images = self.icon_host.read(cx).images().to_vec();
                panel.update(cx, |panel, cx| panel.set_icon_images(images, cx));
            }
            IconHostEvent::Picked { key, value } => panel.update(cx, |panel, cx| {
                panel.settle_icon_pick(key.clone(), IconPickResult::Chosen(value.clone()), cx);
            }),
            IconHostEvent::ImportStarted { key } => {
                panel.update(cx, |panel, cx| panel.begin_icon_import(key.clone(), cx));
            }
            IconHostEvent::ImportCancelled { key } => {
                panel.update(cx, |panel, cx| panel.cancel_icon_import(key.clone(), cx));
            }
            IconHostEvent::ImportSettled { key, outcome } => {
                panel.update(cx, |panel, cx| {
                    panel.settle_icon_import(key.clone(), outcome.clone(), cx);
                });
            }
        }
    }

    pub(super) fn preview_icon(
        &self,
        definition: &OverlayDefinition,
        cx: &App,
    ) -> Option<forge_components::GlyphArt> {
        let descriptor = self.handles.kinds.get(&definition.kind_id)?;
        let config = effective_overlay_config(descriptor, &definition.config);
        let stored = config.get(ICON).and_then(forge_types::Variant::as_str)?;
        icon_art(&icon_choice(stored, self.icon_host.read(cx).images()))
    }

    pub(super) fn preview_image(
        &self,
        definition: &OverlayDefinition,
        key: &str,
        cx: &App,
    ) -> Option<Arc<Path>> {
        let descriptor = self.handles.kinds.get(&definition.kind_id)?;
        let config = effective_overlay_config(descriptor, &definition.config);
        let stored = config.get(key).and_then(forge_types::Variant::as_str)?;
        match icon_choice(stored, self.icon_host.read(cx).images()) {
            IconChoice::Image(image) => Some(Arc::clone(&image.path)),
            IconChoice::None | IconChoice::Glyph(_) | IconChoice::Unresolved(_) => None,
        }
    }
}
