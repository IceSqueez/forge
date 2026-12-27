use std::collections::HashMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::StorageError;

pub(crate) const MEDIA_CONTENT_HASH: &str = "sha256";
pub const MEDIA_CONTENT_DIGEST_BYTES: usize = 32;
const MEDIA_BLOB_ID_SEPARATOR: char = '-';

const BYTES_PER_MIB: u64 = 1024 * 1024;
pub(crate) const MAX_AUDIO_BLOB_BYTES: u64 = 50 * BYTES_PER_MIB;
pub(crate) const MAX_IMAGE_BLOB_BYTES: u64 = 10 * BYTES_PER_MIB;

const MEDIA_LABEL_MAX_CHARS: usize = 120;
const MEDIA_LABEL_FALLBACK: &str = "untitled";
const EXTENSION_SEPARATOR: char = '.';

const MAGIC_RIFF: &[u8] = b"RIFF";
const MAGIC_RIFF_WAVE: &[u8] = b"WAVE";
const MAGIC_RIFF_WEBP: &[u8] = b"WEBP";
const RIFF_FORM_OFFSET: usize = 8;
const MAGIC_OGG: &[u8] = b"OggS";
const MAGIC_FLAC: &[u8] = b"fLaC";
const MAGIC_ID3: &[u8] = b"ID3";
const MP3_FRAME_SYNC_BYTE: u8 = 0xFF;
const MP3_FRAME_SYNC_MASK: u8 = 0xE0;
const MP3_FRAME_SYNC_LEN: usize = 2;
const MAGIC_PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAGIC_GIF87A: &[u8] = b"GIF87a";
const MAGIC_GIF89A: &[u8] = b"GIF89a";
const ISO_BMFF_BOX_TYPE_OFFSET: usize = 4;
const MAGIC_ISO_BMFF_FTYP: &[u8] = b"ftyp";
const ISO_BMFF_BRAND_OFFSET: usize = 8;
const ISO_BMFF_BRAND_LEN: usize = 4;
const ISO_BMFF_AUDIO_BRANDS: [&[u8]; 2] = [b"M4A ", b"M4B "];
const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const SVG_SNIFF_WINDOW_BYTES: usize = 1024;
const SVG_XML_PROLOG: &str = "<?xml";
const SVG_ROOT_ELEMENT: &str = "<svg";

const FORMAT_TOKEN_WAV: &str = "wav";
const FORMAT_TOKEN_MP3: &str = "mp3";
const FORMAT_TOKEN_OGG: &str = "ogg";
const FORMAT_TOKEN_FLAC: &str = "flac";
const FORMAT_TOKEN_M4A: &str = "m4a";
const FORMAT_TOKEN_PNG: &str = "png";
const FORMAT_TOKEN_GIF: &str = "gif";
const FORMAT_TOKEN_WEBP: &str = "webp";
const FORMAT_TOKEN_SVG: &str = "svg";
const EXTENSION_ALIAS_MP4: &str = "mp4";
const EXTENSION_ALIAS_M4B: &str = "m4b";

const KIND_TOKEN_AUDIO: &str = "audio";
const KIND_TOKEN_IMAGE: &str = "image";

const REFERRER_TOKEN_SOUNDBOARD_CLIP: &str = "soundboard_clip";
const REFERRER_TOKEN_OVERLAY: &str = "overlay";
const REFERRER_TOKEN_LIBRARY: &str = "library";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Audio,
    Image,
}

impl MediaKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Audio => KIND_TOKEN_AUDIO,
            Self::Image => KIND_TOKEN_IMAGE,
        }
    }

    pub const fn max_blob_bytes(self) -> u64 {
        match self {
            Self::Audio => MAX_AUDIO_BLOB_BYTES,
            Self::Image => MAX_IMAGE_BLOB_BYTES,
        }
    }
}

impl std::fmt::Display for MediaKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaFormat {
    Wav,
    Mp3,
    Ogg,
    Flac,
    M4a,
    Png,
    Gif,
    Webp,
    Svg,
}

