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

#[cfg(test)]
mod tests {
    use forge_overlay::config::{DEFAULT_ICON, ICON, IMAGE};
    use forge_overlay::kinds::alert::AlertOverlayKind;
    use forge_overlay::{IconCategory, effective_overlay_config};
    use forge_storage::{
        MediaBlob, MediaBlobId, MediaFormat, MediaKind, MediaRefusal, OverlayConfig,
    };
    use forge_types::Variant;
    use time::OffsetDateTime;

    use super::*;

    const BLOB_A: &str = "sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8";
    const BLOB_B: &str = "sha256-9faccac8ea389a38814e46d03b2d4704bc2caf3bed368f3d6a694cfebcbf1d29";
    const GONE: &str = "sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8";
    const GLYPH: &str = "heart";
    const NOT_A_GLYPH: &str = "forge-has-no-such-glyph";

    fn image(id: &str, label: &str, format: MediaFormat) -> IconImage {
        IconImage {
            id: id.to_owned(),
            label: label.to_owned(),
            format,
            path: Arc::from(Path::new("/library").join(format!("{id}.{}", format.as_str()))),
        }
    }

    fn library() -> Vec<IconImage> {
        vec![
            image(BLOB_A, "cat.png", MediaFormat::Png),
            image(BLOB_B, "wave.gif", MediaFormat::Gif),
        ]
    }

