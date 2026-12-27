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

#[cfg(test)]
mod tests {
    use forge_overlay::config::{
        ACCENT_GREEN, ACCENT_GREEN_HEX, ACCENT_MAUVE, ACCENT_MAUVE_HEX, ACCENT_PEACH,
        ACCENT_PEACH_HEX, ACCENT_RED, ACCENT_RED_HEX, ACCENT_SKY, ACCENT_SKY_HEX, ACCENT_YELLOW,
        ACCENT_YELLOW_HEX,
    };

    use super::*;

    const CUSTOM: &str = "#123456";
    const OTHER_CUSTOM: &str = "#abcdef";

    fn names(offered: &[(String, Rgba)]) -> Vec<&str> {
        offered.iter().map(|(name, _)| name.as_str()).collect()
    }

    fn offered(key: &str, saved: &[&str], selected: &str) -> Vec<(String, Rgba)> {
        let saved: Vec<String> = saved.iter().map(|color| (*color).to_owned()).collect();
        offered_colors(key, &saved, selected)
    }

    fn extended(presets: &[&'static str], extra: &[&'static str]) -> Vec<&'static str> {
        presets.iter().chain(extra).copied().collect()
    }

    fn swatch(key: &str, selected: &str) -> ConfigField {
        ConfigField::Swatch {
            key: key.to_owned(),
            gate: None,
            options: Vec::new(),
            selected: selected.to_owned(),
        }
    }

    fn selected_of(field: &ConfigField) -> Option<&str> {
        match field {
            ConfigField::Swatch { selected, .. } => Some(selected),
            _ => None,
        }
    }

    fn alert_kind<T>(body: impl FnOnce(&dyn forge_overlay::OverlayKindDescriptor) -> T) -> T {
        let mut registry = forge_overlay::OverlayKindRegistry::new();
        forge_overlay::register_builtin_kinds(&mut registry).unwrap();
        body(registry.get(forge_overlay::kinds::alert::KIND_ID).unwrap())
    }

    fn tint_of(offered: &[(String, Rgba)], color: &str) -> Option<Rgba> {
        offered
            .iter()
            .find(|(name, _)| name == color)
            .map(|(_, tint)| *tint)
    }

    mod offered_colors {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::main_text(MAIN_TEXT_COLOR, "", MAIN_TEXT_COLOR_OPTIONS)]
        #[case::text(TEXT_COLOR, ACCENT_MAUVE, ACCENT_OPTIONS)]
        #[case::background(BACKGROUND_COLOR, DEFAULT_BACKGROUND_COLOR, BACKGROUND_COLOR_OPTIONS)]
        fn starts_from_field_presets(
            #[case] key: &str,
            #[case] selected: &str,
            #[case] presets: &[&str],
        ) {
            assert_eq!(names(&offered(key, &[], selected)), presets.to_vec());
        }

        #[test]
        fn every_preset_passes_overlay_validation() {
            let refused: Vec<String> = alert_kind(|descriptor| {
                COLOR_FIELD_KEYS
                    .iter()
                    .flat_map(|key| {
                        offered(key, &[], "")
                            .into_iter()
                            .map(move |(name, _)| (*key, name))
                    })
                    .filter(|(key, name)| {
                        let config = OverlayConfig::from([(
                            (*key).to_owned(),
                            forge_types::Variant::String(name.clone()),
                        )]);
                        forge_overlay::validate_overlay_config(descriptor, &config).is_err()
                    })
                    .map(|(key, name)| format!("{key}={name}"))
                    .collect()
            });

            assert_eq!(refused, Vec::<String>::new());
        }

        #[test]
        fn main_text_leads_with_default_white() {
            let untouched = alert_kind(|descriptor| {
                descriptor
                    .default_config()
                    .get(MAIN_TEXT_COLOR)
                    .and_then(forge_types::Variant::as_str)
                    .map(str::to_owned)
            });

            let offered = offered(MAIN_TEXT_COLOR, &[], "");

            assert_eq!(offered.first().map(|(name, _)| name.clone()), untouched);
        }

        #[test]
        fn main_text_leading_swatch_paints_white() {
            let offered = offered(MAIN_TEXT_COLOR, &[], "");

            assert_eq!(
                offered.first().map(|(_, tint)| *tint),
                Some(stored_color_tint("#ffffff"))
            );
        }

        #[rstest]
        #[case::mauve(ACCENT_MAUVE, ACCENT_MAUVE_HEX)]
        #[case::sky(ACCENT_SKY, ACCENT_SKY_HEX)]
        #[case::green(ACCENT_GREEN, ACCENT_GREEN_HEX)]
        #[case::peach(ACCENT_PEACH, ACCENT_PEACH_HEX)]
        #[case::yellow(ACCENT_YELLOW, ACCENT_YELLOW_HEX)]
        #[case::red(ACCENT_RED, ACCENT_RED_HEX)]
        fn named_accent_paints_like_its_background_hex(#[case] name: &str, #[case] hex: &str) {
            let accents = offered(TEXT_COLOR, &[], ACCENT_MAUVE);
            let backgrounds = offered(BACKGROUND_COLOR, &[], DEFAULT_BACKGROUND_COLOR);
            let accent = tint_of(&accents, name).expect("the accent row offers the name");

            assert_eq!(tint_of(&backgrounds, hex), Some(accent));
        }

        #[test]
        fn appends_saved_colors_in_saved_order() {
            assert_eq!(
                names(&offered(TEXT_COLOR, &[OTHER_CUSTOM, CUSTOM], ACCENT_MAUVE)),
                extended(ACCENT_OPTIONS, &[OTHER_CUSTOM, CUSTOM])
            );
        }

        #[rstest]
        #[case::background_hex_preset(
            BACKGROUND_COLOR,
            DEFAULT_BACKGROUND_COLOR,
            BACKGROUND_COLOR_OPTIONS
        )]
        #[case::text_named_preset(TEXT_COLOR, ACCENT_SKY, ACCENT_OPTIONS)]
        fn offers_saved_preset_once(
            #[case] key: &str,
            #[case] selected: &str,
            #[case] presets: &'static [&'static str],
        ) {
            assert_eq!(
                names(&offered(key, &[ACCENT_MAUVE_HEX, CUSTOM], selected)),
                extended(presets, &[CUSTOM])
            );
        }

        #[test]
        fn appends_unsaved_selection_normalized() {
            assert_eq!(
                names(&offered(TEXT_COLOR, &[CUSTOM], "  #ABCDEF ")),
                extended(ACCENT_OPTIONS, &[CUSTOM, OTHER_CUSTOM])
            );
        }

        #[test]
        fn offers_saved_selection_once() {
            assert_eq!(
                names(&offered(TEXT_COLOR, &[CUSTOM], CUSTOM)),
                extended(ACCENT_OPTIONS, &[CUSTOM])
            );
        }

        #[rstest]
        #[case::saved_word("not-a-color", ACCENT_MAUVE)]
        #[case::short_hex_saved_and_selected("#12345", "#12345")]
        #[case::empty("", "")]
        fn skips_untintable_colors(#[case] saved: &str, #[case] selected: &str) {
            assert_eq!(
                names(&offered(TEXT_COLOR, &[saved], selected)),
                ACCENT_OPTIONS.to_vec()
            );
        }
    }

    mod paints_selection {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::same_name(ACCENT_MAUVE, ACCENT_MAUVE, true)]
        #[case::matching_hex(ACCENT_MAUVE, ACCENT_MAUVE_HEX, true)]
        #[case::padded_upper_hex(ACCENT_MAUVE, " #CBA6F7 ", true)]
        #[case::other_preset_hex(ACCENT_SKY, ACCENT_MAUVE_HEX, false)]
        #[case::empty_selection(ACCENT_MAUVE, "", false)]
        #[case::unknown_name(ACCENT_MAUVE, "teal", false)]
        fn lights_preset_matching_selection(
            #[case] name: &str,
            #[case] selected: &str,
            #[case] expected: bool,
        ) {
            assert_eq!(
                paints_selection(name, stored_color_tint(name), selected),
                expected
            );
        }
    }

    mod is_preset_in_every_row {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::accent_hex(ACCENT_MAUVE_HEX, true)]
        #[case::default_background(DEFAULT_BACKGROUND_COLOR, false)]
        #[case::custom(CUSTOM, false)]
        fn holds_only_when_each_row_paints_color(#[case] color: &str, #[case] expected: bool) {
            assert_eq!(is_preset_in_every_row(color), expected);
        }
    }

    mod background_choice {
        use rstest::rstest;

        use super::*;

        #[test]
        fn normalizes_stored_hex() {
            assert_eq!(background_choice(" #ABCDEF "), OTHER_CUSTOM);
        }

        #[rstest]
        #[case::empty("")]
        #[case::accent_name(ACCENT_MAUVE)]
        #[case::short_hex("#12345")]
        #[case::long_hex("#1234567")]
        #[case::non_hex_digits("#gggggg")]
        fn falls_back_to_default_for_non_hex(#[case] stored: &str) {
            assert_eq!(background_choice(stored), DEFAULT_BACKGROUND_COLOR);
        }
    }

    mod settle_background_choice {
        use super::*;

        #[test]
        fn replaces_background_selection() {
            let mut fields = [
                swatch(TEXT_COLOR, ACCENT_MAUVE),
                swatch(BACKGROUND_COLOR, ACCENT_MAUVE),
            ];

            settle_background_choice(&mut fields);

            assert_eq!(selected_of(&fields[1]), Some(DEFAULT_BACKGROUND_COLOR));
        }

        #[test]
        fn keeps_other_field_selection() {
            let mut fields = [
                swatch(TEXT_COLOR, ACCENT_MAUVE),
                swatch(BACKGROUND_COLOR, ACCENT_MAUVE),
            ];

            settle_background_choice(&mut fields);

            assert_eq!(selected_of(&fields[0]), Some(ACCENT_MAUVE));
        }
    }
}