impl MediaFormat {
    pub const ACCEPTED: &'static [MediaFormat] = &[
        Self::Wav,
        Self::Mp3,
        Self::Ogg,
        Self::Flac,
        Self::M4a,
        Self::Png,
        Self::Gif,
        Self::Webp,
        Self::Svg,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wav => FORMAT_TOKEN_WAV,
            Self::Mp3 => FORMAT_TOKEN_MP3,
            Self::Ogg => FORMAT_TOKEN_OGG,
            Self::Flac => FORMAT_TOKEN_FLAC,
            Self::M4a => FORMAT_TOKEN_M4A,
            Self::Png => FORMAT_TOKEN_PNG,
            Self::Gif => FORMAT_TOKEN_GIF,
            Self::Webp => FORMAT_TOKEN_WEBP,
            Self::Svg => FORMAT_TOKEN_SVG,
        }
    }

    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Wav => "audio/wav",
            Self::Mp3 => "audio/mpeg",
            Self::Ogg => "audio/ogg",
            Self::Flac => "audio/flac",
            Self::M4a => "audio/mp4",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Svg => "image/svg+xml",
        }
    }

    pub const fn kind(self) -> MediaKind {
        match self {
            Self::Wav | Self::Mp3 | Self::Ogg | Self::Flac | Self::M4a => MediaKind::Audio,
            Self::Png | Self::Gif | Self::Webp | Self::Svg => MediaKind::Image,
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        Self::ACCEPTED
            .iter()
            .copied()
            .find(|format| format.as_str() == token)
    }

    pub(crate) fn from_extension(extension: &str) -> Option<Self> {
        let lowered = extension.to_ascii_lowercase();
        match lowered.as_str() {
            EXTENSION_ALIAS_MP4 | EXTENSION_ALIAS_M4B => Some(Self::M4a),
            other => Self::parse(other),
        }
    }
}

impl std::fmt::Display for MediaFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

fn starts_with(bytes: &[u8], magic: &[u8]) -> bool {
    bytes.len() >= magic.len() && &bytes[..magic.len()] == magic
}

fn matches_at(bytes: &[u8], offset: usize, magic: &[u8]) -> bool {
    let end = offset + magic.len();
    bytes.len() >= end && &bytes[offset..end] == magic
}

fn sniff_riff(bytes: &[u8]) -> Option<MediaFormat> {
    if !starts_with(bytes, MAGIC_RIFF) {
        return None;
    }
    if matches_at(bytes, RIFF_FORM_OFFSET, MAGIC_RIFF_WAVE) {
        return Some(MediaFormat::Wav);
    }
    if matches_at(bytes, RIFF_FORM_OFFSET, MAGIC_RIFF_WEBP) {
        return Some(MediaFormat::Webp);
    }
    None
}

fn sniff_iso_bmff_audio(bytes: &[u8]) -> Option<MediaFormat> {
    if !matches_at(bytes, ISO_BMFF_BOX_TYPE_OFFSET, MAGIC_ISO_BMFF_FTYP) {
        return None;
    }
    let end = ISO_BMFF_BRAND_OFFSET + ISO_BMFF_BRAND_LEN;
    if bytes.len() < end {
        return None;
    }
    let brand = &bytes[ISO_BMFF_BRAND_OFFSET..end];
    ISO_BMFF_AUDIO_BRANDS
        .contains(&brand)
        .then_some(MediaFormat::M4a)
}

fn sniff_mp3(bytes: &[u8]) -> Option<MediaFormat> {
    if starts_with(bytes, MAGIC_ID3) {
        return Some(MediaFormat::Mp3);
    }
    if bytes.len() < MP3_FRAME_SYNC_LEN {
        return None;
    }
    (bytes[0] == MP3_FRAME_SYNC_BYTE && bytes[1] & MP3_FRAME_SYNC_MASK == MP3_FRAME_SYNC_MASK)
        .then_some(MediaFormat::Mp3)
}

fn sniff_svg(bytes: &[u8]) -> Option<MediaFormat> {
    let body = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
    let window = &body[..body.len().min(SVG_SNIFF_WINDOW_BYTES)];
    let text = match std::str::from_utf8(window) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(&window[..error.valid_up_to()]).ok()?,
    };
    let opening = text.trim_start();
    let prologue_is_markup =
        opening.starts_with(SVG_XML_PROLOG) || opening.starts_with(SVG_ROOT_ELEMENT);
    (prologue_is_markup && text.contains(SVG_ROOT_ELEMENT)).then_some(MediaFormat::Svg)
}

