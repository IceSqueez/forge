use forge_types::{MessageRef, RecoverRwLock, SubActionStep, UserText, Variant, VerbatimText};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use forge_platform_core::RowSpacing;
use forge_platform_core::{
    BuiltinContent, CollectionRevisions, ContentList, ContentListItem, DetailSection, SectionIcon,
    Tone, TrailingToken,
};

use crate::client::ObsClient;
use crate::source::SourceInfo;
use crate::vocabulary::{config_keys, labels, sub_action_ids};

const PANEL_VISIBLE_ROWS: u16 = 8;

pub(crate) fn read_lock<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read_recover()
}

pub(crate) fn write_lock<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write_recover()
}

#[derive(Default)]
pub(crate) struct ObsCatalog {
    pub(crate) scenes: Vec<String>,
    pub(crate) current_scene: Option<String>,
    pub(crate) current_preview_scene: Option<String>,
    pub(crate) sources: HashMap<String, Vec<SourceInfo>>,
    pub(crate) audio_inputs: Vec<String>,
    pub(crate) revision: u64,
}

impl ObsCatalog {
    pub(crate) fn option_fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.scenes.hash(&mut hasher);
        self.current_scene.hash(&mut hasher);
        self.audio_inputs.hash(&mut hasher);
        let mut scenes: Vec<(&String, &Vec<SourceInfo>)> = self.sources.iter().collect();
        scenes.sort_by_key(|(scene, _)| *scene);
        for (scene, infos) in scenes {
            scene.hash(&mut hasher);
            for info in infos {
                info.name.hash(&mut hasher);
                info.visible.hash(&mut hasher);
                info.kind.hash(&mut hasher);
            }
        }
        hasher.finish()
    }
}