#[cfg(test)]
mod panel_tests {
    use std::collections::HashMap;

    use forge_overlay::config::{ACCENT_MAUVE, ACCENT_SKY};
    use forge_overlay::{ConfigSection, SectionedField};
    use forge_registry::FormField;
    use forge_types::Variant;
    use gpui::{AppContext, TestAppContext, VisualTestContext, size};
    use tokio::runtime::Runtime;

    use super::super::property_panel::tests::launch;
    use super::*;
    use crate::test_support::click_selector;

    const CUSTOM: &str = "#102030";
    const OTHER_CUSTOM: &str = "#405060";
    const CUSTOM_SWATCH: &str = "overlays-panel-text_color-#102030";
    const CUSTOM_REMOVE: &str = "overlays-color-remove-text_color-#102030";
    const CUSTOM_BACKGROUND_REMOVE: &str = "overlays-color-remove-background_color-#102030";
    const PRESET_REMOVE: &str = "overlays-color-remove-text_color-mauve";
    const OFF_LIST_REMOVE: &str = "overlays-color-remove-text_color-#405060";
    const PANEL_SIZE: gpui::Pixels = px(1600.0);

    fn color_specs() -> Vec<SectionedField> {
        vec![
            SectionedField {
                section: ConfigSection::Text,
                delivered: false,
                field: FormField::Swatch {
                    key: TEXT_COLOR,
                    label: "Text color",
                    options: ACCENT_OPTIONS,
                },
            },
            SectionedField {
                section: ConfigSection::Card,
                delivered: false,
                field: FormField::Swatch {
                    key: BORDER_COLOR,
                    label: "Border color",
                    options: ACCENT_OPTIONS,
                },
            },
            SectionedField {
                section: ConfigSection::Card,
                delivered: false,
                field: FormField::Swatch {
                    key: BACKGROUND_COLOR,
                    label: "Background color",
                    options: BACKGROUND_COLOR_OPTIONS,
                },
            },
        ]
    }