pub fn sniff(bytes: &[u8]) -> Option<MediaFormat> {
    if starts_with(bytes, MAGIC_PNG) {
        return Some(MediaFormat::Png);
    }
    if starts_with(bytes, MAGIC_GIF87A) || starts_with(bytes, MAGIC_GIF89A) {
        return Some(MediaFormat::Gif);
    }
    if let Some(format) = sniff_riff(bytes) {
        return Some(format);
    }
    if starts_with(bytes, MAGIC_OGG) {
        return Some(MediaFormat::Ogg);
    }
    if starts_with(bytes, MAGIC_FLAC) {
        return Some(MediaFormat::Flac);
    }
    if let Some(format) = sniff_iso_bmff_audio(bytes) {
        return Some(format);
    }
    if let Some(format) = sniff_svg(bytes) {
        return Some(format);
    }
    sniff_mp3(bytes)
}

pub fn sanitize_label(raw: &str) -> String {
    let mut label = String::with_capacity(raw.len());
    let mut pending_space = false;

    for ch in raw.chars() {
        if std::path::is_separator(ch) || ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            pending_space = !label.is_empty();
            continue;
        }
        if pending_space {
            label.push(' ');
            pending_space = false;
        }
        label.push(ch);
    }

    let trimmed = label.trim_start_matches(EXTENSION_SEPARATOR).trim();
    let clipped: String = trimmed.chars().take(MEDIA_LABEL_MAX_CHARS).collect();

    if clipped.is_empty() {
        MEDIA_LABEL_FALLBACK.to_owned()
    } else {
        clipped
    }
}

