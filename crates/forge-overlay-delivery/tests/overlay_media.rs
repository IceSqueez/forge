#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_overlay::config::{DEFAULT_ICON, ICON, IMAGE, SOUND};
use forge_overlay::{
    CONFIG_FILE, GENERATED_MEDIA_DIRECTORY, ICON_FILE_FIELD, MaterializeReport, MediaIssue,
    SampleContext, clip_reference, glyph_media, image_reference,
};
use forge_overlay_delivery::{
    OverlayFrameSink, OverlayMediaLibrary, OverlayReceivers, OverlaySampleSource,
    OverlayServiceHandle, OverlayServiceParts,
};
use forge_storage::MockSoundboardClipsRepo;
use forge_storage::settings::core_settings;
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    MediaBlob, MediaBlobId, MediaFormat, MediaReferrerKind, MediaRepo, MockMediaRepo,
    MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo,
    SoundboardClipsRepo, StorageError, StoredClip,
};
use forge_types::{ClipId, OutputDevice, Variant};
use rstest::rstest;
use tempfile::TempDir;
use time::OffsetDateTime;

const ALERT_KIND: &str = "overlay.alert";
const OVERLAY: &str = "sub-alert";
const CLIP_ULID: &str = "01J9P4S2M7Q8V3X5Y6Z7A8B9C0";
const BLOB_ID: &str = "sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8";
const OTHER_BLOB_ID: &str =
    "sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8";
const CLIP_BYTES: &[u8] = b"RIFF\x04\x00\x00\x00WAVE";
const STORE_OFFLINE: &str = "media store offline";

fn clip_id() -> ClipId {
    CLIP_ULID.parse().expect("the fixture clip id is a ulid")
}

fn blob(format: MediaFormat) -> MediaBlob {
    MediaBlob {
        id: MediaBlobId::from_stored(BLOB_ID).expect("fixture blob id is well formed"),
        format,
        byte_size: CLIP_BYTES.len() as u64,
        label: "fanfare.wav".to_owned(),
        imported_at: OffsetDateTime::UNIX_EPOCH,
    }
}

fn clip_row() -> StoredClip {
    StoredClip {
        id: clip_id(),
        name: "Fanfare".to_owned(),
        file_path: PathBuf::from("/library/fanfare.wav"),
        volume: 1.0,
        output_device: OutputDevice::Default,
        hotkey: None,
        created_at: OffsetDateTime::UNIX_EPOCH,
        category: "General".to_owned(),
        loop_playback: false,
        duration_secs: None,
        builtin_id: None,
    }
}

#[derive(Default)]
struct MediaWorld {
    clip_row: Option<StoredClip>,
    clip_lookup_fails: bool,
    blob_lookup_fails: bool,
    source_blob: Option<MediaBlobId>,
    blob: Option<MediaBlob>,
    bytes: Option<Vec<u8>>,
    slots: BTreeMap<String, MediaBlobId>,
    retained: Vec<(String, MediaBlobId)>,
    released: Vec<String>,
    released_all: Vec<(MediaReferrerKind, String)>,
}

impl MediaWorld {
    fn resolvable() -> Self {
        Self {
            clip_row: Some(clip_row()),
            source_blob: Some(
                MediaBlobId::from_stored(BLOB_ID).expect("fixture blob id is well formed"),
            ),
            blob: Some(blob(MediaFormat::Wav)),
            bytes: Some(CLIP_BYTES.to_vec()),
            ..Self::default()
        }
    }
}

type World = Arc<Mutex<MediaWorld>>;

fn offline() -> StorageError {
    StorageError::Connection {
        reason: STORE_OFFLINE.to_owned(),
    }
}