    fn colors_config(entries: &[(&str, &str)]) -> OverlayConfig {
        entries
            .iter()
            .map(|(key, color)| ((*key).to_owned(), Variant::String((*color).to_owned())))
            .collect()
    }

    struct Edits {
        removed: Vec<String>,
        _sub: Subscription,
    }

    struct Rig {
        panel: Entity<OverlayPropertyPanel>,
        edits: Entity<Edits>,
        _rt: Runtime,
    }

    fn open(cx: &mut TestAppContext, stored: OverlayConfig, colors: &[&str]) -> Rig {
        let defaults = colors_config(&[
            (TEXT_COLOR, ACCENT_MAUVE),
            (BORDER_COLOR, ACCENT_MAUVE),
            (BACKGROUND_COLOR, DEFAULT_BACKGROUND_COLOR),
        ]);
        let (mut panel_launch, _repo, rt) =
            launch(cx, stored, color_specs(), defaults, HashMap::new());
        panel_launch.custom_accents = colors.iter().map(|color| (*color).to_owned()).collect();
        let panel = cx.new(|cx| OverlayPropertyPanel::new(panel_launch, cx));
        let edits = cx.new(|cx| Edits {
            removed: Vec::new(),
            _sub: cx.subscribe(&panel, |this: &mut Edits, _panel, event, _cx| {
                if let AccentListEdit::Remove(color) = event {
                    this.removed.push(color.clone());
                }
            }),
        });
        Rig {
            panel,
            edits,
            _rt: rt,
        }
    }

