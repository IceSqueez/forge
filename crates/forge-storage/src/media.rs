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

    pub fn parse(token: &str) -> Option<Self> {
        match token {
            REFERRER_TOKEN_SOUNDBOARD_CLIP => Some(Self::SoundboardClip),
            REFERRER_TOKEN_OVERLAY => Some(Self::Overlay),
            REFERRER_TOKEN_LIBRARY => Some(Self::Library),
            _ => None,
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

    async fn referrers(&self, id: &MediaBlobId) -> Result<Vec<MediaReferrer>, StorageError>;

    async fn blob_of(&self, referrer: &MediaReferrer) -> Result<Option<MediaBlobId>, StorageError>;

    async fn blobs_by_referrer_id(
        &self,
        kind: MediaReferrerKind,
        slot: &str,
    ) -> Result<HashMap<String, MediaBlobId>, StorageError>;
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn sniff_maps_every_accepted_header_to_its_format() {
        for (bytes, expected) in [
            (WAV, MediaFormat::Wav),
            (WEBP, MediaFormat::Webp),
            (OGG, MediaFormat::Ogg),
            (FLAC, MediaFormat::Flac),
            (MP3_ID3, MediaFormat::Mp3),
            (MP3_FRAME_SYNC, MediaFormat::Mp3),
            (PNG, MediaFormat::Png),
            (GIF87A, MediaFormat::Gif),
            (GIF89A, MediaFormat::Gif),
            (M4A, MediaFormat::M4a),
            (M4B, MediaFormat::M4a),
            (SVG_PLAIN, MediaFormat::Svg),
            (SVG_PROLOG, MediaFormat::Svg),
            (SVG_LEADING_WHITESPACE, MediaFormat::Svg),
            (SVG_WITH_BOM, MediaFormat::Svg),
        ] {
            assert_eq!(sniff(bytes), Some(expected), "header {bytes:?}");
        }
    }

    #[test]
    fn sniff_returns_nothing_for_content_outside_the_accepted_list() {
        for bytes in [
            MP4_ISOM,
            MP4_MP42,
            AVI,
            HTML_MENTIONING_SVG,
            XML_WITHOUT_SVG,
            RANDOM,
            b"",
        ] {
            assert_eq!(sniff(bytes), None, "content {bytes:?}");
        }
    }

    #[test]
    fn sniff_reads_only_the_opening_window_for_markup() {
        let mut deep = vec![b' '; 4096];
        deep.extend_from_slice(SVG_PLAIN);
        assert_eq!(sniff(&deep), None);
    }

    #[test]
    fn accept_media_rejects_an_extension_that_contradicts_the_content() {
        for (label, reported_as, bytes, claimed, detected) in [
            (
                "logo.mp3",
                "logo.mp3",
                PNG,
                MediaFormat::Mp3,
                MediaFormat::Png,
            ),
            (
                "pic.png",
                "pic.png",
                GIF89A,
                MediaFormat::Png,
                MediaFormat::Gif,
            ),
            (
                "chime.ogg",
                "chime.ogg",
                WAV,
                MediaFormat::Ogg,
                MediaFormat::Wav,
            ),
            (
                "drawing.svg",
                "drawing.svg",
                WEBP,
                MediaFormat::Svg,
                MediaFormat::Webp,
            ),
            (
                "logo.mp3 ",
                "logo.mp3",
                PNG,
                MediaFormat::Mp3,
                MediaFormat::Png,
            ),
            (
                "logo.mp3/",
                "logo.mp3",
                PNG,
                MediaFormat::Mp3,
                MediaFormat::Png,
            ),
            (
                "logo.mp\u{7}3",
                "logo.mp3",
                PNG,
                MediaFormat::Mp3,
                MediaFormat::Png,
            ),
            (
                "\tlogo.mp3\n",
                "logo.mp3",
                PNG,
                MediaFormat::Mp3,
                MediaFormat::Png,
            ),
        ] {
            let error = accept_media(label, bytes).unwrap_err();
            let StorageError::MediaRefused(MediaRefusal::TypeMismatch {
                label: reported,
                claimed: got_claimed,
                detected: got_detected,
            }) = error
            else {
                panic!("{label:?} was not refused as a type mismatch: {error:?}");
            };
            assert_eq!(
                (reported.as_str(), got_claimed, got_detected),
                (reported_as, claimed, detected)
            );
        }
    }

    #[test]
    fn accept_media_rejects_content_outside_the_accepted_list() {
        for (label, expected_label) in [
            ("notes.txt", "notes.txt"),
            ("../../../etc/passwd", "etcpasswd"),
            ("", "untitled"),
        ] {
            let error = accept_media(label, RANDOM).unwrap_err();
            let StorageError::MediaRefused(MediaRefusal::Unsupported { label: reported }) = error
            else {
                panic!("{label} was not refused as unsupported: {error:?}");
            };
            assert_eq!(reported, expected_label);
        }
    }

    #[test]
    fn accept_media_treats_the_extension_as_a_hint_the_content_may_override() {
        for (label, bytes, expected) in [
            ("voice.m4b", M4B, MediaFormat::M4a),
            ("voice.mp4", M4A, MediaFormat::M4a),
            ("voice.M4A", M4A, MediaFormat::M4a),
            ("fanfare", WAV, MediaFormat::Wav),
            ("archive.xyz", WAV, MediaFormat::Wav),
            ("no.extension.here.flac", FLAC, MediaFormat::Flac),
        ] {
            let accepted = accept_media(label, bytes).unwrap();
            assert_eq!(accepted.format, expected, "label {label}");
        }
    }

    #[test]
    fn accept_media_admits_a_file_sitting_exactly_on_its_kind_cap() {
        for (magic, cap) in [(GIF89A, IMAGE_CAP_BYTES), (WAV, AUDIO_CAP_BYTES)] {
            let bytes = padded(magic, cap);
            assert!(
                accept_media("at-cap", &bytes).is_ok(),
                "a file of exactly {cap} bytes was refused"
            );
        }
    }

    #[test]
    fn accept_media_refuses_a_file_one_byte_over_its_kind_cap() {
        for (magic, cap, kind) in [
            (GIF89A, IMAGE_CAP_BYTES, MediaKind::Image),
            (WAV, AUDIO_CAP_BYTES, MediaKind::Audio),
        ] {
            let bytes = padded(magic, cap + 1);
            let error = accept_media("over-cap", &bytes).unwrap_err();
            let StorageError::MediaRefused(MediaRefusal::TooLarge {
                size,
                limit,
                kind: reported,
                ..
            }) = error
            else {
                panic!("a file of {} bytes was not refused: {error:?}", cap + 1);
            };
            assert_eq!(
                (size, limit, reported),
                ((cap + 1) as u64, cap as u64, kind)
            );
        }
    }

    #[test]
    fn sanitize_label_strips_everything_that_could_steer_a_path() {
        for (raw, expected) in [
            ("../../../etc/passwd", "etcpasswd"),
            ("..", "untitled"),
            ("/absolute/fanfare.wav", "absolutefanfare.wav"),
            (".hidden.wav", "hidden.wav"),
            ("bell\u{7}\u{1b}.wav", "bell.wav"),
            ("  spaced   out  .wav ", "spaced out .wav"),
            ("", "untitled"),
            ("///", "untitled"),
            ("   ", "untitled"),
            ("Мелодія.wav", "Мелодія.wav"),
        ] {
            assert_eq!(sanitize_label(raw), expected, "raw {raw:?}");
        }
    }

    #[test]
    fn sanitize_label_clips_an_overlong_name_to_the_display_ceiling() {
        let clipped = sanitize_label(&"x".repeat(LABEL_MAX_CHARS + 40));
        assert_eq!(clipped, "x".repeat(LABEL_MAX_CHARS));
    }

    #[test]
    fn blob_id_renders_the_digest_as_lowercase_zero_padded_hex() {
        for (digest, expected) in [
            (
                [0x00u8; MEDIA_CONTENT_DIGEST_BYTES],
                format!("sha256-{}", "00".repeat(32)),
            ),
            (
                [0xffu8; MEDIA_CONTENT_DIGEST_BYTES],
                format!("sha256-{}", "ff".repeat(32)),
            ),
            (
                [0x0au8; MEDIA_CONTENT_DIGEST_BYTES],
                format!("sha256-{}", "0a".repeat(32)),
            ),
        ] {
            assert_eq!(MediaBlobId::from_digest(&digest).as_str(), expected);
        }
    }

    #[test]
    fn from_stored_accepts_the_shape_from_digest_produces() {
        for digest in [
            [0x00u8; MEDIA_CONTENT_DIGEST_BYTES],
            [0xffu8; MEDIA_CONTENT_DIGEST_BYTES],
            core::array::from_fn(|i| i as u8),
        ] {
            let minted = MediaBlobId::from_digest(&digest);
            assert_eq!(
                MediaBlobId::from_stored(minted.as_str()).unwrap(),
                minted,
                "{minted} was refused"
            );
        }
    }

    #[test]
    fn from_stored_refuses_anything_but_the_prefix_and_sixty_four_lowercase_hex() {
        let hex = "0123456789abcdef".repeat(4);
        let one_short = &hex[1..];
        for raw in [
            format!("sha256-{}", hex.to_uppercase()),
            format!("sha256-{}A", &hex[1..]),
            format!("sha256-{one_short}"),
            format!("sha256-{hex}0"),
            format!("sha256-{}g", &hex[1..]),
            hex.clone(),
            format!("sha256{hex}"),
            format!("sha256_{hex}"),
            format!("SHA256-{hex}"),
            format!("sha512-{hex}"),
            format!(" sha256-{hex}"),
            format!("sha256-{}\n", &hex[1..]),
            format!("sha256-{}\u{e9}", &hex[2..]),
            format!("sha256-{}", &hex[..62]) + "/x",
            format!("../sha256-{hex}"),
            "../../etc/passwd".to_owned(),
            "sha256-".to_owned(),
            String::new(),
        ] {
            let error = MediaBlobId::from_stored(raw.clone()).unwrap_err();
            assert!(
                matches!(&error, StorageError::MalformedMediaBlobId { raw: echoed } if *echoed == raw),
                "{raw:?} was answered with {error:?}"
            );
        }
    }

    #[test]
    fn blob_id_json_round_trips_as_the_bare_id_string() {
        let id = MediaBlobId::from_digest(&core::array::from_fn(|i| i as u8));

        let json = serde_json::to_string(&id).unwrap();

        assert_eq!(json, format!("\"{id}\""));
        assert_eq!(serde_json::from_str::<MediaBlobId>(&json).unwrap(), id);
    }

    #[test]
    fn blob_id_deserialization_refuses_a_malformed_id_naming_it() {
        let hex = "0123456789abcdef".repeat(4);
        for raw in [
            format!("../sha256-{hex}"),
            format!("sha256-{}", hex.to_uppercase()),
            String::new(),
        ] {
            let json = serde_json::to_string(&raw).unwrap();

            let error = serde_json::from_str::<MediaBlobId>(&json).unwrap_err();

            let refusal = StorageError::MalformedMediaBlobId { raw: raw.clone() }.to_string();
            assert!(error.to_string().contains(&refusal), "{raw:?}: {error}");
        }
    }

    #[test]
    fn from_extension_resolves_the_container_aliases_and_refuses_the_rest() {
        for (extension, expected) in [
            ("mp3", Some(MediaFormat::Mp3)),
            ("MP3", Some(MediaFormat::Mp3)),
            ("mp4", Some(MediaFormat::M4a)),
            ("m4b", Some(MediaFormat::M4a)),
            ("M4B", Some(MediaFormat::M4a)),
            ("svg", Some(MediaFormat::Svg)),
            ("aac", None),
            ("jpg", None),
            ("", None),
            ("audio/mpeg", None),
        ] {
            assert_eq!(
                MediaFormat::from_extension(extension),
                expected,
                "extension {extension:?}"
            );
        }
    }
}