fn media_library(world: &World) -> OverlayMediaLibrary {
    let mut clips = MockSoundboardClipsRepo::new();
    let seen = Arc::clone(world);
    clips.expect_get().returning(move |_| {
        let seen = seen.lock().expect("world");
        if seen.clip_lookup_fails {
            return Err(offline());
        }
        Ok(seen.clip_row.clone())
    });

    let mut blobs = MockMediaRepo::new();

    let seen = Arc::clone(world);
    blobs.expect_blob_of().returning(move |referrer| {
        let seen = seen.lock().expect("world");
        Ok(match referrer.kind {
            MediaReferrerKind::SoundboardClip => seen.source_blob.clone(),
            MediaReferrerKind::Overlay => seen.slots.get(&referrer.slot).cloned(),
            MediaReferrerKind::Library => MediaBlobId::from_stored(referrer.id.as_str()).ok(),
        })
    });

    let seen = Arc::clone(world);
    blobs.expect_get().returning(move |_| {
        let seen = seen.lock().expect("world");
        if seen.blob_lookup_fails {
            return Err(offline());
        }
        Ok(seen.blob.clone())
    });

    let seen = Arc::clone(world);
    blobs.expect_read().returning(move |id| {
        seen.lock()
            .expect("world")
            .bytes
            .clone()
            .ok_or_else(|| StorageError::NotFound {
                key: id.as_str().to_owned(),
            })
    });

    let seen = Arc::clone(world);
    blobs.expect_retain().returning(move |referrer, id| {
        let mut seen = seen.lock().expect("world");
        seen.retained.push((referrer.slot.clone(), id.clone()));
        seen.slots.insert(referrer.slot.clone(), id.clone());
        Ok(())
    });

    let seen = Arc::clone(world);
    blobs.expect_release().returning(move |referrer| {
        let mut seen = seen.lock().expect("world");
        seen.released.push(referrer.slot.clone());
        Ok(seen.slots.remove(&referrer.slot).is_some())
    });

    let seen = Arc::clone(world);
    blobs.expect_release_all().returning(move |kind, id| {
        let mut seen = seen.lock().expect("world");
        seen.released_all.push((kind, id.to_owned()));
        let held = seen.slots.len() as u64;
        seen.slots.clear();
        Ok(held)
    });

    OverlayMediaLibrary::new(
        Arc::new(blobs) as Arc<dyn MediaRepo>,
        Arc::new(clips) as Arc<dyn SoundboardClipsRepo>,
    )
}

struct Harness {
    _home: TempDir,
    root: PathBuf,
    world: World,
    service: OverlayServiceHandle,
}

impl Harness {
    fn document(&self) -> serde_json::Value {
        let path = self
            .root
            .canonicalize()
            .expect("the root exists")
            .join(OVERLAY)
            .join(CONFIG_FILE);
        serde_json::from_str(&std::fs::read_to_string(path).expect("the document is on disk"))
            .expect("the document is json")
    }

    fn sound(&self) -> String {
        self.document()["config"][SOUND]
            .as_str()
            .expect("the page always carries a sound value")
            .to_owned()
    }

    fn icon(&self) -> serde_json::Value {
        self.document()["config"][ICON].clone()
    }

    fn icon_file(&self) -> String {
        self.icon()[ICON_FILE_FIELD]
            .as_str()
            .expect("the page always carries an icon file name")
            .to_owned()
    }

    fn world(&self) -> std::sync::MutexGuard<'_, MediaWorld> {
        self.world.lock().expect("world")
    }
}

fn default_glyph_file() -> String {
    let stored: OverlayConfig = [(ICON.to_owned(), Variant::String(DEFAULT_ICON.to_owned()))]
        .into_iter()
        .collect();

    glyph_media(&stored)
        .resolved
        .first()
        .expect("the icon an untouched alert draws resolves without a library")
        .file_name()
        .to_owned()
}

fn definition(config: OverlayConfig) -> OverlayDefinition {
    support::overlay_definition(OVERLAY, ALERT_KIND, config)
}

fn sound_config(value: &str) -> OverlayConfig {
    [(SOUND.to_owned(), Variant::String(value.to_owned()))]
        .into_iter()
        .collect()
}

fn icon_config(value: &str) -> OverlayConfig {
    [
        (SOUND.to_owned(), Variant::String(String::new())),
        (ICON.to_owned(), Variant::String(value.to_owned())),
    ]
    .into_iter()
    .collect()
}

struct NoPages;