    impl Rig {
        fn remove(&self, key: &'static str, color: &str, cx: &mut TestAppContext) {
            self.panel
                .update(cx, |panel, cx| panel.remove_color(key, color, cx));
            cx.run_until_parked();
        }

        fn offers(&self, key: &str, color: &str, cx: &TestAppContext) -> bool {
            self.panel.read_with(cx, |panel, _| {
                panel.fields.iter().any(|field| match field {
                    ConfigField::Swatch {
                        key: field_key,
                        options,
                        ..
                    } => field_key == key && options.iter().any(|(known, _)| known == color),
                    _ => false,
                })
            })
        }

        fn selected(&self, key: &str, cx: &TestAppContext) -> String {
            self.panel.read_with(cx, |panel, _| {
                panel.selected_color(key).unwrap_or_default().to_owned()
            })
        }

        fn removable(&self, key: &str, color: &str, cx: &TestAppContext) -> bool {
            self.panel
                .read_with(cx, |panel, _| panel.removable_color(key, color))
        }

        fn removed(&self, cx: &TestAppContext) -> Vec<String> {
            self.edits.read_with(cx, |edits, _| edits.removed.clone())
        }
    }

    fn reset_rig(cx: &mut TestAppContext) -> Rig {
        let rig = open(
            cx,
            colors_config(&[(TEXT_COLOR, CUSTOM), (BACKGROUND_COLOR, CUSTOM)]),
            &[CUSTOM, OTHER_CUSTOM],
        );
        rig.panel.update(cx, |panel, cx| {
            panel.set_custom_accents(vec![OTHER_CUSTOM.to_owned()], cx);
            panel.adopt_color_reset(OverlayConfig::new(), CUSTOM, cx);
        });
        rig
    }

    mod remove_request {
        use super::*;

        #[gpui::test]
        fn emits_listed_color(cx: &mut TestAppContext) {
            let rig = open(cx, colors_config(&[(TEXT_COLOR, CUSTOM)]), &[CUSTOM]);

            rig.remove(TEXT_COLOR, CUSTOM, cx);

            assert_eq!(rig.removed(cx), vec![CUSTOM.to_owned()]);
        }

        #[gpui::test]
        fn keeps_selection_until_answered(cx: &mut TestAppContext) {
            let rig = open(cx, colors_config(&[(TEXT_COLOR, CUSTOM)]), &[CUSTOM]);

            rig.remove(TEXT_COLOR, CUSTOM, cx);

            assert_eq!(
                (
                    rig.selected(TEXT_COLOR, cx),
                    rig.offers(TEXT_COLOR, CUSTOM, cx)
                ),
                (CUSTOM.to_owned(), true)
            );
        }

        #[rstest::rstest]
        #[case::off_list_color(TEXT_COLOR, CUSTOM)]
        #[case::text_preset(TEXT_COLOR, ACCENT_MAUVE)]
        #[case::background_preset(BACKGROUND_COLOR, DEFAULT_BACKGROUND_COLOR)]
        fn emits_nothing_for_unlisted_color(#[case] key: &'static str, #[case] color: &str) {
            let mut cx = TestAppContext::single();
            let rig = open(
                &mut cx,
                colors_config(&[(TEXT_COLOR, CUSTOM)]),
                &[OTHER_CUSTOM],
            );

            rig.remove(key, color, &mut cx);

            assert!(rig.removed(&cx).is_empty());
        }
    }

    mod committed_reset {
        use super::*;

