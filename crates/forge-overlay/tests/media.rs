#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::BLOB_IDENTITY;

use forge_overlay::config::{DEFAULT_ICON, HEADLINE, ICON, SOUND, SUBLINE};
use forge_overlay::{
    ClipReference, EmittedIcon, GENERATED_MEDIA_DIRECTORY, IconValue, ImageReference, MediaValue,
    OverlayConfig, OverlayError, ResolvedMedia, clip_reference, clip_references, emitted_icon,
    emitted_media_value, image_reference, image_references, read_icon_value, read_media_value,
};
use forge_types::Variant;
use rstest::rstest;

const CLIP_ULID: &str = "01j9p4s2m7q8v3x5y6z7a8b9c0";
const WAV: &str = "wav";
const SVG: &str = "svg";
const LEGACY_FILE: &str = "fanfare.mp3";

fn config(pairs: &[(&str, &str)]) -> OverlayConfig {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), Variant::String((*value).to_owned())))
        .collect()
}

fn resolved(key: &str) -> ResolvedMedia {
    ResolvedMedia::new(key, BLOB_IDENTITY, WAV, b"RIFF".to_vec()).expect("a content id is a token")
}

fn resolved_glyph() -> ResolvedMedia {
    ResolvedMedia::new(ICON, BLOB_IDENTITY, SVG, b"<svg/>".to_vec())
        .expect("a content id is a token")
}

#[rstest]
#[case::empty("", MediaValue::Empty)]
#[case::legacy_file(LEGACY_FILE, MediaValue::File(LEGACY_FILE))]
#[case::nested_file("forge-media/x.wav", MediaValue::File("forge-media/x.wav"))]
#[case::empty_clip("clip:", MediaValue::Clip(""))]
#[case::clip("clip:01j9p4s2m7q8v3x5y6z7a8b9c0", MediaValue::Clip(CLIP_ULID))]
#[case::image_prefix_as_file(
    "image:01j9p4s2m7q8v3x5y6z7a8b9c0",
    MediaValue::File("image:01j9p4s2m7q8v3x5y6z7a8b9c0")
)]
fn reads_stored_sound(#[case] stored: &str, #[case] expected: MediaValue<'static>) {
    assert_eq!(read_media_value(stored), expected);
}

#[rstest]
#[case::empty("", IconValue::Empty)]
#[case::glyph(DEFAULT_ICON, IconValue::Glyph(DEFAULT_ICON))]
#[case::blank_glyph(" ", IconValue::Glyph(" "))]
#[case::empty_image("image:", IconValue::Image(""))]
#[case::image(
    "image:sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8",
    IconValue::Image(BLOB_IDENTITY)
)]
#[case::clip_prefix_as_glyph(
    "clip:01j9p4s2m7q8v3x5y6z7a8b9c0",
    IconValue::Glyph("clip:01j9p4s2m7q8v3x5y6z7a8b9c0")
)]
fn reads_stored_icon(#[case] stored: &str, #[case] expected: IconValue<'static>) {
    assert_eq!(read_icon_value(stored), expected);
}

mod references {
    use super::*;

    fn wording_with_references() -> OverlayConfig {
        let clip = clip_reference(CLIP_ULID);
        let image = image_reference(BLOB_IDENTITY);
        config(&[
            (SOUND, clip.as_str()),
            (ICON, image.as_str()),
            (HEADLINE, clip.as_str()),
            (SUBLINE, image.as_str()),
        ])
    }

    #[test]
    fn reads_clip_only_from_sound_key() {
        assert_eq!(
            clip_references(&wording_with_references()),
            vec![ClipReference {
                key: SOUND.to_owned(),
                clip: CLIP_ULID.to_owned(),
            }]
        );
    }

    #[test]
    fn reads_image_only_from_icon_key() {
        assert_eq!(
            image_references(&wording_with_references()),
            vec![ImageReference {
                key: ICON.to_owned(),
                image: BLOB_IDENTITY.to_owned(),
            }]
        );
    }

    fn crossed() -> OverlayConfig {
        config(&[
            (SOUND, image_reference(BLOB_IDENTITY).as_str()),
            (ICON, clip_reference(CLIP_ULID).as_str()),
        ])
    }

    fn non_string() -> OverlayConfig {
        [
            (SOUND.to_owned(), Variant::Int(7)),
            (ICON.to_owned(), Variant::Bool(true)),
        ]
        .into_iter()
        .collect()
    }