#[async_trait]
impl OverlayFrameSink for NoPages {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

struct NeutralSamples;

#[async_trait]
impl OverlaySampleSource for NeutralSamples {
    async fn sample(&self, _: &OverlayId) -> SampleContext {
        SampleContext::neutral()
    }
}

fn harness(config: OverlayConfig, library_world: Option<MediaWorld>) -> Harness {
    let home = TempDir::new().expect("tempdir");
    let root = home.path().join("overlays");
    let stored = definition(config);

    let mut repo = MockOverlayRepo::new();
    let listed = vec![stored.clone()];
    repo.expect_list().returning(move || Ok(listed.clone()));
    let one = stored;
    repo.expect_get()
        .returning(move |id| Ok((&one.id == id).then(|| one.clone())));
    repo.expect_save().returning(|_| Ok(()));

    let settings = MemorySettings::new();
    settings
        .seed(
            &core_settings::SERVER_OVERLAY_ROOT,
            &Some(root.to_string_lossy().into_owned()),
        )
        .expect("overlay root setting");

    let wire_library = library_world.is_some();
    let world: World = Arc::new(Mutex::new(library_world.unwrap_or_default()));

    let service = OverlayServiceHandle::new(OverlayServiceParts {
        default_root: std::path::PathBuf::new(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: forge_net::TaskOwner::new(),
        repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
        settings: Arc::new(settings) as Arc<dyn SettingsRepo>,
        kinds: support::builtin_kinds(),
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        frames: Arc::new(NoPages),
        media: wire_library.then(|| media_library(&world)),
        speaker: None,
        latest: None,
    });

    Harness {
        _home: home,
        root,
        world,
        service,
    }
}

async fn pass(harness: &Harness) -> MaterializeReport {
    harness
        .service
        .materialize(&OverlayId::new(OVERLAY), &NeutralSamples)
        .await
        .expect("the pass completes")
}

fn blob_id(raw: &str) -> MediaBlobId {
    MediaBlobId::from_stored(raw).expect("fixture blob id is well formed")
}

fn clip_sound() -> OverlayConfig {
    sound_config(&format!("clip:{CLIP_ULID}"))
}

fn holding(slot: &str, held: &str) -> MediaWorld {
    let mut world = MediaWorld::resolvable();
    world.slots.insert(slot.to_owned(), blob_id(held));
    world
}

mod sound_reference {
    use super::*;

    fn sound_issue(issue: fn(String, String) -> MediaIssue) -> MediaIssue {
        issue(SOUND.to_owned(), CLIP_ULID.to_owned())
    }

    #[rstest]
    #[case::forgotten_clip(
        MediaWorld::default(),
        sound_issue(|key, clip| MediaIssue::UnknownClip { key, clip })
    )]
    #[case::clip_outside_library(
        MediaWorld { clip_row: Some(clip_row()), ..MediaWorld::default() },
        sound_issue(|key, clip| MediaIssue::ClipOutsideLibrary { key, clip })
    )]
    #[case::blob_row_gone(
        MediaWorld { blob: None, ..MediaWorld::resolvable() },
        sound_issue(|key, clip| MediaIssue::ClipBytesMissing { key, clip })
    )]
    #[case::blob_file_gone(
        MediaWorld { bytes: None, ..MediaWorld::resolvable() },
        sound_issue(|key, clip| MediaIssue::ClipBytesMissing { key, clip })
    )]
    #[case::picture_under_sound_key(
        MediaWorld { blob: Some(blob(MediaFormat::Png)), ..MediaWorld::resolvable() },
        MediaIssue::ClipKindMismatch {
            key: SOUND.to_owned(),
            clip: CLIP_ULID.to_owned(),
            format: MediaFormat::Png.to_string(),
        }
    )]
    #[case::store_unavailable(
        MediaWorld { clip_lookup_fails: true, ..MediaWorld::resolvable() },
        MediaIssue::LookupFailed {
            key: SOUND.to_owned(),
            reference: CLIP_ULID.to_owned(),
            reason: offline().to_string(),
        }
    )]
    #[tokio::test]
    async fn unresolved_reference_leaves_page_silent_naming_reason(
        #[case] world: MediaWorld,
        #[case] expected: MediaIssue,
    ) {
        let harness = harness(clip_sound(), Some(world));

        let report = pass(&harness).await;

        assert_eq!(
            (report.media_issues, harness.sound(), report.media_written),
            (vec![expected], String::new(), vec![default_glyph_file()])
        );
    }

    #[tokio::test]
    async fn malformed_clip_id_is_reported_as_unknown_clip() {
        let harness = harness(sound_config("clip:not-a-ulid"), Some(MediaWorld::default()));

        let report = pass(&harness).await;

        assert_eq!(
            report.media_issues,
            vec![MediaIssue::UnknownClip {
                key: SOUND.to_owned(),
                clip: "not-a-ulid".to_owned(),
            }]
        );
    }

    #[tokio::test]
    async fn resolved_clip_reaches_page_as_generated_file() {
        let harness = harness(clip_sound(), Some(MediaWorld::resolvable()));

        let report = pass(&harness).await;

        let file = format!("{BLOB_ID}.{}", MediaFormat::Wav.as_str());
        assert!(report.media_issues.is_empty());
        assert_eq!(
            report.media_written,
            vec![default_glyph_file(), file.clone()]
        );
        assert_eq!(
            harness.sound(),
            format!("{GENERATED_MEDIA_DIRECTORY}/{file}")
        );
        assert_eq!(
            std::fs::read(report.directory.join(GENERATED_MEDIA_DIRECTORY).join(&file))
                .expect("the generated file is on disk"),
            CLIP_BYTES
        );
    }

    #[tokio::test]
    async fn resolved_clip_holds_blob_for_its_slot() {
        let harness = harness(clip_sound(), Some(MediaWorld::resolvable()));

        pass(&harness).await;

        let world = harness.world();
        assert_eq!(
            (world.retained.clone(), world.released.clone()),
            (vec![(SOUND.to_owned(), blob_id(BLOB_ID))], Vec::new())
        );
    }

    #[tokio::test]
    async fn slot_holding_same_blob_is_left_alone() {
        let harness = harness(clip_sound(), Some(holding(SOUND, BLOB_ID)));

        pass(&harness).await;

        let world = harness.world();
        assert!(
            world.retained.is_empty() && world.released.is_empty(),
            "an unchanged slot was rewritten"
        );
    }

    #[tokio::test]
    async fn slot_no_longer_naming_clip_is_released() {
        let harness = harness(
            sound_config("fanfare.mp3"),
            Some(holding(SOUND, OTHER_BLOB_ID)),
        );

        pass(&harness).await;

        let world = harness.world();
        assert_eq!(
            (world.released.clone(), world.retained.is_empty()),
            (vec![SOUND.to_owned()], true)
        );
    }

    #[tokio::test]
    async fn transient_lookup_failure_keeps_slot() {
        let mut world = holding(SOUND, BLOB_ID);
        world.clip_lookup_fails = true;
        let harness = harness(clip_sound(), Some(world));

        pass(&harness).await;

        let world = harness.world();
        assert!(
            world.released.is_empty() && world.retained.is_empty(),
            "an unreadable store dropped a reference the record still names"
        );
    }

    #[tokio::test]
    async fn service_without_library_reports_reference() {
        let harness = harness(clip_sound(), None);

        let report = pass(&harness).await;

        assert!(
            matches!(
                report.media_issues.as_slice(),
                [MediaIssue::LookupFailed { key, reference, .. }]
                    if key == SOUND && reference == CLIP_ULID
            ) && harness.sound().is_empty(),
            "{:?}",
            report.media_issues
        );
    }
}

