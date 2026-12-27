#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::BLOB_IDENTITY;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use forge_overlay::config::{DEFAULT_ICON, ICON};
use forge_overlay::{
    CURATED_ICONS, IconCategory, MediaIssue, OverlayConfig, OverlayMedia, clip_reference,
    curated_icon, glyph_media, image_reference,
};
use forge_types::Variant;
use rstest::rstest;
use sha2::{Digest, Sha256};

const CLIP_ULID: &str = "01j9p4s2m7q8v3x5y6z7a8b9c0";
const SVG_EXTENSION: &str = "svg";
const LICENSE_FILE: &str = "LICENSE";

fn icon_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("icons")
}

fn shipped_files() -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(icon_directory())
        .expect("the vendored icon directory ships with the crate")
        .map(|entry| entry.expect("a readable directory entry").path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()) != Some(LICENSE_FILE))
        .map(|path| {
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a vendored icon has a utf-8 name")
                .to_owned();
            assert_eq!(
                path.extension().and_then(|ext| ext.to_str()),
                Some(SVG_EXTENSION),
                "{stem} ships beside the glyphs but is not one"
            );
            (stem, std::fs::read(&path).expect("a readable icon file"))
        })
        .collect()
}

fn icon_config(stored: &str) -> OverlayConfig {
    [(ICON.to_owned(), Variant::String(stored.to_owned()))]
        .into_iter()
        .collect()
}

fn content_identity(bytes: &[u8]) -> String {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256-{hex}")
}

mod curated_icons {
    use super::*;

    #[test]
    fn names_are_unique() {
        let rows: BTreeSet<&str> = CURATED_ICONS.iter().map(|icon| icon.name).collect();

        assert_eq!(rows.len(), CURATED_ICONS.len());
    }

    #[test]
    fn roster_matches_shipped_files() {
        let files = shipped_files();
        let rows: BTreeSet<&str> = CURATED_ICONS.iter().map(|icon| icon.name).collect();
        let shipped: BTreeSet<&str> = files.keys().map(String::as_str).collect();

        assert_eq!(rows, shipped);
    }

    #[test]
    fn row_bytes_match_named_file() {
        let shipped = shipped_files();

        for icon in CURATED_ICONS {
            assert_eq!(
                icon.bytes(),
                shipped
                    .get(icon.name)
                    .expect("a row names a shipped glyph")
                    .as_slice(),
                "{}",
                icon.name
            );
        }
    }

    fn source_of(icon: &forge_overlay::CuratedIcon) -> &'static str {
        std::str::from_utf8(icon.bytes()).expect("a curated glyph is utf-8 text")
    }

    #[test]
    fn glyph_is_svg_document() {
        for icon in CURATED_ICONS {
            assert!(
                source_of(icon).trim_start().starts_with("<svg"),
                "{}",
                icon.name
            );
        }
    }

    #[rstest]
    #[case::script("<script")]
    #[case::javascript_url("javascript:")]
    #[case::foreign_object("<foreignobject")]
    #[case::onload("onload=")]
    fn glyph_carries_no(#[case] forbidden: &str) {
        for icon in CURATED_ICONS {
            assert!(
                !source_of(icon).to_ascii_lowercase().contains(forbidden),
                "{}",
                icon.name
            );
        }
    }

    #[test]
    fn every_category_has_glyph() {
        let used: BTreeSet<&str> = CURATED_ICONS
            .iter()
            .map(|icon| icon.category.as_str())
            .collect();

        assert_eq!(
            used,
            IconCategory::ALL
                .iter()
                .map(|category| category.as_str())
                .collect::<BTreeSet<_>>()
        );
    }

    #[test]
    fn default_icon_is_in_roster() {
        assert!(curated_icon(DEFAULT_ICON).is_some());
    }

    #[test]
    fn lookup_returns_none_for_unknown_name() {
        assert!(curated_icon("no-such-glyph").is_none());
    }

    #[rstest]
    #[case::empty("")]
    #[case::blank("   ")]
    #[case::name_prefix("heart")]
    #[case::uppercase("HEART")]
    #[case::padded("  Heart  ")]
    #[case::hyphenated_prefix("heart-hand")]
    #[case::spaced_prefix("heart hand")]
    #[case::title_case("Heart Handshake")]
    #[case::infix("rt handsh")]
    #[case::alias("support")]
    #[case::second_alias("charity")]
    #[case::uppercase_alias("CARE")]
    fn search_matches(#[case] query: &str) {
        let icon = curated_icon("heart-handshake").expect("the roster carries heart-handshake");

        assert!(icon.matches(query));
    }

    #[rstest]
    #[case::other_glyph("rocket")]
    #[case::other_category("nature")]
    #[case::nonsense("zzz")]
    #[case::longer_than_name("handshakes")]
    #[case::double_space("heart  handshake")]
    fn search_rejects(#[case] query: &str) {
        let icon = curated_icon("heart-handshake").expect("the roster carries heart-handshake");

        assert!(!icon.matches(query));
    }
}

mod glyph_media {
    use super::*;

    #[test]
    fn names_file_by_content_hash() {
        for icon in CURATED_ICONS {
            let media = glyph_media(&icon_config(icon.name));

            assert!(media.issues.is_empty(), "{}: {:?}", icon.name, media.issues);
            let [resolved] = media.resolved.as_slice() else {
                panic!("{} resolved to {} files", icon.name, media.resolved.len());
            };
            assert_eq!(
                (resolved.file_name(), resolved.bytes(), resolved.key()),
                (
                    format!("{}.{SVG_EXTENSION}", content_identity(icon.bytes())).as_str(),
                    icon.bytes(),
                    ICON
                ),
                "{}",
                icon.name
            );
        }
    }

    #[rstest]
    #[case::blank(" ".to_owned())]
    #[case::underscore("star_filled".to_owned())]
    #[case::uppercase("STAR-FILLED".to_owned())]
    #[case::extension("star-filled.svg".to_owned())]
    #[case::traversal("../star-filled".to_owned())]
    #[case::absolute_path("/etc/passwd".to_owned())]
    #[case::clip_reference(clip_reference(CLIP_ULID))]
    fn reports_unknown_glyph(#[case] stored: String) {
        let media = glyph_media(&icon_config(&stored));

        assert_eq!(
            (media.issues, media.resolved.is_empty()),
            (
                vec![MediaIssue::UnknownGlyph {
                    key: ICON.to_owned(),
                    glyph: stored.clone(),
                }],
                true
            )
        );
    }

    #[rstest]
    #[case::empty(String::new())]
    #[case::imported_image(image_reference(BLOB_IDENTITY))]
    fn ignores_non_glyph_icon(#[case] stored: String) {
        assert_eq!(glyph_media(&icon_config(&stored)), OverlayMedia::default());
    }
}