        #[gpui::test]
        fn returns_fields_to_defaults(cx: &mut TestAppContext) {
            let rig = reset_rig(cx);

            assert_eq!(
                (
                    rig.selected(TEXT_COLOR, cx),
                    rig.selected(BACKGROUND_COLOR, cx)
                ),
                (ACCENT_MAUVE.to_owned(), DEFAULT_BACKGROUND_COLOR.to_owned())
            );
        }

        #[gpui::test]
        fn drops_reset_color_swatch_from_both_fields(cx: &mut TestAppContext) {
            let rig = reset_rig(cx);

            assert_eq!(
                (
                    rig.offers(TEXT_COLOR, CUSTOM, cx),
                    rig.offers(BACKGROUND_COLOR, CUSTOM, cx)
                ),
                (false, false)
            );
        }

        #[gpui::test]
        fn keeps_other_listed_swatch(cx: &mut TestAppContext) {
            let rig = reset_rig(cx);

            assert!(rig.offers(TEXT_COLOR, OTHER_CUSTOM, cx));
        }

        #[gpui::test]
        fn leaves_panel_without_pending_edit(cx: &mut TestAppContext) {
            let rig = reset_rig(cx);

            rig.panel.read_with(cx, |panel, cx| {
                assert_eq!(panel.pending_config(cx), panel.stored);
            });
        }

        #[gpui::test]
        fn keeps_field_holding_another_color(cx: &mut TestAppContext) {
            let kept = colors_config(&[(BACKGROUND_COLOR, OTHER_CUSTOM)]);
            let rig = open(
                cx,
                colors_config(&[(TEXT_COLOR, CUSTOM), (BACKGROUND_COLOR, OTHER_CUSTOM)]),
                &[CUSTOM, OTHER_CUSTOM],
            );

            rig.panel
                .update(cx, |panel, cx| panel.adopt_color_reset(kept, CUSTOM, cx));

            assert_eq!(rig.selected(BACKGROUND_COLOR, cx), OTHER_CUSTOM);
        }
    }

    mod off_list_color {
        use super::*;

        #[gpui::test]
        fn stays_offered_when_selected(cx: &mut TestAppContext) {
            let rig = open(cx, colors_config(&[(TEXT_COLOR, CUSTOM)]), &[]);

            assert_eq!(
                (
                    rig.selected(TEXT_COLOR, cx),
                    rig.offers(TEXT_COLOR, CUSTOM, cx)
                ),
                (CUSTOM.to_owned(), true)
            );
        }

        #[gpui::test]
        fn is_not_removable(cx: &mut TestAppContext) {
            let rig = open(cx, colors_config(&[(TEXT_COLOR, CUSTOM)]), &[]);

            assert!(!rig.removable(TEXT_COLOR, CUSTOM, cx));
        }

        #[gpui::test]
        fn drops_after_another_pick(cx: &mut TestAppContext) {
            let rig = open(cx, colors_config(&[(TEXT_COLOR, CUSTOM)]), &[]);

            rig.panel.update(cx, |panel, cx| {
                panel.pick_swatch(TEXT_COLOR.to_owned(), ACCENT_SKY.to_owned(), cx);
            });

            assert!(!rig.offers(TEXT_COLOR, CUSTOM, cx));
        }
    }

    mod removable_color {
        use super::*;

        #[rstest::rstest]
        #[case::custom_in_text(CUSTOM, TEXT_COLOR, true)]
        #[case::custom_in_background(CUSTOM, BACKGROUND_COLOR, true)]
        #[case::background_preset_in_text(DEFAULT_BACKGROUND_COLOR, TEXT_COLOR, true)]
        #[case::background_preset_in_background(DEFAULT_BACKGROUND_COLOR, BACKGROUND_COLOR, false)]
        #[case::named_preset_hex_in_text("#cba6f7", TEXT_COLOR, false)]
        fn follows_field_presets(#[case] listed: &str, #[case] key: &str, #[case] expected: bool) {
            let mut cx = TestAppContext::single();
            let rig = open(
                &mut cx,
                colors_config(&[(TEXT_COLOR, ACCENT_SKY)]),
                &[listed],
            );

            assert_eq!(rig.removable(key, listed, &cx), expected);
        }
    }