mod icon {
    use super::*;

    #[tokio::test]
    async fn curated_glyph_reaches_page_without_library() {
        let harness = harness(icon_config(DEFAULT_ICON), None);

        let report = pass(&harness).await;

        let glyph = default_glyph_file();
        assert!(report.media_issues.is_empty(), "{:?}", report.media_issues);
        assert_eq!(report.media_written, vec![glyph.clone()]);
        assert_eq!(
            harness.icon()[ICON_FILE_FIELD].as_str(),
            Some(format!("{GENERATED_MEDIA_DIRECTORY}/{glyph}").as_str()),
            "a glyph needs no library and still did not reach the page"
        );
    }

    #[rstest]
    #[case::unshipped_glyph("no-such-glyph".to_owned())]
    #[case::clip_reference(clip_reference(CLIP_ULID))]
    #[tokio::test]
    async fn unknown_glyph_leaves_page_iconless(#[case] stored: String) {
        let harness = harness(icon_config(&stored), Some(MediaWorld::resolvable()));

        let report = pass(&harness).await;

        assert_eq!(
            (
                report.media_issues,
                harness.icon_file(),
                report.media_written
            ),
            (
                vec![MediaIssue::UnknownGlyph {
                    key: ICON.to_owned(),
                    glyph: stored.clone(),
                }],
                String::new(),
                Vec::new()
            )
        );
    }

    #[tokio::test]
    async fn non_picture_blob_leaves_page_iconless() {
        let harness = harness(
            icon_config(&image_reference(BLOB_ID)),
            Some(MediaWorld::resolvable()),
        );

        let report = pass(&harness).await;

        assert_eq!(
            (report.media_issues, harness.icon_file()),
            (
                vec![MediaIssue::ImageKindMismatch {
                    key: ICON.to_owned(),
                    image: BLOB_ID.to_owned(),
                    format: MediaFormat::Wav.to_string(),
                }],
                String::new()
            )
        );
    }