    fn blob(id: &str, label: &str, format: MediaFormat) -> MediaBlob {
        MediaBlob {
            id: MediaBlobId::from_stored(id).expect("fixture blob id is well formed"),
            format,
            byte_size: 6,
            label: label.to_owned(),
            imported_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn choice_name(choice: &IconChoice<'_>) -> String {
        match choice {
            IconChoice::None => "none".to_owned(),
            IconChoice::Glyph(glyph) => format!("glyph:{}", glyph.name),
            IconChoice::Image(image) => format!("image:{}", image.id),
            IconChoice::Unresolved(value) => format!("unresolved:{value}"),
        }
    }

    fn art_name(art: Option<GlyphArt>) -> String {
        match art {
            None => "none".to_owned(),
            Some(GlyphArt::Icon(_)) => "kit-icon".to_owned(),
            Some(GlyphArt::Svg(bytes)) => format!("svg:{}", bytes.len()),
            Some(GlyphArt::Image(path)) => format!("file:{}", path.display()),
        }
    }

    fn pick_name(pick: &IconPick) -> String {
        match pick {
            IconPick::Import => "import".to_owned(),
            IconPick::Store(value) => format!("store:{value}"),
        }
    }

    fn refusal(result: &IconPickResult) -> Option<&str> {
        match result {
            IconPickResult::Chosen(_) => None,
            IconPickResult::Refused(message) => Some(message),
        }
    }

    fn chosen(result: &IconPickResult) -> Option<&str> {
        match result {
            IconPickResult::Chosen(value) => Some(value),
            IconPickResult::Refused(_) => None,
        }
    }

    #[test]
    fn the_image_field_offers_the_library_and_no_curated_glyph() {
        let palette = forge_components::FORGE_DEFAULT;
        let groups = picker_groups(IMAGE, &library(), palette.brand, &palette);
        let ids: Vec<String> = groups
            .iter()
            .flat_map(|group| group.items.iter().map(|item| item.id.to_string()))
            .collect();

        assert_eq!(
            ids,
            vec![
                NO_ICON_ID.to_owned(),
                IMPORT_ICON_ID.to_owned(),
                image_reference(BLOB_A),
                image_reference(BLOB_B),
            ]
        );
        assert!(
            picker_groups(ICON, &library(), palette.brand, &palette).len() > groups.len(),
            "the icon field lost its curated glyphs"
        );
    }

    #[test]
    fn a_stored_token_resolves_to_the_choice_it_names() {
        let images = library();
        for (stored, expected) in [
            ("", "none"),
            (GLYPH, "glyph:heart"),
            (NOT_A_GLYPH, "unresolved:forge-has-no-such-glyph"),
            (
                &image_reference(BLOB_A),
                "image:sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8",
            ),
            (
                &image_reference(GONE),
                "unresolved:sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8",
            ),
        ] {
            assert_eq!(
                choice_name(&icon_choice(stored, &images)),
                expected,
                "stored {stored:?}",
            );
        }
    }

    #[test]
    fn a_resolved_choice_draws_the_art_it_stands_for() {
        let images = library();
        let heart = curated_icon(GLYPH).expect("the curated roster carries a heart");

        assert_eq!(
            art_name(icon_art(&icon_choice(GLYPH, &images))),
            format!("svg:{}", heart.bytes().len()),
        );
        let expected = Path::new("/library").join(format!("{BLOB_B}.gif"));
        assert_eq!(
            art_name(icon_art(&icon_choice(&image_reference(BLOB_B), &images))),
            format!("file:{}", expected.display()),
        );
    }

    #[test]
    fn nothing_is_drawn_for_no_icon_or_for_a_reference_this_library_cannot_resolve() {
        let images = library();
        for stored in ["", NOT_A_GLYPH, &image_reference(GONE)] {
            assert_eq!(
                art_name(icon_art(&icon_choice(stored, &images))),
                "none",
                "stored {stored:?}",
            );
        }
    }

    #[test]
    fn the_field_names_the_choice_by_what_the_user_recognises() {
        let images = library();
        for (stored, expected) in [
            ("", "overlays_icon_none"),
            (GLYPH, "overlay.icon_heart"),
            (&image_reference(BLOB_A), "cat.png"),
            (NOT_A_GLYPH, NOT_A_GLYPH),
        ] {
            assert_eq!(
                icon_label(&icon_choice(stored, &images)),
                expected,
                "stored {stored:?}",
            );
        }
    }

    #[test]
    fn a_remembered_icon_is_kept_only_while_a_card_still_answers_to_it() {
        let kept = known_icon_favorites(vec![
            GLYPH.to_owned(),
            GLYPH.to_owned(),
            NO_ICON_ID.to_owned(),
            IMPORT_ICON_ID.to_owned(),
            image_reference(BLOB_A),
            image_reference(GONE),
            NOT_A_GLYPH.to_owned(),
            String::new(),
        ]);

        let expected: HashSet<SharedString> = [
            GLYPH.to_owned(),
            NO_ICON_ID.to_owned(),
            IMPORT_ICON_ID.to_owned(),
            image_reference(BLOB_A),
            image_reference(GONE),
        ]
        .into_iter()
        .map(SharedString::from)
        .collect();
        assert_eq!(kept, expected);
    }

    #[test]
    fn a_picked_card_stores_its_own_id_unless_it_is_one_of_the_two_commands() {
        for (id, expected) in [
            (IMPORT_ICON_ID, "import"),
            (NO_ICON_ID, "store:"),
            (GLYPH, "store:heart"),
            (
                &image_reference(BLOB_A) as &str,
                "store:image:sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8",
            ),
        ] {
            assert_eq!(pick_name(&picked_icon(id)), expected, "card {id:?}");
        }
    }

    #[test]
    fn the_file_dialog_offers_every_accepted_image_format_and_no_audio_one() {
        let offered = image_dialog_extensions();

        for format in MediaFormat::ACCEPTED {
            assert_eq!(
                offered.contains(&format.as_str()),
                format.kind() == MediaKind::Image,
                "{} is offered by the icon dialog",
                format.as_str(),
            );
        }
    }

    #[test]
    fn an_imported_image_becomes_the_reference_the_overlay_stores() {
        let outcome = import_outcome(Ok(blob(BLOB_A, "cat.png", MediaFormat::Png)));

        assert_eq!(chosen(&outcome), Some(image_reference(BLOB_A).as_str()));
    }

    #[test]
    fn a_file_the_library_accepted_as_audio_is_refused_as_an_icon() {
        let outcome = import_outcome(Ok(blob(BLOB_A, "airhorn.wav", MediaFormat::Wav)));

        assert_eq!(refusal(&outcome), Some("overlays_icon_import_not_image"));
    }

    #[test]
    fn a_refused_import_reuses_the_library_wording() {
        let unsupported =
            import_outcome(Err(StorageError::MediaRefused(MediaRefusal::Unsupported {
                label: "notes.txt".to_owned(),
            })));
        let broken = import_outcome(Err(StorageError::Connection {
            reason: "disk gone".to_owned(),
        }));

        assert_eq!(refusal(&unsupported), Some("soundboard_import_unsupported"),);
        assert_eq!(refusal(&broken), Some("connection failed: disk gone"));
    }

    #[test]
    fn the_library_read_keeps_only_images_each_under_its_own_id() {
        let rows = image_rows(vec![
            blob(BLOB_A, "cat.png", MediaFormat::Png),
            blob(GONE, "airhorn.wav", MediaFormat::Wav),
            blob(BLOB_B, "wave.gif", MediaFormat::Gif),
        ]);

        assert_eq!(
            rows.iter()
                .map(|(id, blob)| (id.as_str().to_owned(), blob.label.clone()))
                .collect::<Vec<_>>(),
            vec![
                (BLOB_A.to_owned(), "cat.png".to_owned()),
                (BLOB_B.to_owned(), "wave.gif".to_owned()),
            ],
        );
    }

    #[test]
    fn the_grid_opens_on_no_icon_and_closes_on_the_imported_library() {
        let palette = forge_components::FORGE_DEFAULT;
        let groups = icon_groups(&library(), palette.brand, &palette);

        let mut expected: Vec<Option<&str>> = vec![None];
        expected.extend(IconCategory::ALL.iter().map(|c| Some(c.as_str())));
        expected.push(Some(IMPORTED_SCOPE));
        assert_eq!(
            groups
                .iter()
                .map(|group| group.scope.name())
                .collect::<Vec<_>>(),
            expected,
        );
    }

    #[test]
    fn the_only_card_that_clears_the_field_leads_the_grid() {
        let palette = forge_components::FORGE_DEFAULT;
        let groups = icon_groups(&library(), palette.brand, &palette);

        let ids: Vec<String> = groups[0]
            .items
            .iter()
            .map(|item| item.id.to_string())
            .collect();
        assert_eq!(ids, vec![NO_ICON_ID.to_owned()]);
    }

    #[test]
    fn the_imported_band_offers_the_import_first_and_then_every_image_by_its_reference() {
        let palette = forge_components::FORGE_DEFAULT;
        let groups = icon_groups(&library(), palette.brand, &palette);
        let imported = groups.last().expect("the imported band closes the grid");

        assert_eq!(
            imported
                .items
                .iter()
                .map(|item| item.id.to_string())
                .collect::<Vec<_>>(),
            vec![
                IMPORT_ICON_ID.to_owned(),
                image_reference(BLOB_A),
                image_reference(BLOB_B),
            ],
        );
    }

    #[test]
    fn every_category_band_carries_a_label_and_a_dot_of_its_own() {
        let palette = forge_components::FORGE_DEFAULT;
        let groups = icon_groups(&library(), palette.brand, &palette);
        let bands = &groups[1..groups.len() - 1];

        let labels: std::collections::BTreeSet<String> =
            bands.iter().map(|g| g.label.to_string()).collect();
        let dots: std::collections::BTreeSet<(u32, u32, u32)> = bands
            .iter()
            .map(|g| {
                (
                    g.dot_color.r.to_bits(),
                    g.dot_color.g.to_bits(),
                    g.dot_color.b.to_bits(),
                )
            })
            .collect();
        assert_eq!(labels.len(), IconCategory::ALL.len());
        assert_eq!(dots.len(), IconCategory::ALL.len());
    }

    #[test]
    fn a_curated_glyph_is_searched_through_its_own_keywords_not_its_name() {
        let palette = forge_components::FORGE_DEFAULT;
        let groups = icon_groups(&library(), palette.brand, &palette);
        let gift = groups
            .iter()
            .flat_map(|group| group.items.iter())
            .find(|item| item.id.as_ref() == "gift")
            .expect("the curated roster carries a gift");
        let test = gift
            .matches
            .as_ref()
            .expect("a curated card searches itself");

        assert!(test("donation"), "a keyword the card name does not contain");
        assert!(!test("airhorn"));
    }

    #[test]
    fn an_alert_that_stored_no_icon_previews_the_curated_default() {
        let effective = effective_overlay_config(&AlertOverlayKind, &OverlayConfig::new());
        let stored = effective
            .get(ICON)
            .and_then(Variant::as_str)
            .expect("the alert declares an icon default");
        let default = curated_icon(DEFAULT_ICON).expect("the alert default is a curated glyph");

        assert_eq!(
            art_name(icon_art(&icon_choice(stored, &[]))),
            format!("svg:{}", default.bytes().len()),
        );
    }

    #[test]
    fn an_alert_whose_icon_was_cleared_previews_nothing() {
        let cleared: OverlayConfig = [(ICON.to_owned(), Variant::String(String::new()))]
            .into_iter()
            .collect();
        let effective = effective_overlay_config(&AlertOverlayKind, &cleared);
        let stored = effective
            .get(ICON)
            .and_then(Variant::as_str)
            .expect("the alert declares an icon default");

        assert_eq!(art_name(icon_art(&icon_choice(stored, &[]))), "none");
    }

    #[gpui::test]
    fn icon_favorites_keep_only_the_stored_icons_a_card_still_answers_to(
        cx: &mut gpui::TestAppContext,
    ) {
        let harness = crate::form_kit::picker_favorites::tests::Harness::new(cx);
        harness.backend.seed_raw(
            ICON_FAVORITES.setting,
            &serde_json::to_string(&[GLYPH, NOT_A_GLYPH]).expect("fixture ids encode"),
        );

        let store = harness.shared(ICON_FAVORITES, cx);

        assert_eq!(
            crate::form_kit::picker_favorites::tests::shown(&store, cx),
            Some(vec![GLYPH.to_owned()])
        );
    }

    #[gpui::test]
    fn a_star_on_undecodable_icon_favorites_writes_nothing(cx: &mut gpui::TestAppContext) {
        let mut harness = crate::form_kit::picker_favorites::tests::Harness::new(cx);
        harness.backend.seed_raw(ICON_FAVORITES.setting, "not json");
        let store = harness.shared(ICON_FAVORITES, cx);

        crate::form_kit::picker_favorites::tests::star(&store, GLYPH, cx);
        harness.settle(cx);

        assert_eq!(harness.written(ICON_FAVORITES), Vec::<Vec<String>>::new());
    }
}
