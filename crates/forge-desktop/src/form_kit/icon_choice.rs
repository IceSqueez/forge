use forge_components::GridScope;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, BORDER_THIN, Density, ForgePalette, GlyphArt, GridPickerGroup,
    GridPickerItem, GridPickerItemState, Icon, Radius, Spacing, design_rems, glyph_art, icon,
    radius, scaled, spacing, tr,
};
use forge_overlay::{
    CURATED_ICONS, CuratedIcon, IconCategory, IconValue, MediaSlot, curated_icon, image_reference,
    media_slot, read_icon_value,
};
use forge_storage::settings::core_settings::PICKER_FAVORITES_ICONS;
use forge_storage::{MediaBlob, MediaBlobId, MediaFormat, MediaKind, StorageError};
use forge_types::MessageRef;
use gpui::{App, Div, Rems, Rgba, SharedString, div, prelude::*, px};

use crate::form_kit::clip_messages::storage_refusal_message;
use crate::form_kit::config_form::{CHOICE_GLYPH, CHOICE_PAD_H, CHOICE_PAD_V, FILL_VAL_FS};
use crate::form_kit::picker_favorites::FavoritesList;
use crate::shared::user_text::resolve_message;

const NO_ICON_ID: &str = "forge-icon-none";
const IMPORT_ICON_ID: &str = "forge-icon-import";

const IMPORTED_SCOPE: &str = "imported";
const WORD_SEPARATOR: &str = ", ";

const FIELD_TILE: Rems = design_rems(22.0);
const FIELD_TILE_RADIUS: Rems = radius(Radius::Sm);
const FIELD_ART: Rems = design_rems(13.0);

#[derive(Clone)]
pub(crate) enum IconPickResult {
    Chosen(String),
    Refused(String),
}

pub(super) const PICK_TILE: Rems = design_rems(44.0);
pub(super) const PICK_ART: Rems = design_rems(22.0);

#[derive(Clone, PartialEq)]
pub(crate) struct IconImage {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) format: MediaFormat,
    pub(crate) path: Arc<Path>,
}

