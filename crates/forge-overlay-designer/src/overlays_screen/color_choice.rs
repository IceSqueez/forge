use forge_components::design_rems;
use forge_components::{
    Density, ForgePalette, Icon, InputEvent, Radius, Spacing, TextInput, icon_button,
    secondary_button, spacing, tr,
};
use forge_overlay::config::{
    ACCENT_OPTIONS, BACKGROUND_COLOR, BACKGROUND_COLOR_OPTIONS, BORDER_COLOR,
    DEFAULT_BACKGROUND_COLOR, MAIN_TEXT_COLOR, MAIN_TEXT_COLOR_OPTIONS, TEXT_COLOR,
};
use forge_overlay::{PreviewAccent, hex_color_channels};
use forge_storage::OverlayConfig;
use gpui::Rems;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Rgba, SharedString, Subscription, Window, div,
    prelude::*, px,
};

use super::custom_accents::normalized_accent;
use super::kind_visuals::accent_color;
use super::property_panel::{AccentListEdit, OverlayPropertyPanel};
use forge_form_kit::{
    ConfigField, ConfigFieldHandlers, SwatchTile, read_text, swatch_row, swatch_tile,
};

const COLOR_INPUT_PLACEHOLDER: &str = "#ff8800";
const SWATCH_ID_PREFIX: &str = "overlays-panel";
const REMOVE_BADGE: Rems = design_rems(14.0);
const REMOVE_GLYPH: Rems = design_rems(10.0);
const REMOVE_BADGE_OVERHANG: Rems = design_rems(-5.0);
pub(super) const COLOR_FIELD_KEYS: [&str; 4] =
    [MAIN_TEXT_COLOR, TEXT_COLOR, BORDER_COLOR, BACKGROUND_COLOR];

struct ColorEntry {
    key: &'static str,
    input: Entity<TextInput>,
    rejected: bool,
    _sub: Subscription,
}

pub(super) struct ColorChoices {
    saved: Vec<String>,
    entries: Vec<ColorEntry>,
}

impl ColorChoices {
    pub(super) fn new(
        saved: Vec<String>,
        fields: &[ConfigField],
        cx: &mut Context<OverlayPropertyPanel>,
    ) -> Self {
        let entries = COLOR_FIELD_KEYS
            .into_iter()
            .filter(|key| fields.iter().any(|field| field.key() == *key))
            .map(|key| ColorEntry::new(key, cx))
            .collect();
        Self { saved, entries }
    }

    fn entry(&self, key: &str) -> Option<&ColorEntry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    fn set_rejected(&mut self, key: &str, rejected: bool) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.key == key) {
            entry.rejected = rejected;
        }
    }

    pub(super) fn rejected(&self, key: &str) -> bool {
        self.entry(key).is_some_and(|entry| entry.rejected)
    }

    fn is_saved(&self, color: &str) -> bool {
        self.saved.iter().any(|saved| saved == color)
    }
}

impl ColorEntry {
    fn new(key: &'static str, cx: &mut Context<OverlayPropertyPanel>) -> Self {
        let input = cx.new(|cx| TextInput::new(COLOR_INPUT_PLACEHOLDER, cx));
        let sub = cx.subscribe(&input, move |panel, _input, event: &InputEvent, cx| {
            panel.on_color_input_event(key, event, cx);
        });
        Self {
            key,
            input,
            rejected: false,
            _sub: sub,
        }
    }
}

pub(super) fn stored_color_tint(color: &str) -> Rgba {
    accent_color(PreviewAccent::from_stored(color))
}

fn presets_of(key: &str) -> &'static [&'static str] {
    match key {
        MAIN_TEXT_COLOR => MAIN_TEXT_COLOR_OPTIONS,
        BACKGROUND_COLOR => BACKGROUND_COLOR_OPTIONS,
        _ => ACCENT_OPTIONS,
    }
}

fn preset_colors(key: &str) -> Vec<(String, Rgba)> {
    presets_of(key)
        .iter()
        .map(|color| ((*color).to_owned(), stored_color_tint(color)))
        .collect()
}

fn is_preset(key: &str, color: &str) -> bool {
    let tint = stored_color_tint(color);
    preset_colors(key).iter().any(|(_, preset)| *preset == tint)
}

fn is_preset_in_every_row(color: &str) -> bool {
    COLOR_FIELD_KEYS.iter().all(|key| is_preset(key, color))
}

fn paints_selection(name: &str, tint: Rgba, selected: &str) -> bool {
    name == selected
        || normalized_accent(selected).is_some_and(|hex| stored_color_tint(&hex) == tint)
}

pub(super) fn offered_colors(key: &str, saved: &[String], selected: &str) -> Vec<(String, Rgba)> {
    let mut offered = preset_colors(key);
    let chosen = normalized_accent(selected).filter(|color| !saved.contains(color));
    for color in saved.iter().cloned().chain(chosen) {
        if hex_color_channels(&color).is_none() {
            continue;
        }
        let tint = stored_color_tint(&color);
        if !offered.iter().any(|(_, known)| *known == tint) {
            offered.push((color, tint));
        }
    }
    offered
}

fn background_choice(stored: &str) -> String {
    normalized_accent(stored).unwrap_or_else(|| DEFAULT_BACKGROUND_COLOR.to_owned())
}

pub(super) fn settle_background_choice(fields: &mut [ConfigField]) {
    for field in fields {
        if let ConfigField::Swatch { key, selected, .. } = field
            && key == BACKGROUND_COLOR
        {
            *selected = background_choice(selected);
        }
    }
}