    #[rstest]
    #[case::crossed_vocabulary(crossed())]
    #[case::non_string_value(non_string())]
    fn finds_no_clip(#[case] stored: OverlayConfig) {
        assert!(clip_references(&stored).is_empty());
    }

    #[rstest]
    #[case::crossed_vocabulary(crossed())]
    #[case::non_string_value(non_string())]
    fn finds_no_image(#[case] stored: OverlayConfig) {
        assert!(image_references(&stored).is_empty());
    }
}

mod resolved_media {
    use super::*;

    #[rstest]
    #[case::uppercase_identity("SHA256-AB", WAV)]
    #[case::underscore("sha256_ab", WAV)]
    #[case::space("sha256 ab", WAV)]
    #[case::dot_in_identity("sha256-ab.wav", WAV)]
    #[case::parent_traversal("..", WAV)]
    #[case::current_directory(".", WAV)]
    #[case::unix_separator("a/b", WAV)]
    #[case::windows_separator("a\\b", WAV)]
    #[case::absolute_path("/abs", WAV)]
    #[case::non_ascii_identity("sha256-\u{0430}b", WAV)]
    #[case::empty_identity("", WAV)]
    #[case::uppercase_extension(BLOB_IDENTITY, "WAV")]
    #[case::hyphen_in_extension(BLOB_IDENTITY, "wa-v")]
    #[case::dot_in_extension(BLOB_IDENTITY, "w.av")]
    #[case::escaping_extension(BLOB_IDENTITY, "../wav")]
    #[case::empty_extension(BLOB_IDENTITY, "")]
    fn rejects_unsafe_name(#[case] identity: &str, #[case] extension: &str) {
        let refused = ResolvedMedia::new(SOUND, identity, extension, Vec::new())
            .expect_err("a name that reaches a path must be a token");

        assert!(
            matches!(&refused, OverlayError::UnsafeMediaName(got) if got == &format!("{identity}.{extension}")),
            "{refused:?}"
        );
    }

    #[test]
    fn file_name_is_content_identity() {
        assert_eq!(
            resolved(SOUND).file_name(),
            format!("{BLOB_IDENTITY}.{WAV}")
        );
    }

    #[test]
    fn page_path_is_under_generated_namespace() {
        assert_eq!(
            resolved(SOUND).page_path(),
            format!("{GENERATED_MEDIA_DIRECTORY}/{BLOB_IDENTITY}.{WAV}")
        );
    }
}

mod emitted {
    use super::*;

    #[rstest]
    #[case::resolved(SOUND, clip_reference(CLIP_ULID), true, Some(resolved(SOUND).page_path()))]
    #[case::unresolved(SOUND, clip_reference(CLIP_ULID), false, Some(String::new()))]
    #[case::legacy_file(SOUND, LEGACY_FILE.to_owned(), false, None)]
    #[case::empty(SOUND, String::new(), false, None)]
    #[case::non_media_key(HEADLINE, clip_reference(CLIP_ULID), true, None)]
    #[case::icon_key(ICON, image_reference(BLOB_IDENTITY), true, None)]
    fn media_value(
        #[case] key: &str,
        #[case] stored: String,
        #[case] is_resolved: bool,
        #[case] expected: Option<String>,
    ) {
        let media = resolved(SOUND);

        assert_eq!(
            emitted_media_value(key, &stored, is_resolved.then_some(&media)),
            expected
        );
    }

    #[rstest]
    #[case::curated_glyph(DEFAULT_ICON.to_owned(), true, true, true)]
    #[case::imported_image(image_reference(BLOB_IDENTITY), true, true, false)]
    #[case::empty(String::new(), false, false, false)]
    #[case::unresolved_glyph(DEFAULT_ICON.to_owned(), false, false, true)]
    #[case::unresolved_image(image_reference(BLOB_IDENTITY), false, false, false)]
    fn icon(
        #[case] stored: String,
        #[case] is_resolved: bool,
        #[case] names_file: bool,
        #[case] tintable: bool,
    ) {
        let media = resolved_glyph();
        let file = if names_file {
            media.page_path()
        } else {
            String::new()
        };

        assert_eq!(
            emitted_icon(&stored, is_resolved.then_some(&media)),
            EmittedIcon { file, tintable }
        );
    }
}