pub(crate) enum IconChoice<'a> {
    None,
    Glyph(&'static CuratedIcon),
    Image(&'a IconImage),
    Unresolved(&'a str),
}

pub(crate) fn icon_choice<'a>(stored: &'a str, images: &'a [IconImage]) -> IconChoice<'a> {
    match read_icon_value(stored) {
        IconValue::Empty => IconChoice::None,
        IconValue::Glyph(name) => {
            curated_icon(name).map_or(IconChoice::Unresolved(name), IconChoice::Glyph)
        }
        IconValue::Image(id) => images
            .iter()
            .find(|image| image.id == id)
            .map_or(IconChoice::Unresolved(id), IconChoice::Image),
    }
}

pub(crate) fn icon_art(choice: &IconChoice<'_>) -> Option<GlyphArt> {
    match choice {
        IconChoice::None | IconChoice::Unresolved(_) => None,
        IconChoice::Glyph(glyph) => Some(GlyphArt::Svg(glyph.bytes())),
        IconChoice::Image(image) => Some(GlyphArt::Image(Arc::clone(&image.path))),
    }
}

fn glyph_label(glyph: &CuratedIcon) -> String {
    resolve_message(&MessageRef::from(glyph.label_code())).inline()
}

fn icon_label(choice: &IconChoice<'_>) -> String {
    match choice {
        IconChoice::None => tr!("overlays_icon_none"),
        IconChoice::Glyph(glyph) => glyph_label(glyph),
        IconChoice::Image(image) => image.label.clone(),
        IconChoice::Unresolved(value) => (*value).to_owned(),
    }
}

pub(super) enum IconPick {
    Import,
    Store(String),
}

pub(crate) const ICON_FAVORITES: FavoritesList = FavoritesList {
    setting: &PICKER_FAVORITES_ICONS,
    from_stored: known_icon_favorites,
};

fn known_icon_favorites(stored: Vec<String>) -> HashSet<SharedString> {
    stored
        .into_iter()
        .filter(|id| names_a_card(id))
        .map(SharedString::from)
        .collect()
}

fn names_a_card(id: &str) -> bool {
    match read_icon_value(id) {
        IconValue::Empty => false,
        IconValue::Image(_) => true,
        IconValue::Glyph(name) => {
            matches!(name, NO_ICON_ID | IMPORT_ICON_ID) || curated_icon(name).is_some()
        }
    }
}

pub(super) fn picked_icon(id: &str) -> IconPick {
    match id {
        IMPORT_ICON_ID => IconPick::Import,
        NO_ICON_ID => IconPick::Store(String::new()),
        chosen => IconPick::Store(chosen.to_owned()),
    }
}

pub(super) fn image_dialog_extensions() -> Vec<&'static str> {
    MediaFormat::ACCEPTED
        .iter()
        .copied()
        .filter(|format| format.kind() == MediaKind::Image)
        .map(MediaFormat::as_str)
        .collect()
}

pub(super) fn import_outcome(result: Result<MediaBlob, StorageError>) -> IconPickResult {
    match result {
        Ok(blob) if blob.format.kind() == MediaKind::Image => {
            IconPickResult::Chosen(image_reference(blob.id.as_str()))
        }
        Ok(blob) => IconPickResult::Refused(tr!(
            "overlays_icon_import_not_image",
            file = blob.label.as_str(),
            format = blob.format.as_str()
        )),
        Err(error) => IconPickResult::Refused(storage_refusal_message(&error)),
    }
}

pub(super) fn image_rows(blobs: Vec<MediaBlob>) -> Vec<(MediaBlobId, MediaBlob)> {
    blobs
        .into_iter()
        .filter(|blob| blob.format.kind() == MediaKind::Image)
        .map(|blob| (blob.id.clone(), blob))
        .collect()
}

fn category_label(category: IconCategory) -> String {
    match category {
        IconCategory::Support => tr!("overlays_icon_category_support"),
        IconCategory::Celebration => tr!("overlays_icon_category_celebration"),
        IconCategory::Community => tr!("overlays_icon_category_community"),
        IconCategory::Stream => tr!("overlays_icon_category_stream"),
        IconCategory::Play => tr!("overlays_icon_category_play"),
        IconCategory::Goals => tr!("overlays_icon_category_goals"),
        IconCategory::Nature => tr!("overlays_icon_category_nature"),
    }
}

fn category_dot(category: IconCategory, palette: &ForgePalette) -> Rgba {
    match category {
        IconCategory::Support => palette.danger,
        IconCategory::Celebration => palette.warning,
        IconCategory::Community => palette.info,
        IconCategory::Stream => palette.theme_brand,
        IconCategory::Play => palette.success,
        IconCategory::Goals => palette.accent_peach,
        IconCategory::Nature => palette.accent_teal,
    }
}

pub(super) fn offers_library_images_only(key: &str) -> bool {
    media_slot(key) == Some(MediaSlot::Image)
}

pub(super) fn picker_groups(
    key: &str,
    images: &[IconImage],
    accent: Rgba,
    palette: &ForgePalette,
) -> Vec<GridPickerGroup> {
    if offers_library_images_only(key) {
        image_groups(images, accent, palette)
    } else {
        icon_groups(images, accent, palette)
    }
}

fn empty_group(name: String, desc: String, palette: &ForgePalette) -> GridPickerGroup {
    GridPickerGroup {
        label: name.clone().into(),
        dot_color: palette.text_muted,
        scope: GridScope::Leading,
        items: vec![GridPickerItem {
            id: SharedString::from(NO_ICON_ID),
            glyph: GlyphArt::Icon(Icon::Ban),
            tint: palette.text_faint,
            name: name.into(),
            desc: desc.into(),
            state: GridPickerItemState::Normal,
            keywords: SharedString::default(),
            matches: None,
        }],
    }
}

fn image_groups(
    images: &[IconImage],
    accent: Rgba,
    palette: &ForgePalette,
) -> Vec<GridPickerGroup> {
    vec![
        empty_group(
            tr!("overlays_image_none"),
            tr!("overlays_image_none_desc"),
            palette,
        ),
        imported_group(images, accent, palette),
    ]
}

fn icon_groups(images: &[IconImage], accent: Rgba, palette: &ForgePalette) -> Vec<GridPickerGroup> {
    let mut groups = vec![empty_group(
        tr!("overlays_icon_none"),
        tr!("overlays_icon_none_desc"),
        palette,
    )];

    for category in IconCategory::ALL {
        let items: Vec<GridPickerItem> = CURATED_ICONS
            .iter()
            .filter(|glyph| glyph.category == *category)
            .map(|glyph| GridPickerItem {
                id: SharedString::from(glyph.name),
                glyph: GlyphArt::Svg(glyph.bytes()),
                tint: accent,
                name: SharedString::from(glyph_label(glyph)),
                desc: SharedString::from(glyph.words.join(WORD_SEPARATOR)),
                state: GridPickerItemState::Normal,
                keywords: SharedString::default(),
                matches: Some(Box::new(move |query: &str| {
                    glyph.matches(query)
                        || glyph_label(glyph)
                            .to_lowercase()
                            .contains(&query.trim().to_lowercase())
                })),
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        groups.push(GridPickerGroup {
            label: category_label(*category).into(),
            dot_color: category_dot(*category, palette),
            scope: GridScope::Named(SharedString::from(category.as_str())),
            items,
        });
    }

    groups.push(imported_group(images, accent, palette));
    groups
}

fn imported_group(images: &[IconImage], accent: Rgba, palette: &ForgePalette) -> GridPickerGroup {
    let formats = image_dialog_extensions().join(WORD_SEPARATOR);
    let mut imported = vec![GridPickerItem {
        id: SharedString::from(IMPORT_ICON_ID),
        glyph: GlyphArt::Icon(Icon::FolderOpen),
        tint: accent,
        name: tr!("overlays_icon_import").into(),
        desc: tr!("overlays_icon_import_desc", formats = formats.as_str()).into(),
        state: GridPickerItemState::Normal,
        keywords: SharedString::default(),
        matches: None,
    }];
    imported.extend(images.iter().map(|image| GridPickerItem {
        id: SharedString::from(image_reference(&image.id)),
        glyph: GlyphArt::Image(Arc::clone(&image.path)),
        tint: accent,
        name: SharedString::from(image.label.clone()),
        desc: SharedString::from(image.format.as_str().to_uppercase()),
        state: GridPickerItemState::Normal,
        keywords: SharedString::default(),
        matches: None,
    }));
    GridPickerGroup {
        label: tr!("overlays_icon_group_imported").into(),
        dot_color: palette.info,
        scope: GridScope::Named(SharedString::from(IMPORTED_SCOPE)),
        items: imported,
    }
}

pub(crate) fn icon_field_row(
    key: &str,
    selected: &str,
    images: &[IconImage],
    accent: Rgba,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Div {
    let choice = icon_choice(selected, images);
    let art = icon_art(&choice);
    let label = match choice {
        IconChoice::None if offers_library_images_only(key) => tr!("overlays_image_none"),
        _ => icon_label(&choice),
    };
    let tone = match choice {
        IconChoice::None => palette.text_faint,
        _ => palette.text_primary,
    };

    let tile = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(FIELD_TILE)
        .rounded(FIELD_TILE_RADIUS)
        .bg(palette.surface_overlay)
        .children(art.map(|art| glyph_art(&art, FIELD_ART, accent, "overlays-icon-field-art")));

    div()
        .w_full()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .py(CHOICE_PAD_V)
        .px(scaled(CHOICE_PAD_H, density))
        .rounded(radius(Radius::Sm))
        .border(BORDER_THIN)
        .border_color(palette.border_input)
        .bg(palette.shell)
        .child(tile)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .font_family(cx.body_family())
                .text_size(FILL_VAL_FS)
                .text_color(tone)
                .child(label),
        )
        .child(icon(Icon::ChevronDown, CHOICE_GLYPH, palette.text_faint))
}