    #[rstest]
    #[case::path_traversal("../../etc/passwd".to_owned())]
    #[case::uppercase(BLOB_ID.to_uppercase())]
    #[case::truncated(BLOB_ID[..BLOB_ID.len() - 1].to_owned())]
    #[case::missing_prefix(BLOB_ID.trim_start_matches("sha256-").to_owned())]
    #[tokio::test]
    async fn malformed_image_reference_is_refused_without_lookup(#[case] malformed: String) {
        let harness = harness(
            icon_config(&image_reference(&malformed)),
            Some(MediaWorld {
                blob_lookup_fails: true,
                ..MediaWorld::resolvable()
            }),
        );

        let report = pass(&harness).await;

        assert_eq!(
            (
                report.media_issues,
                harness.icon_file(),
                report.media_written
            ),
            (
                vec![MediaIssue::UnknownImage {
                    key: ICON.to_owned(),
                    image: malformed.clone(),
                }],
                String::new(),
                Vec::new()
            )
        );
    }

    #[tokio::test]
    async fn imported_picture_is_drawn_holding_its_slot() {
        let imported = harness(
            icon_config(&image_reference(BLOB_ID)),
            Some(MediaWorld {
                blob: Some(blob(MediaFormat::Png)),
                ..MediaWorld::resolvable()
            }),
        );

        let report = pass(&imported).await;

        let file = format!("{BLOB_ID}.{}", MediaFormat::Png.as_str());
        assert!(report.media_issues.is_empty(), "{:?}", report.media_issues);
        assert_eq!(
            imported.icon()[ICON_FILE_FIELD].as_str(),
            Some(format!("{GENERATED_MEDIA_DIRECTORY}/{file}").as_str())
        );
        assert_eq!(
            imported.world().retained,
            vec![(ICON.to_owned(), blob_id(BLOB_ID))],
            "an imported icon did not hold the blob it draws"
        );
    }

    #[tokio::test]
    async fn switching_to_glyph_releases_imported_slot() {
        let switched = harness(icon_config(DEFAULT_ICON), Some(holding(ICON, BLOB_ID)));

        pass(&switched).await;

        assert_eq!(
            switched.world().released,
            vec![ICON.to_owned()],
            "switching to a curated glyph left the imported image held forever"
        );
    }
}

mod alert_image {
    use super::*;

    fn image_config() -> OverlayConfig {
        OverlayConfig::from([(IMAGE.to_owned(), Variant::String(image_reference(BLOB_ID)))])
    }

    #[tokio::test]
    async fn picture_reaches_page_holding_its_own_slot() {
        let harness = harness(
            image_config(),
            Some(MediaWorld {
                blob: Some(blob(MediaFormat::Gif)),
                ..MediaWorld::resolvable()
            }),
        );

        let report = pass(&harness).await;

        assert!(report.media_issues.is_empty(), "{:?}", report.media_issues);
        let file = format!("{BLOB_ID}.{}", MediaFormat::Gif.as_str());
        assert!(report.media_written.contains(&file));
        assert_eq!(
            harness.world().retained,
            vec![(IMAGE.to_owned(), blob_id(BLOB_ID))],
        );
    }

    #[tokio::test]
    async fn non_picture_blob_is_reported_on_its_slot() {
        let harness = harness(image_config(), Some(MediaWorld::resolvable()));

        let report = pass(&harness).await;

        assert_eq!(
            report.media_issues,
            vec![MediaIssue::ImageKindMismatch {
                key: IMAGE.to_owned(),
                image: BLOB_ID.to_owned(),
                format: MediaFormat::Wav.to_string(),
            }]
        );
    }
}

mod release_media {
    use super::*;

    #[tokio::test]
    async fn drops_every_slot_overlay_held() {
        let harness = harness(clip_sound(), Some(holding(SOUND, BLOB_ID)));

        let dropped = harness
            .service
            .release_media(&OverlayId::new(OVERLAY))
            .await
            .expect("releasing a record's media is not an error");

        assert_eq!(
            (dropped, harness.world().released_all.clone()),
            (1, vec![(MediaReferrerKind::Overlay, OVERLAY.to_owned())])
        );
    }

    #[tokio::test]
    async fn is_no_op_without_library() {
        let harness = harness(sound_config(""), None);

        let dropped = harness
            .service
            .release_media(&OverlayId::new(OVERLAY))
            .await
            .expect("an unwired service must not fail the delete flow");

        assert_eq!(dropped, 0);
    }
}