    struct Shown<'a> {
        panel: Entity<OverlayPropertyPanel>,
        edits: Entity<Edits>,
        vcx: &'a mut VisualTestContext,
        _rt: Runtime,
    }

    fn show<'a>(cx: &'a mut TestAppContext, stored: OverlayConfig, colors: &[&str]) -> Shown<'a> {
        let defaults = colors_config(&[
            (TEXT_COLOR, ACCENT_MAUVE),
            (BORDER_COLOR, ACCENT_MAUVE),
            (BACKGROUND_COLOR, DEFAULT_BACKGROUND_COLOR),
        ]);
        let (mut panel_launch, _repo, rt) =
            launch(cx, stored, color_specs(), defaults, HashMap::new());
        panel_launch.custom_accents = colors.iter().map(|color| (*color).to_owned()).collect();
        let (panel, vcx) =
            cx.add_window_view(|_window, cx| OverlayPropertyPanel::new(panel_launch, cx));
        vcx.simulate_resize(size(PANEL_SIZE, PANEL_SIZE));
        let edits = vcx.update(|_window, cx| {
            cx.new(|cx| Edits {
                removed: Vec::new(),
                _sub: cx.subscribe(&panel, |this: &mut Edits, _panel, event, _cx| {
                    if let AccentListEdit::Remove(color) = event {
                        this.removed.push(color.clone());
                    }
                }),
            })
        });
        vcx.run_until_parked();
        Shown {
            panel,
            edits,
            vcx,
            _rt: rt,
        }
    }

    impl Shown<'_> {
        fn removed(&mut self) -> Vec<String> {
            let edits = self.edits.clone();
            self.vcx
                .update(|_window, cx| edits.read(cx).removed.clone())
        }

        fn selected(&mut self, key: &str) -> String {
            let panel = self.panel.clone();
            self.vcx.update(|_window, cx| {
                panel
                    .read(cx)
                    .selected_color(key)
                    .unwrap_or_default()
                    .to_owned()
            })
        }
    }

    mod remove_control {
        use super::*;

        #[gpui::test]
        fn click_emits_remove(cx: &mut TestAppContext) {
            let mut shown = show(cx, colors_config(&[(TEXT_COLOR, ACCENT_SKY)]), &[CUSTOM]);

            click_selector(shown.vcx, CUSTOM_REMOVE);
            shown.vcx.run_until_parked();

            assert_eq!(shown.removed(), vec![CUSTOM.to_owned()]);
        }

        #[gpui::test]
        fn click_keeps_selection(cx: &mut TestAppContext) {
            let mut shown = show(cx, colors_config(&[(TEXT_COLOR, ACCENT_SKY)]), &[CUSTOM]);

            click_selector(shown.vcx, CUSTOM_REMOVE);
            shown.vcx.run_until_parked();

            assert_eq!(shown.selected(TEXT_COLOR), ACCENT_SKY);
        }

        #[rstest::rstest]
        #[case::custom_text(CUSTOM_REMOVE, true)]
        #[case::custom_background(CUSTOM_BACKGROUND_REMOVE, true)]
        #[case::preset_hidden(PRESET_REMOVE, false)]
        #[case::off_list_hidden(OFF_LIST_REMOVE, false)]
        fn paints_only_on_listed_colors(#[case] selector: &'static str, #[case] painted: bool) {
            let mut cx = TestAppContext::single();
            let shown = show(
                &mut cx,
                colors_config(&[(TEXT_COLOR, OTHER_CUSTOM)]),
                &[CUSTOM],
            );

            assert_eq!(shown.vcx.debug_bounds(selector).is_some(), painted);
        }
    }

    mod swatch_click {
        use super::*;

        #[gpui::test]
        fn selects_removable_swatch(cx: &mut TestAppContext) {
            let mut shown = show(cx, colors_config(&[(TEXT_COLOR, ACCENT_SKY)]), &[CUSTOM]);

            click_selector(shown.vcx, CUSTOM_SWATCH);
            shown.vcx.run_until_parked();

            assert_eq!(shown.selected(TEXT_COLOR), CUSTOM);
        }

        #[gpui::test]
        fn removes_nothing(cx: &mut TestAppContext) {
            let mut shown = show(cx, colors_config(&[(TEXT_COLOR, ACCENT_SKY)]), &[CUSTOM]);

            click_selector(shown.vcx, CUSTOM_SWATCH);
            shown.vcx.run_until_parked();

            assert!(shown.removed().is_empty());
        }
    }
}