impl OverlayPropertyPanel {
    pub(super) fn set_custom_accents(&mut self, colors: Vec<String>, cx: &mut Context<Self>) {
        self.colors.saved = colors;
        self.refresh_color_options();
        cx.notify();
    }

    pub(super) fn selected_color(&self, wanted: &str) -> Option<&str> {
        self.fields.iter().find_map(|field| match field {
            ConfigField::Swatch { key, selected, .. } if key == wanted => Some(selected.as_str()),
            _ => None,
        })
    }

    pub(super) fn refresh_color_options(&mut self) {
        for field in &mut self.fields {
            if let ConfigField::Swatch {
                key,
                options,
                selected,
                ..
            } = field
                && COLOR_FIELD_KEYS.contains(&key.as_str())
            {
                *options = offered_colors(key, &self.colors.saved, selected);
            }
        }
    }

    fn on_color_input_event(
        &mut self,
        key: &'static str,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Submitted(_) => self.add_typed_color(key, cx),
            _ => {
                self.colors.set_rejected(key, false);
                cx.notify();
            }
        }
    }

    fn add_typed_color(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some(input) = self.colors.entry(key).map(|entry| entry.input.clone()) else {
            return;
        };
        let Some(color) = normalized_accent(input.read(cx).content()) else {
            self.colors.set_rejected(key, true);
            cx.notify();
            return;
        };
        self.colors.set_rejected(key, false);
        input.update(cx, |input, cx| input.set_content("", cx));
        self.pick_swatch(key.to_owned(), color.clone(), cx);
        if !is_preset_in_every_row(&color) {
            cx.emit(AccentListEdit::Add(color));
        }
    }

    fn remove_color(&mut self, key: &str, color: &str, cx: &mut Context<Self>) {
        if self.removable_color(key, color) {
            cx.emit(AccentListEdit::Remove(color.to_owned()));
        }
    }

    pub(super) fn adopt_color_reset(
        &mut self,
        stored: OverlayConfig,
        color: &str,
        cx: &mut Context<Self>,
    ) {
        for field in &mut self.fields {
            if let ConfigField::Swatch { key, selected, .. } = field
                && COLOR_FIELD_KEYS.contains(&key.as_str())
                && normalized_accent(selected).as_deref() == Some(color)
            {
                *selected = read_text(&self.defaults, key);
            }
        }
        self.stored = stored;
        self.refresh_color_options();
        cx.notify();
    }

    fn removable_color(&self, key: &str, color: &str) -> bool {
        self.colors.is_saved(color) && !is_preset(key, color)
    }

    fn removable_swatch(
        &self,
        key: &'static str,
        color: &str,
        swatch: AnyElement,
        palette: &ForgePalette,
        view: &Entity<Self>,
    ) -> AnyElement {
        let group = SharedString::from(format!("overlays-color-swatch-{key}-{color}"));
        let view = view.clone();
        let picked = color.to_owned();
        let remove = icon_button(Icon::X, palette)
            .square(REMOVE_BADGE)
            .glyph_size(REMOVE_GLYPH)
            .corner(Radius::Pill)
            .fill(palette.elevated, palette.text_primary)
            .hover_fill(palette.danger)
            .tooltip(tr!("overlays_accent_remove"))
            .revealed_by(group.clone())
            .on_click(
                SharedString::from(format!("overlays-color-remove-{key}-{color}")),
                move |_: &ClickEvent, _window: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.remove_color(key, &picked, cx));
                },
            );
        div()
            .relative()
            .group(group)
            .child(swatch)
            .child(
                div()
                    .absolute()
                    .top(REMOVE_BADGE_OVERHANG)
                    .right(REMOVE_BADGE_OVERHANG)
                    .child(remove),
            )
            .into_any_element()
    }

    pub(super) fn color_control(
        &self,
        field: &ConfigField,
        palette: &ForgePalette,
        view: &Entity<Self>,
        handlers: &ConfigFieldHandlers<Self>,
        density: Density,
    ) -> Option<AnyElement> {
        let entry = self.colors.entry(field.key())?;
        let key = entry.key;
        let ConfigField::Swatch {
            options, selected, ..
        } = field
        else {
            return None;
        };
        let swatches = options
            .iter()
            .fold(swatch_row(density), |row, (name, tint)| {
                let swatch = swatch_tile(
                    SwatchTile {
                        key,
                        name,
                        tint: *tint,
                        selected: paints_selection(name, *tint, selected),
                        id_prefix: SWATCH_ID_PREFIX,
                    },
                    palette,
                    view,
                    handlers.pick,
                )
                .into_any_element();
                row.child(if self.removable_color(key, name) {
                    self.removable_swatch(key, name, swatch, palette, view)
                } else {
                    swatch
                })
            });
        let add_view = view.clone();
        let add = secondary_button(tr!("overlays_accent_add"), palette).on_click(
            SharedString::from(format!("overlays-color-add-{key}")),
            move |_: &ClickEvent, _window: &mut Window, cx: &mut App| {
                add_view.update(cx, |this, cx| this.add_typed_color(key, cx));
            },
        );
        let add_row = div()
            .mt(spacing(Spacing::Xs, density))
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(div().flex_1().min_w(px(0.0)).child(entry.input.clone()))
            .child(add);
        Some(
            div()
                .flex()
                .flex_col()
                .child(swatches)
                .child(add_row)
                .into_any_element(),
        )
    }
}