fn claimed_format(label: &str) -> Option<MediaFormat> {
    let extension = label.rsplit_once(EXTENSION_SEPARATOR).map(|(_, ext)| ext)?;
    MediaFormat::from_extension(extension)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedMedia {
    pub format: MediaFormat,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MediaRefusal {
    #[error("'{label}' is not an accepted audio or image file")]
    Unsupported { label: String },

    #[error("'{label}' is named {claimed} but its content is {detected}")]
    TypeMismatch {
        label: String,
        claimed: MediaFormat,
        detected: MediaFormat,
    },

    #[error("'{label}' is {size} bytes, over the {limit} byte limit for {kind} files")]
    TooLarge {
        label: String,
        size: u64,
        limit: u64,
        kind: MediaKind,
    },
}

pub fn accept_media(label: &str, bytes: &[u8]) -> Result<AcceptedMedia, StorageError> {
    let sanitized = sanitize_label(label);

    let Some(detected) = sniff(bytes) else {
        return Err(StorageError::MediaRefused(MediaRefusal::Unsupported {
            label: sanitized,
        }));
    };

    if let Some(claimed) = claimed_format(&sanitized)
        && claimed != detected
    {
        return Err(StorageError::MediaRefused(MediaRefusal::TypeMismatch {
            label: sanitized,
            claimed,
            detected,
        }));
    }

    let size = bytes.len() as u64;
    let kind = detected.kind();
    let limit = kind.max_blob_bytes();
    if size > limit {
        return Err(StorageError::MediaRefused(MediaRefusal::TooLarge {
            label: sanitized,
            size,
            limit,
            kind,
        }));
    }

    Ok(AcceptedMedia {
        format: detected,
        label: sanitized,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct MediaBlobId(String);

impl MediaBlobId {
    pub fn from_digest(digest: &[u8; MEDIA_CONTENT_DIGEST_BYTES]) -> Self {
        Self(format!(
            "{MEDIA_CONTENT_HASH}{MEDIA_BLOB_ID_SEPARATOR}{}",
            forge_types::to_lower_hex(digest)
        ))
    }

    pub fn from_stored(raw: impl Into<String>) -> Result<Self, StorageError> {
        let raw = raw.into();
        if is_blob_id_shape(&raw) {
            Ok(Self(raw))
        } else {
            Err(StorageError::MalformedMediaBlobId { raw })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_blob_id_shape(raw: &str) -> bool {
    raw.strip_prefix(MEDIA_CONTENT_HASH)
        .and_then(|rest| rest.strip_prefix(MEDIA_BLOB_ID_SEPARATOR))
        .is_some_and(|hex| {
            hex.len() == MEDIA_CONTENT_DIGEST_BYTES * 2
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

impl TryFrom<String> for MediaBlobId {
    type Error = StorageError;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::from_stored(raw)
    }
}

impl std::fmt::Display for MediaBlobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaBlob {
    pub id: MediaBlobId,
    pub format: MediaFormat,
    pub byte_size: u64,
    pub label: String,
    pub imported_at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaReferrerKind {
    SoundboardClip,
    Overlay,
    Library,
}

impl MediaReferrerKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SoundboardClip => REFERRER_TOKEN_SOUNDBOARD_CLIP,
            Self::Overlay => REFERRER_TOKEN_OVERLAY,
            Self::Library => REFERRER_TOKEN_LIBRARY,
        }
    }
}

impl std::fmt::Display for MediaReferrerKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MediaReferrer {
    pub kind: MediaReferrerKind,
    pub id: String,
    pub slot: String,
}

impl MediaReferrer {
    pub fn new(kind: MediaReferrerKind, id: impl Into<String>, slot: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
            slot: slot.into(),
        }
    }
}

pub fn library_referrer(id: &MediaBlobId) -> MediaReferrer {
    MediaReferrer::new(
        MediaReferrerKind::Library,
        id.as_str(),
        MediaKind::Image.as_str(),
    )
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait MediaRepo: Send + Sync {
    async fn store(&self, label: &str, bytes: Vec<u8>) -> Result<MediaBlob, StorageError>;

    async fn import_file(&self, source: &Path) -> Result<MediaBlob, StorageError>;

    async fn get(&self, id: &MediaBlobId) -> Result<Option<MediaBlob>, StorageError>;

    async fn list(&self) -> Result<Vec<MediaBlob>, StorageError>;

    async fn total_bytes(&self) -> Result<u64, StorageError>;

    async fn resolve(&self, id: &MediaBlobId) -> Result<PathBuf, StorageError>;

    async fn read(&self, id: &MediaBlobId) -> Result<Vec<u8>, StorageError>;

    async fn delete(&self, id: &MediaBlobId) -> Result<bool, StorageError>;

    async fn retain(&self, referrer: &MediaReferrer, id: &MediaBlobId) -> Result<(), StorageError>;

    async fn release(&self, referrer: &MediaReferrer) -> Result<bool, StorageError>;

    async fn release_all(
        &self,
        kind: MediaReferrerKind,
        referrer_id: &str,
    ) -> Result<u64, StorageError>;

    async fn blob_of(&self, referrer: &MediaReferrer) -> Result<Option<MediaBlobId>, StorageError>;

    async fn blobs_by_referrer_id(
        &self,
        kind: MediaReferrerKind,
        slot: &str,
    ) -> Result<HashMap<String, MediaBlobId>, StorageError>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const WAV: &[u8] = b"RIFF\x04\x00\x00\x00WAVE";
    const WEBP: &[u8] = b"RIFF\x04\x00\x00\x00WEBP";
    const OGG: &[u8] = b"OggS\x00\x02\x00\x00";
    const FLAC: &[u8] = b"fLaC\x00\x00\x00\x22";
    const MP3_ID3: &[u8] = b"ID3\x03\x00\x00\x00";
    const MP3_FRAME_SYNC: &[u8] = b"\xff\xfb\x90\x00";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0d";
    const GIF87A: &[u8] = b"GIF87a";
    const GIF89A: &[u8] = b"GIF89a";
    const M4A: &[u8] = b"\x00\x00\x00\x20ftypM4A \x00\x00\x02\x00";
    const M4B: &[u8] = b"\x00\x00\x00\x20ftypM4B \x00\x00\x02\x00";
    const MP4_ISOM: &[u8] = b"\x00\x00\x00\x20ftypisom\x00\x00\x02\x00";
    const MP4_MP42: &[u8] = b"\x00\x00\x00\x20ftypmp42\x00\x00\x02\x00";
    const SVG_PLAIN: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>";
    const SVG_PROLOG: &[u8] = b"<?xml version=\"1.0\"?>\n<svg width=\"8\"></svg>";
    const SVG_LEADING_WHITESPACE: &[u8] = b"\n\t  <svg></svg>";
    const SVG_WITH_BOM: &[u8] = b"\xef\xbb\xbf<svg></svg>";
    const HTML_MENTIONING_SVG: &[u8] =
        b"<html><body><p>a long paragraph</p><svg></svg></body></html>";
    const XML_WITHOUT_SVG: &[u8] = b"<?xml version=\"1.0\"?><rss><channel/></rss>";
    const RANDOM: &[u8] = b"\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09";
    const AVI: &[u8] = b"RIFF\x04\x00\x00\x00AVI ";

    const IMAGE_CAP_BYTES: usize = 10 * 1024 * 1024;
    const AUDIO_CAP_BYTES: usize = 50 * 1024 * 1024;
    const LABEL_MAX_CHARS: usize = 120;

    fn padded(magic: &[u8], total: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; total];
        bytes[..magic.len()].copy_from_slice(magic);
        bytes
    }

    fn hex() -> String {
        "0123456789abcdef".repeat(4)
    }

    mod sniff {
        use super::*;

        #[rstest]
        #[case::wav(WAV, MediaFormat::Wav)]
        #[case::webp(WEBP, MediaFormat::Webp)]
        #[case::ogg(OGG, MediaFormat::Ogg)]
        #[case::flac(FLAC, MediaFormat::Flac)]
        #[case::mp3_id3(MP3_ID3, MediaFormat::Mp3)]
        #[case::mp3_frame_sync(MP3_FRAME_SYNC, MediaFormat::Mp3)]
        #[case::png(PNG, MediaFormat::Png)]
        #[case::gif87a(GIF87A, MediaFormat::Gif)]
        #[case::gif89a(GIF89A, MediaFormat::Gif)]
        #[case::m4a(M4A, MediaFormat::M4a)]
        #[case::m4b(M4B, MediaFormat::M4a)]
        #[case::svg_plain(SVG_PLAIN, MediaFormat::Svg)]
        #[case::svg_prolog(SVG_PROLOG, MediaFormat::Svg)]
        #[case::svg_leading_whitespace(SVG_LEADING_WHITESPACE, MediaFormat::Svg)]
        #[case::svg_bom(SVG_WITH_BOM, MediaFormat::Svg)]
        fn detects_format(#[case] bytes: &[u8], #[case] expected: MediaFormat) {
            assert_eq!(sniff(bytes), Some(expected));
        }

        #[rstest]
        #[case::mp4_isom(MP4_ISOM)]
        #[case::mp4_mp42(MP4_MP42)]
        #[case::avi(AVI)]
        #[case::html_mentioning_svg(HTML_MENTIONING_SVG)]
        #[case::xml_without_svg(XML_WITHOUT_SVG)]
        #[case::random(RANDOM)]
        #[case::empty(b"")]
        fn returns_none_for_unsupported_content(#[case] bytes: &[u8]) {
            assert_eq!(sniff(bytes), None);
        }

        #[test]
        fn returns_none_when_svg_starts_after_window() {
            let mut deep = vec![b' '; 4096];
            deep.extend_from_slice(SVG_PLAIN);

            assert_eq!(sniff(&deep), None);
        }
    }

    mod accept_media {
        use super::*;

        fn type_mismatch(label: &str, bytes: &[u8]) -> (String, MediaFormat, MediaFormat) {
            match accept_media(label, bytes) {
                Err(StorageError::MediaRefused(MediaRefusal::TypeMismatch {
                    label,
                    claimed,
                    detected,
                })) => (label, claimed, detected),
                other => panic!("{label:?} was not refused as a type mismatch: {other:?}"),
            }
        }

        #[rstest]
        #[case::mp3_holding_png("logo.mp3", PNG, MediaFormat::Mp3, MediaFormat::Png)]
        #[case::png_holding_gif("pic.png", GIF89A, MediaFormat::Png, MediaFormat::Gif)]
        #[case::ogg_holding_wav("chime.ogg", WAV, MediaFormat::Ogg, MediaFormat::Wav)]
        #[case::svg_holding_webp("drawing.svg", WEBP, MediaFormat::Svg, MediaFormat::Webp)]
        fn refuses_contradicting_extension(
            #[case] label: &str,
            #[case] bytes: &[u8],
            #[case] claimed: MediaFormat,
            #[case] detected: MediaFormat,
        ) {
            let (_, got_claimed, got_detected) = type_mismatch(label, bytes);

            assert_eq!((got_claimed, got_detected), (claimed, detected));
        }

        #[rstest]
        #[case::trailing_space("logo.mp3 ")]
        #[case::trailing_slash("logo.mp3/")]
        #[case::control_char("logo.mp\u{7}3")]
        #[case::padded("\tlogo.mp3\n")]
        fn reports_sanitized_label_in_type_mismatch(#[case] label: &str) {
            let (reported, _, _) = type_mismatch(label, PNG);

            assert_eq!(reported, "logo.mp3");
        }

        #[test]
        fn refuses_unsupported_content() {
            let error = accept_media("notes.txt", RANDOM).unwrap_err();

            assert!(matches!(
                error,
                StorageError::MediaRefused(MediaRefusal::Unsupported { label }) if label == "notes.txt"
            ));
        }

        #[rstest]
        #[case::m4b_label("voice.m4b", M4B, MediaFormat::M4a)]
        #[case::mp4_label("voice.mp4", M4A, MediaFormat::M4a)]
        #[case::upper_extension("voice.M4A", M4A, MediaFormat::M4a)]
        #[case::no_extension("fanfare", WAV, MediaFormat::Wav)]
        #[case::unknown_extension("archive.xyz", WAV, MediaFormat::Wav)]
        #[case::dotted_name("no.extension.here.flac", FLAC, MediaFormat::Flac)]
        fn detects_format_from_content_over_extension(
            #[case] label: &str,
            #[case] bytes: &[u8],
            #[case] expected: MediaFormat,
        ) {
            assert_eq!(accept_media(label, bytes).unwrap().format, expected);
        }

        #[rstest]
        #[case::image(GIF89A, IMAGE_CAP_BYTES)]
        #[case::audio(WAV, AUDIO_CAP_BYTES)]
        fn accepts_file_at_kind_cap(#[case] magic: &[u8], #[case] cap: usize) {
            assert!(accept_media("at-cap", &padded(magic, cap)).is_ok());
        }

        #[rstest]
        #[case::image(GIF89A, IMAGE_CAP_BYTES, MediaKind::Image)]
        #[case::audio(WAV, AUDIO_CAP_BYTES, MediaKind::Audio)]
        fn refuses_file_one_byte_over_kind_cap(
            #[case] magic: &[u8],
            #[case] cap: usize,
            #[case] kind: MediaKind,
        ) {
            let error = accept_media("over-cap", &padded(magic, cap + 1)).unwrap_err();

            assert!(matches!(
                error,
                StorageError::MediaRefused(MediaRefusal::TooLarge { size, limit, kind: reported, .. })
                    if (size, limit, reported) == ((cap + 1) as u64, cap as u64, kind)
            ));
        }
    }

    mod sanitize_label {
        use super::*;

        #[rstest]
        #[case::traversal("../../../etc/passwd", "etcpasswd")]
        #[case::dot_dot("..", "untitled")]
        #[case::absolute("/absolute/fanfare.wav", "absolutefanfare.wav")]
        #[case::hidden(".hidden.wav", "hidden.wav")]
        #[case::control_chars("bell\u{7}\u{1b}.wav", "bell.wav")]
        #[case::runs_of_spaces("  spaced   out  .wav ", "spaced out .wav")]
        #[case::empty("", "untitled")]
        #[case::only_slashes("///", "untitled")]
        #[case::blank("   ", "untitled")]
        #[case::cyrillic("Мелодія.wav", "Мелодія.wav")]
        fn sanitizes_label(#[case] raw: &str, #[case] expected: &str) {
            assert_eq!(sanitize_label(raw), expected);
        }

        #[test]
        fn clips_overlong_name_to_max_chars() {
            assert_eq!(
                sanitize_label(&"x".repeat(LABEL_MAX_CHARS + 40)),
                "x".repeat(LABEL_MAX_CHARS)
            );
        }
    }

    mod blob_id {
        use super::*;

        #[rstest]
        #[case::zeros(0x00, "00")]
        #[case::ones(0xff, "ff")]
        #[case::low_nibble(0x0a, "0a")]
        fn from_digest_renders_lowercase_padded_hex(#[case] byte: u8, #[case] pair: &str) {
            assert_eq!(
                MediaBlobId::from_digest(&[byte; MEDIA_CONTENT_DIGEST_BYTES]).as_str(),
                format!("sha256-{}", pair.repeat(32))
            );
        }

        #[rstest]
        #[case::zeros([0x00u8; MEDIA_CONTENT_DIGEST_BYTES])]
        #[case::ones([0xffu8; MEDIA_CONTENT_DIGEST_BYTES])]
        #[case::ascending(core::array::from_fn(|i| i as u8))]
        fn from_stored_accepts_minted_id(#[case] digest: [u8; MEDIA_CONTENT_DIGEST_BYTES]) {
            let minted = MediaBlobId::from_digest(&digest);

            assert_eq!(MediaBlobId::from_stored(minted.as_str()).unwrap(), minted);
        }

        #[rstest]
        #[case::uppercase_hex(format!("sha256-{}", hex().to_uppercase()))]
        #[case::one_uppercase_digit(format!("sha256-{}A", &hex()[1..]))]
        #[case::one_digit_short(format!("sha256-{}", &hex()[1..]))]
        #[case::one_digit_long(format!("sha256-{}0", hex()))]
        #[case::non_hex_digit(format!("sha256-{}g", &hex()[1..]))]
        #[case::missing_prefix(hex())]
        #[case::missing_separator(format!("sha256{}", hex()))]
        #[case::underscore_separator(format!("sha256_{}", hex()))]
        #[case::uppercase_prefix(format!("SHA256-{}", hex()))]
        #[case::other_algorithm(format!("sha512-{}", hex()))]
        #[case::leading_space(format!(" sha256-{}", hex()))]
        #[case::trailing_newline(format!("sha256-{}\n", &hex()[1..]))]
        #[case::non_ascii(format!("sha256-{}\u{e9}", &hex()[2..]))]
        #[case::embedded_slash(format!("sha256-{}/x", &hex()[..62]))]
        #[case::traversal_prefix(format!("../sha256-{}", hex()))]
        #[case::traversal("../../etc/passwd".to_owned())]
        #[case::prefix_only("sha256-".to_owned())]
        #[case::empty(String::new())]
        fn from_stored_rejects_malformed_id_echoing_it(#[case] raw: String) {
            let error = MediaBlobId::from_stored(raw.clone()).unwrap_err();

            assert!(
                matches!(&error, StorageError::MalformedMediaBlobId { raw: echoed } if *echoed == raw)
            );
        }

        #[test]
        fn deserialize_rejects_malformed_id_naming_it() {
            let raw = format!("../sha256-{}", hex());
            let json = serde_json::to_string(&raw).unwrap();

            let error = serde_json::from_str::<MediaBlobId>(&json).unwrap_err();

            assert!(
                error
                    .to_string()
                    .contains(&StorageError::MalformedMediaBlobId { raw }.to_string())
            );
        }
    }

    mod media_format {
        use super::*;

        #[rstest]
        #[case::mp3("mp3", MediaFormat::Mp3)]
        #[case::upper_mp3("MP3", MediaFormat::Mp3)]
        #[case::mp4("mp4", MediaFormat::M4a)]
        #[case::m4b("m4b", MediaFormat::M4a)]
        #[case::upper_m4b("M4B", MediaFormat::M4a)]
        #[case::svg("svg", MediaFormat::Svg)]
        fn from_extension_resolves_alias(#[case] extension: &str, #[case] expected: MediaFormat) {
            assert_eq!(MediaFormat::from_extension(extension), Some(expected));
        }

        #[rstest]
        #[case::aac("aac")]
        #[case::jpg("jpg")]
        #[case::empty("")]
        #[case::mime_type("audio/mpeg")]
        fn from_extension_rejects_unknown(#[case] extension: &str) {
            assert_eq!(MediaFormat::from_extension(extension), None);
        }
    }
}