fn step(kind_id: &str, config: impl IntoIterator<Item = (&'static str, Variant)>) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config: config
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn scene_to_item(
    name: &str,
    current_scene: Option<&str>,
    source_count: Option<usize>,
    actionable: bool,
) -> ContentListItem {
    let is_current = current_scene == Some(name);
    let mut trailing = Vec::new();
    if !is_current && let Some(count) = source_count {
        trailing.push(TrailingToken::Label(
            MessageRef::new(labels::SCENE_SOURCE_COUNT)
                .with_arg("count", count)
                .into(),
        ));
    }
    ContentListItem {
        icon: if is_current {
            SectionIcon::new("eye")
        } else {
            SectionIcon::new("layout")
        },
        icon_tint: None,
        name: name.to_owned(),
        name_is_identifier: false,
        active: is_current,
        active_label: if is_current {
            Some(labels::LIVE.into())
        } else {
            None
        },
        trailing,
        enabled: true,
        on_click: (actionable && !is_current).then(|| {
            step(
                sub_action_ids::SCENE_SWITCH_CURRENT,
                [(config_keys::SCENE, Variant::String(name.to_owned()))],
            )
        }),
    }
}

pub(crate) fn icon_for_kind(kind: Option<&str>) -> SectionIcon {
    let Some(kind) = kind else {
        return SectionIcon::new("device-desktop");
    };
    if kind == "image_source" {
        SectionIcon::new("photo")
    } else if kind.starts_with("text_") {
        SectionIcon::new("typography")
    } else if kind == "browser_source" {
        SectionIcon::new("browser")
    } else if kind.contains("ffmpeg_source")
        || kind.contains("vlc_source")
        || kind.contains("slideshow")
    {
        SectionIcon::new("movie")
    } else if kind.contains("input_capture") {
        SectionIcon::new("microphone")
    } else if kind.contains("output_capture") {
        SectionIcon::new("volume")
    } else if kind.contains("v4l2")
        || kind.contains("dshow")
        || kind.contains("avcapture")
        || kind.contains("av_capture")
    {
        SectionIcon::new("video")
    } else {
        SectionIcon::new("device-desktop")
    }
}

pub(crate) fn is_audio_kind(kind: Option<&str>) -> bool {
    kind.is_some_and(|k| k.contains("input_capture") || k.contains("output_capture"))
}

fn toggle_token(
    icon: SectionIcon,
    tint: Tone,
    actionable: bool,
    step: impl FnOnce() -> SubActionStep,
) -> TrailingToken {
    if actionable {
        TrailingToken::ActionIcon {
            icon,
            tint,
            step: step(),
        }
    } else {
        TrailingToken::Icon(icon, tint)
    }
}

fn source_to_item(scene: &str, info: &SourceInfo, actionable: bool) -> ContentListItem {
    let mut trailing = Vec::new();
    trailing.push(toggle_token(
        SectionIcon::new(if info.visible { "eye" } else { "eye-off" }),
        if info.visible {
            Tone::Positive
        } else {
            Tone::Muted
        },
        actionable,
        || {
            step(
                sub_action_ids::SOURCE_SET_VISIBLE,
                [
                    (config_keys::SCENE, Variant::String(scene.to_owned())),
                    (config_keys::SOURCE, Variant::String(info.name.clone())),
                    (config_keys::VISIBLE, Variant::Bool(!info.visible)),
                ],
            )
        },
    ));
    trailing.push(toggle_token(
        SectionIcon::new(if info.locked { "lock" } else { "lock-open" }),
        if info.locked {
            Tone::Caution
        } else {
            Tone::Muted
        },
        actionable,
        || {
            step(
                sub_action_ids::SOURCE_SET_LOCKED,
                [
                    (config_keys::SCENE, Variant::String(scene.to_owned())),
                    (config_keys::SOURCE, Variant::String(info.name.clone())),
                    (config_keys::LOCKED, Variant::Bool(!info.locked)),
                ],
            )
        },
    ));
    if let Some(db) = info.audio_db {
        trailing.push(TrailingToken::TintedLabel(
            MessageRef::new(labels::AUDIO_DB)
                .with_arg("db", VerbatimText::new(format!("{db:.1}")))
                .into(),
            Tone::Subtle,
        ));
    }
    ContentListItem {
        icon: if info.visible {
            icon_for_kind(info.kind.as_deref())
        } else {
            SectionIcon::new("eye-off")
        },
        icon_tint: Some(if info.visible {
            Tone::Accent
        } else {
            Tone::Muted
        }),
        name: info.name.clone(),
        name_is_identifier: true,
        active: false,
        active_label: None,
        trailing,
        enabled: info.visible,
        on_click: None,
    }
}

impl BuiltinContent for ObsClient {
    fn sections(&self) -> Vec<DetailSection> {
        let actionable = self.connection_state().is_connected();
        self.mirror
            .read(|catalog| catalog_sections(catalog, actionable))
    }

    fn request_refresh(&self) {
        self.request_catalog_resync();
    }

    fn content_revisions(&self) -> Option<CollectionRevisions> {
        Some(self.catalog_revisions.content())
    }
}

pub(crate) fn catalog_sections(catalog: &ObsCatalog, actionable: bool) -> Vec<DetailSection> {
    let scene_items: Vec<ContentListItem> = catalog
        .scenes
        .iter()
        .map(|s| {
            let source_count = catalog.sources.get(s).map(Vec::len);
            scene_to_item(
                s,
                catalog.current_scene.as_deref(),
                source_count,
                actionable,
            )
        })
        .collect();
    let scene_count: UserText = VerbatimText::new(catalog.scenes.len().to_string()).into();

    let source_items: Vec<ContentListItem> = catalog
        .current_scene
        .as_deref()
        .and_then(|scene| catalog.sources.get(scene).map(|sources| (scene, sources)))
        .map(|(scene, sources)| {
            sources
                .iter()
                .map(|info| source_to_item(scene, info, actionable))
                .collect()
        })
        .unwrap_or_default();
    let source_scene_label = catalog.current_scene.as_deref().map(|scene| {
        MessageRef::new(labels::SOURCES_IN_SCENE)
            .with_arg("scene", VerbatimText::new(scene))
            .into()
    });
    let source_count_label = MessageRef::new(labels::SOURCE_TOTAL)
        .with_arg("count", source_items.len())
        .into();

    let left = ContentList {
        title: labels::SCENES.into(),
        icon: SectionIcon::new("layout-grid"),
        icon_tint: Some(Tone::ThemeBrand),
        inline_label: Some(scene_count),
        count_label: None,
        visible_rows: Some(PANEL_VISIBLE_ROWS),
        row_spacing: RowSpacing::Relaxed,
        refreshable: true,
        items: scene_items.into(),
    };

    let right = ContentList {
        title: labels::SOURCES.into(),
        icon: SectionIcon::new("stack-2"),
        icon_tint: Some(Tone::Info),
        inline_label: source_scene_label,
        count_label: Some(source_count_label),
        visible_rows: Some(PANEL_VISIBLE_ROWS),
        row_spacing: RowSpacing::Standard,
        refreshable: false,
        items: source_items.into(),
    };

    let lists = DetailSection::TwoColumnLists {
        left: Box::new(left),
        right: Box::new(right),
    };
    vec![lists]
}

#[cfg(test)]
mod tests {
    use forge_platform_core::BuiltinContent;
    use rstest::rstest;

    use super::*;
    use crate::client::ObsClient;

    fn source(visible: bool, locked: bool, audio_db: Option<f32>, kind: &str) -> SourceInfo {
        SourceInfo {
            name: "Cam".to_owned(),
            visible,
            locked,
            audio_db,
            kind: Some(kind.to_owned()),
        }
    }

    fn two_column_lists(client: &ObsClient) -> (Vec<String>, Vec<String>) {
        let sections = client.sections();
        assert_eq!(sections.len(), 1);
        let DetailSection::TwoColumnLists { left, right } = &sections[0] else {
            panic!("expected TwoColumnLists");
        };
        let names =
            |items: &[ContentListItem]| items.iter().map(|item| item.name.clone()).collect();
        (names(&left.items), names(&right.items))
    }

    mod sections {
        use super::*;

        #[test]
        fn render_empty_two_column_lists_when_catalog_is_empty() {
            let client = ObsClient::new_for_test("localhost:4455".to_owned());

            assert_eq!(two_column_lists(&client), (Vec::new(), Vec::new()));
        }

        #[test]
        fn list_scenes_left_and_current_scene_sources_right() {
            let client = ObsClient::new_for_test("localhost:4455".to_owned());
            {
                let mut catalog = client.mirror.write_for_test();
                catalog.scenes = vec!["Gameplay".to_owned(), "BRB".to_owned()];
                catalog.current_scene = Some("Gameplay".to_owned());
                catalog.sources.insert(
                    "Gameplay".to_owned(),
                    vec![source(true, false, None, "monitor_capture")],
                );
                catalog.sources.insert(
                    "BRB".to_owned(),
                    vec![source(true, false, None, "image_source")],
                );
            }

            assert_eq!(
                two_column_lists(&client),
                (
                    vec!["Gameplay".to_owned(), "BRB".to_owned()],
                    vec!["Cam".to_owned()]
                )
            );
        }
    }

    #[rstest]
    #[case::image(Some("image_source"), "photo")]
    #[case::text_freetype(Some("text_ft2_source_v2"), "typography")]
    #[case::text_gdiplus(Some("text_gdiplus_v3"), "typography")]
    #[case::browser(Some("browser_source"), "browser")]
    #[case::ffmpeg(Some("ffmpeg_source"), "movie")]
    #[case::vlc(Some("vlc_source"), "movie")]
    #[case::slideshow(Some("slideshow_v2"), "movie")]
    #[case::wasapi_input(Some("wasapi_input_capture"), "microphone")]
    #[case::pulse_input(Some("pulse_input_capture"), "microphone")]
    #[case::wasapi_output(Some("wasapi_output_capture"), "volume")]
    #[case::v4l2(Some("v4l2_input"), "video")]
    #[case::dshow(Some("dshow_input"), "video")]
    #[case::monitor(Some("monitor_capture"), "device-desktop")]
    #[case::empty_kind(Some(""), "device-desktop")]
    #[case::no_kind(None, "device-desktop")]
    fn icon_for_kind_maps_kind_to_glyph_family(#[case] kind: Option<&str>, #[case] expected: &str) {
        assert_eq!(icon_for_kind(kind).as_str(), expected);
    }

    #[rstest]
    #[case::input_capture(Some("wasapi_input_capture"), true)]
    #[case::output_capture(Some("coreaudio_output_capture"), true)]
    #[case::browser(Some("browser_source"), false)]
    #[case::monitor(Some("monitor_capture"), false)]
    #[case::no_kind(None, false)]
    fn is_audio_kind_accepts_capture_kinds(#[case] kind: Option<&str>, #[case] expected: bool) {
        assert_eq!(is_audio_kind(kind), expected);
    }

    fn expected_step(kind_id: &str, config: &[(&str, Variant)]) -> SubActionStep {
        SubActionStep {
            kind_id: kind_id.to_owned(),
            config: config
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }
    }

    mod scene_row {
        use super::*;

        #[test]
        fn shows_live_label_when_active() {
            let item = scene_to_item("Gameplay", Some("Gameplay"), Some(4), false);
            assert_eq!(
                (item.active_label, item.trailing),
                (Some(labels::LIVE.into()), Vec::new())
            );
        }

        #[test]
        fn shows_source_count_when_inactive() {
            let item = scene_to_item("BRB", Some("Gameplay"), Some(4), false);
            assert_eq!(
                (item.active_label, item.trailing),
                (
                    None,
                    vec![TrailingToken::Label(
                        MessageRef::new(labels::SCENE_SOURCE_COUNT)
                            .with_arg("count", 4_usize)
                            .into()
                    )]
                )
            );
        }

        #[test]
        fn has_no_trailing_token_when_count_is_unknown() {
            let item = scene_to_item("BRB", Some("Gameplay"), None, false);
            assert!(item.trailing.is_empty());
        }

        #[test]
        fn switches_to_itself_when_idle_and_connected() {
            let item = scene_to_item("BRB", Some("Gameplay"), Some(4), true);
            assert_eq!(
                item.on_click,
                Some(expected_step(
                    "obs.scene.switch_current",
                    &[("scene", Variant::String("BRB".to_owned()))],
                ))
            );
        }

        #[rstest]
        #[case::live_scene_connected("Gameplay", true)]
        #[case::idle_scene_disconnected("BRB", false)]
        #[case::live_scene_disconnected("Gameplay", false)]
        fn offers_no_switch_when_live_or_disconnected(#[case] row: &str, #[case] actionable: bool) {
            let item = scene_to_item(row, Some("Gameplay"), Some(4), actionable);
            assert_eq!(item.on_click, None);
        }
    }

    mod source_row {
        use super::*;

        fn row(visible: bool, locked: bool, actionable: bool) -> ContentListItem {
            source_to_item(
                "Gameplay",
                &source(visible, locked, None, "browser_source"),
                actionable,
            )
        }

        #[rstest]
        #[case::visible(true, "eye", Tone::Positive)]
        #[case::hidden(false, "eye-off", Tone::Muted)]
        fn tints_visibility_glyph_by_state(
            #[case] visible: bool,
            #[case] glyph: &str,
            #[case] tone: Tone,
        ) {
            assert_eq!(
                row(visible, false, false).trailing[0],
                TrailingToken::Icon(SectionIcon::new(glyph), tone),
            );
        }

        #[rstest]
        #[case::locked(true, "lock", Tone::Caution)]
        #[case::unlocked(false, "lock-open", Tone::Muted)]
        fn tints_lock_glyph_by_state(
            #[case] locked: bool,
            #[case] glyph: &str,
            #[case] tone: Tone,
        ) {
            assert_eq!(
                row(true, locked, false).trailing[1],
                TrailingToken::Icon(SectionIcon::new(glyph), tone),
            );
        }

        #[test]
        fn appends_one_decimal_db_label_when_level_is_known() {
            let item = source_to_item(
                "Gameplay",
                &source(true, false, Some(-12.34), "wasapi_input_capture"),
                false,
            );
            assert_eq!(
                item.trailing.last(),
                Some(&TrailingToken::TintedLabel(
                    MessageRef::new(labels::AUDIO_DB)
                        .with_arg("db", VerbatimText::new("-12.3"))
                        .into(),
                    Tone::Subtle,
                )),
            );
        }

        #[test]
        fn omits_db_label_when_level_is_unknown() {
            let item = source_to_item(
                "Gameplay",
                &source(true, false, None, "wasapi_input_capture"),
                false,
            );
            assert_eq!(item.trailing.len(), 2);
        }

        #[rstest]
        #[case::visible(true, "browser", Tone::Accent)]
        #[case::hidden(false, "eye-off", Tone::Muted)]
        fn leading_icon_follows_visibility(
            #[case] visible: bool,
            #[case] glyph: &str,
            #[case] tint: Tone,
        ) {
            let item = row(visible, false, false);
            assert_eq!((item.icon.as_str(), item.icon_tint), (glyph, Some(tint)));
        }

        #[test]
        fn is_disabled_when_hidden() {
            assert!(!row(false, false, false).enabled);
        }

        #[rstest]
        #[case::visible_locked(true, true)]
        #[case::visible_unlocked(true, false)]
        #[case::hidden_locked(false, true)]
        #[case::hidden_unlocked(false, false)]
        fn toggle_steps_flip_state_when_connected(#[case] visible: bool, #[case] locked: bool) {
            let place = [
                ("scene", Variant::String("Gameplay".to_owned())),
                ("source", Variant::String("Cam".to_owned())),
            ];
            let with = |key: &'static str, value: bool| {
                let mut config = place.to_vec();
                config.push((key, Variant::Bool(value)));
                config
            };
            let steps: Vec<SubActionStep> = row(visible, locked, true).trailing[..2]
                .iter()
                .filter_map(|token| match token {
                    TrailingToken::ActionIcon { step, .. } => Some(step.clone()),
                    _ => None,
                })
                .collect();

            assert_eq!(
                steps,
                [
                    expected_step("obs.source.set_visible", &with("visible", !visible)),
                    expected_step("obs.source.set_locked", &with("locked", !locked)),
                ]
            );
        }
    }

    mod option_fingerprint {
        use super::*;

        fn topology() -> ObsCatalog {
            let item = |name: &str, visible: bool, kind: &str| SourceInfo {
                name: name.to_owned(),
                visible,
                locked: false,
                audio_db: Some(-20.0),
                kind: Some(kind.to_owned()),
            };
            ObsCatalog {
                scenes: vec!["Gameplay".to_owned(), "BRB".to_owned()],
                current_scene: Some("Gameplay".to_owned()),
                current_preview_scene: Some("BRB".to_owned()),
                sources: HashMap::from([
                    (
                        "Gameplay".to_owned(),
                        vec![
                            item("Webcam", true, "v4l2_input"),
                            item("Mic", true, "pulse_input_capture"),
                        ],
                    ),
                    ("BRB".to_owned(), vec![item("Logo", false, "image_source")]),
                ]),
                audio_inputs: vec!["Mic".to_owned(), "Desktop Audio".to_owned()],
                revision: 0,
            }
        }

        type CatalogEdit = fn(&mut ObsCatalog);

        fn gameplay_item(catalog: &mut ObsCatalog, index: usize) -> &mut SourceInfo {
            &mut catalog.sources.get_mut("Gameplay").unwrap()[index]
        }

        fn edited(change: CatalogEdit) -> u64 {
            let mut catalog = topology();
            change(&mut catalog);
            catalog.option_fingerprint()
        }

        #[rstest]
        #[case::scene_renamed(|c: &mut ObsCatalog| c.scenes[1] = "Be Right Back".to_owned())]
        #[case::scenes_reordered(|c: &mut ObsCatalog| c.scenes.reverse())]
        #[case::program_scene_switched(|c: &mut ObsCatalog| c.current_scene = Some("BRB".to_owned()))]
        #[case::audio_input_added(|c: &mut ObsCatalog| c.audio_inputs.push("Music".to_owned()))]
        #[case::item_hidden(|c: &mut ObsCatalog| gameplay_item(c, 0).visible = false)]
        #[case::item_renamed(|c: &mut ObsCatalog| gameplay_item(c, 0).name = "Cam".to_owned())]
        #[case::item_kind_changed(|c: &mut ObsCatalog| gameplay_item(c, 0).kind = Some("browser_source".to_owned()))]
        #[case::items_reordered(|c: &mut ObsCatalog| c.sources.get_mut("Gameplay").unwrap().reverse())]
        #[case::item_moved_to_other_scene(|c: &mut ObsCatalog| {
            let moved = c.sources.get_mut("Gameplay").unwrap().remove(1);
            c.sources.get_mut("BRB").unwrap().push(moved);
        })]
        fn changes_when_picker_list_changes(#[case] change: CatalogEdit) {
            assert_ne!(edited(change), topology().option_fingerprint());
        }

        #[rstest]
        #[case::nothing_changed(|_: &mut ObsCatalog| {})]
        #[case::item_locked(|c: &mut ObsCatalog| gameplay_item(c, 0).locked = true)]
        #[case::audio_level_moved(|c: &mut ObsCatalog| gameplay_item(c, 1).audio_db = Some(-3.5))]
        #[case::preview_scene_switched(|c: &mut ObsCatalog| c.current_preview_scene = Some("Gameplay".to_owned()))]
        fn stays_when_unlisted_state_changes(#[case] change: CatalogEdit) {
            assert_eq!(edited(change), topology().option_fingerprint());
        }

        #[test]
        fn is_independent_of_scene_map_order() {
            let baseline = topology().option_fingerprint();
            for _ in 0..32 {
                assert_eq!(topology().option_fingerprint(), baseline);
            }
        }
    }

    mod emitted_codes {
        use super::*;
        use crate::vocabulary::messages::OBS_MESSAGES;
        use forge_platform_core::QuickActions;
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

        fn empty() -> ObsClient {
            ObsClient::new_for_test("localhost:4455".to_owned())
        }

        fn populated() -> ObsClient {
            let client = empty();
            {
                let mut catalog = client.mirror.write_for_test();
                catalog.scenes = vec!["Gameplay".to_owned(), "BRB".to_owned()];
                catalog.current_scene = Some("Gameplay".to_owned());
                catalog.sources.insert(
                    "Gameplay".to_owned(),
                    vec![source(true, false, Some(-12.5), "wasapi_input_capture")],
                );
            }
            client
        }

        #[rstest]
        #[case::empty_catalog(empty())]
        #[case::populated_catalog(populated())]
        fn are_catalogued(#[case] client: ObsClient) {
            let emitted = emitted_codes(&serde_json::json!((client.actions(), client.sections())));

            assert!(!emitted.is_empty());
            assert_eq!(
                uncatalogued(&emitted, &[OBS_MESSAGES, forge_types::COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }
}
