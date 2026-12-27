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

use crate::clip_messages::storage_refusal_message;
use crate::config_form::{CHOICE_GLYPH, CHOICE_PAD_H, CHOICE_PAD_V, FILL_VAL_FS};
use crate::picker_favorites::FavoritesList;
use forge_ui_base::resolve_message;

const NO_ICON_ID: &str = "forge-icon-none";
const IMPORT_ICON_ID: &str = "forge-icon-import";

const IMPORTED_SCOPE: &str = "imported";
const WORD_SEPARATOR: &str = ", ";

const FIELD_TILE: Rems = design_rems(22.0);
const FIELD_TILE_RADIUS: Rems = radius(Radius::Sm);
const FIELD_ART: Rems = design_rems(13.0);

#[derive(Clone)]
pub enum IconPickResult {
    Chosen(String),
    Refused(String),
}

pub(super) const PICK_TILE: Rems = design_rems(44.0);
pub(super) const PICK_ART: Rems = design_rems(22.0);

#[derive(Clone, PartialEq)]
pub struct IconImage {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) format: MediaFormat,
    pub path: Arc<Path>,
}

pub enum IconChoice<'a> {
    None,
    Glyph(&'static CuratedIcon),
    Image(&'a IconImage),
    Unresolved(&'a str),
}

pub fn icon_choice<'a>(stored: &'a str, images: &'a [IconImage]) -> IconChoice<'a> {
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

pub fn icon_art(choice: &IconChoice<'_>) -> Option<GlyphArt> {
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

pub const ICON_FAVORITES: FavoritesList = FavoritesList {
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

pub fn icon_field_row(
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
    use rstest::rstest;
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

    fn ids_of(groups: &[GridPickerGroup]) -> Vec<String> {
        groups
            .iter()
            .flat_map(|group| group.items.iter().map(|item| item.id.to_string()))
            .collect()
    }

    fn icon_grid() -> Vec<GridPickerGroup> {
        let palette = forge_components::FORGE_DEFAULT;
        icon_groups(&library(), palette.brand, &palette)
    }

    fn category_bands() -> Vec<GridPickerGroup> {
        let mut groups = icon_grid();
        groups.pop();
        groups.remove(0);
        groups
    }

    fn gift_search() -> Box<dyn Fn(&str) -> bool> {
        let gift = icon_grid()
            .into_iter()
            .flat_map(|group| group.items)
            .find(|item| item.id.as_ref() == "gift")
            .expect("the curated roster carries a gift");
        let matches = gift.matches.expect("a curated card searches itself");
        Box::new(move |query| matches(query))
    }

    fn alert_icon(stored: &OverlayConfig) -> String {
        let effective = effective_overlay_config(&AlertOverlayKind, stored);
        let icon = effective
            .get(ICON)
            .and_then(Variant::as_str)
            .expect("the alert declares an icon default");
        art_name(icon_art(&icon_choice(icon, &[])))
    }

    mod picker_groups {
        use super::*;

        #[test]
        fn image_field_offers_library_without_curated_glyphs() {
            let palette = forge_components::FORGE_DEFAULT;

            let groups = picker_groups(IMAGE, &library(), palette.brand, &palette);

            assert_eq!(
                ids_of(&groups),
                vec![
                    NO_ICON_ID.to_owned(),
                    IMPORT_ICON_ID.to_owned(),
                    image_reference(BLOB_A),
                    image_reference(BLOB_B),
                ]
            );
        }

        #[test]
        fn icon_field_offers_more_groups_than_image_field() {
            let palette = forge_components::FORGE_DEFAULT;

            let image = picker_groups(IMAGE, &library(), palette.brand, &palette);
            let icon = picker_groups(ICON, &library(), palette.brand, &palette);

            assert!(icon.len() > image.len());
        }
    }

    mod icon_choice {
        use super::*;

        #[rstest]
        #[case::empty(String::new(), "none")]
        #[case::glyph(GLYPH.to_owned(), "glyph:heart")]
        #[case::unknown_glyph(NOT_A_GLYPH.to_owned(), "unresolved:forge-has-no-such-glyph")]
        #[case::library_image(
            image_reference(BLOB_A),
            "image:sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8"
        )]
        #[case::missing_image(
            image_reference(GONE),
            "unresolved:sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8"
        )]
        fn resolves_stored_token(#[case] stored: String, #[case] expected: &str) {
            assert_eq!(choice_name(&icon_choice(&stored, &library())), expected);
        }
    }

    mod icon_art {
        use super::*;

        #[test]
        fn draws_curated_svg_for_glyph() {
            let heart = curated_icon(GLYPH).expect("the curated roster carries a heart");

            assert_eq!(
                art_name(icon_art(&icon_choice(GLYPH, &library()))),
                format!("svg:{}", heart.bytes().len()),
            );
        }

        #[test]
        fn draws_library_file_for_image() {
            let expected = Path::new("/library").join(format!("{BLOB_B}.gif"));

            assert_eq!(
                art_name(icon_art(&icon_choice(&image_reference(BLOB_B), &library()))),
                format!("file:{}", expected.display()),
            );
        }

        #[rstest]
        #[case::empty(String::new())]
        #[case::unknown_glyph(NOT_A_GLYPH.to_owned())]
        #[case::missing_image(image_reference(GONE))]
        fn draws_nothing_for_unresolvable_token(#[case] stored: String) {
            assert_eq!(
                art_name(icon_art(&icon_choice(&stored, &library()))),
                "none"
            );
        }

        #[test]
        fn draws_curated_default_for_alert_without_stored_icon() {
            let default = curated_icon(DEFAULT_ICON).expect("the alert default is a curated glyph");

            assert_eq!(
                alert_icon(&OverlayConfig::new()),
                format!("svg:{}", default.bytes().len()),
            );
        }

        #[test]
        fn draws_nothing_for_alert_with_cleared_icon() {
            let cleared: OverlayConfig = [(ICON.to_owned(), Variant::String(String::new()))]
                .into_iter()
                .collect();

            assert_eq!(alert_icon(&cleared), "none");
        }
    }

    mod icon_label {
        use super::*;

        #[rstest]
        #[case::empty(String::new(), "overlays_icon_none")]
        #[case::glyph(GLYPH.to_owned(), "overlay.icon_heart")]
        #[case::library_image(image_reference(BLOB_A), "cat.png")]
        #[case::unresolved(NOT_A_GLYPH.to_owned(), NOT_A_GLYPH)]
        fn names_choice_as_user_recognises_it(#[case] stored: String, #[case] expected: &str) {
            assert_eq!(icon_label(&icon_choice(&stored, &library())), expected);
        }
    }

    mod icon_favorites {
        use super::*;

        #[test]
        fn keep_only_ids_naming_card() {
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

        #[gpui::test]
        fn store_loads_only_ids_naming_card(cx: &mut gpui::TestAppContext) {
            let harness = crate::picker_favorites::tests::Harness::new(cx);
            harness.backend.seed_raw(
                ICON_FAVORITES.setting,
                &serde_json::to_string(&[GLYPH, NOT_A_GLYPH]).expect("fixture ids encode"),
            );

            let store = harness.shared(ICON_FAVORITES, cx);

            assert_eq!(
                crate::picker_favorites::tests::shown(&store, cx),
                Some(vec![GLYPH.to_owned()])
            );
        }
    }

    mod picked_icon {
        use super::*;

        #[rstest]
        #[case::import_command(IMPORT_ICON_ID.to_owned(), "import")]
        #[case::clear_command(NO_ICON_ID.to_owned(), "store:")]
        #[case::glyph(GLYPH.to_owned(), "store:heart")]
        #[case::library_image(
            image_reference(BLOB_A),
            "store:image:sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8"
        )]
        fn stores_card_id_unless_command(#[case] id: String, #[case] expected: &str) {
            assert_eq!(pick_name(&picked_icon(&id)), expected);
        }
    }

    mod image_dialog_extensions {
        use super::*;

        #[test]
        fn offer_every_accepted_image_format_without_audio() {
            let offered = image_dialog_extensions();

            for format in MediaFormat::ACCEPTED {
                assert_eq!(
                    offered.contains(&format.as_str()),
                    format.kind() == MediaKind::Image,
                    "{}",
                    format.as_str(),
                );
            }
        }
    }

    mod import_outcome {
        use super::*;

        #[test]
        fn chooses_reference_of_imported_image() {
            let outcome = import_outcome(Ok(blob(BLOB_A, "cat.png", MediaFormat::Png)));

            assert_eq!(chosen(&outcome), Some(image_reference(BLOB_A).as_str()));
        }

        #[test]
        fn refuses_file_library_accepted_as_audio() {
            let outcome = import_outcome(Ok(blob(BLOB_A, "airhorn.wav", MediaFormat::Wav)));

            assert_eq!(refusal(&outcome), Some("overlays_icon_import_not_image"));
        }

        #[rstest]
        #[case::unsupported(
            StorageError::MediaRefused(MediaRefusal::Unsupported {
                label: "notes.txt".to_owned(),
            }),
            "soundboard_import_unsupported"
        )]
        #[case::connection(
            StorageError::Connection {
                reason: "disk gone".to_owned(),
            },
            "connection failed: disk gone"
        )]
        fn refuses_with_library_wording(#[case] error: StorageError, #[case] expected: &str) {
            assert_eq!(refusal(&import_outcome(Err(error))), Some(expected));
        }
    }

    mod image_rows {
        use super::*;

        #[test]
        fn keep_only_images_under_own_id() {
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
    }

    mod icon_groups {
        use super::*;

        #[test]
        fn open_on_no_icon_then_categories_then_imported_library() {
            let mut expected: Vec<Option<&str>> = vec![None];
            expected.extend(IconCategory::ALL.iter().map(|c| Some(c.as_str())));
            expected.push(Some(IMPORTED_SCOPE));

            assert_eq!(
                icon_grid()
                    .iter()
                    .map(|group| group.scope.name())
                    .collect::<Vec<_>>(),
                expected,
            );
        }

        #[test]
        fn lead_with_only_clearing_card() {
            assert_eq!(ids_of(&icon_grid()[..1]), vec![NO_ICON_ID.to_owned()]);
        }

        #[test]
        fn imported_band_offers_import_before_each_image() {
            let groups = icon_grid();

            assert_eq!(
                ids_of(&groups[groups.len() - 1..]),
                vec![
                    IMPORT_ICON_ID.to_owned(),
                    image_reference(BLOB_A),
                    image_reference(BLOB_B),
                ],
            );
        }

        #[test]
        fn category_bands_have_distinct_labels() {
            let labels: std::collections::BTreeSet<String> = category_bands()
                .iter()
                .map(|g| g.label.to_string())
                .collect();

            assert_eq!(labels.len(), IconCategory::ALL.len());
        }

        #[test]
        fn category_bands_have_distinct_dots() {
            let dots: std::collections::BTreeSet<(u32, u32, u32)> = category_bands()
                .iter()
                .map(|g| {
                    (
                        g.dot_color.r.to_bits(),
                        g.dot_color.g.to_bits(),
                        g.dot_color.b.to_bits(),
                    )
                })
                .collect();

            assert_eq!(dots.len(), IconCategory::ALL.len());
        }

        #[test]
        fn curated_glyph_matches_own_keyword_absent_from_name() {
            assert!(gift_search()("donation"));
        }

        #[test]
        fn curated_glyph_misses_unrelated_query() {
            assert!(!gift_search()("airhorn"));
        }
    }
}
