#![expect(clippy::expect_used, reason = "test fixtures")]
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use forge_storage::MediaRefusal;
use forge_storage::{
    DataProvider, MediaBlobId, MediaFormat, MediaKind, MediaReferrer, MediaReferrerKind, MediaRepo,
    StorageError,
};
use forge_storage_sqlite::{OpenConfig, SqliteBackend, SqliteMediaRepo, SqlitePools};
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;

use crate::common;
use common::TEST_KEY;

const TINY_GIF: &[u8] = b"GIF89a";
const TINY_GIF_ID: &str = "sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8";
const TINY_GIF_FILE: &str =
    "sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8.gif";
const TINY_GIF_BYTES: u64 = 6;

const OTHER_GIF: &[u8] = b"GIF87a";
const OTHER_GIF_BYTES: u64 = 6;

const TINY_WAV: &[u8] = b"RIFF\x04\x00\x00\x00WAVE";
const TINY_WAV_ID: &str = "sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8";

const PNG_HEADER: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0d";
const RANDOM: &[u8] = b"\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09";

const IMAGE_CAP_BYTES: usize = 10 * 1024 * 1024;
const MEDIA_SUBDIR: &str = "media";
const CLIP_ID: &str = "clip-alpha";
const OTHER_CLIP_ID: &str = "clip-beta";
const SOURCE_SLOT: &str = "source";
const ICON_SLOT: &str = "icon";
const OVERLAY_ID: &str = "alert-box";

const STALE_INCOMING_AGE: Duration = Duration::from_hours(1);
const ONE_MINUTE: Duration = Duration::from_mins(1);
const STARTUP_SWEEP_DEADLINE: Duration = Duration::from_secs(30);
const STARTUP_SWEEP_POLL: Duration = Duration::from_millis(10);
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

const TRAVERSAL_ID: &str = "../../escape";
const UPPERCASE_ID: &str =
    "SHA256-610F5AE4D76E332636A17BD357FD6CE99029316A99D320280D4D77A746BF29E8";
const SHORT_ID: &str = "sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e";

struct Fixture {
    backend: SqliteBackend,
    root: PathBuf,
    dir: TempDir,
}

impl Fixture {
    fn media(&self) -> Arc<dyn MediaRepo> {
        self.backend.media_repo()
    }

    fn root_entries(&self) -> Vec<String> {
        entries(&self.root)
    }
}

fn entries(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into()
        })
        .collect();
    names.sort();
    names
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join(MEDIA_SUBDIR);
    let backend = SqliteBackend::open(OpenConfig::fixed_key(
        "sqlite::memory:",
        TEST_KEY,
        root.clone(),
    ))
    .await
    .expect("open backend against an isolated media root");
    Fixture { backend, root, dir }
}

fn clip_source() -> MediaReferrer {
    MediaReferrer::new(MediaReferrerKind::SoundboardClip, CLIP_ID, SOURCE_SLOT)
}

fn clip_icon() -> MediaReferrer {
    MediaReferrer::new(MediaReferrerKind::SoundboardClip, CLIP_ID, ICON_SLOT)
}

fn other_clip_source() -> MediaReferrer {
    MediaReferrer::new(
        MediaReferrerKind::SoundboardClip,
        OTHER_CLIP_ID,
        SOURCE_SLOT,
    )
}

fn overlay_icon() -> MediaReferrer {
    MediaReferrer::new(MediaReferrerKind::Overlay, OVERLAY_ID, ICON_SLOT)
}

async fn stored(fx: &Fixture, label: &str, bytes: &[u8]) -> MediaBlobId {
    fx.media()
        .store(label, bytes.to_vec())
        .await
        .expect("store")
        .id
}

async fn retain(fx: &Fixture, referrer: &MediaReferrer, blob: &MediaBlobId) {
    fx.media().retain(referrer, blob).await.expect("retain");
}

async fn clip_sources_held(fx: &Fixture) -> HashMap<String, MediaBlobId> {
    fx.media()
        .blobs_by_referrer_id(MediaReferrerKind::SoundboardClip, SOURCE_SLOT)
        .await
        .expect("bulk read")
}

fn too_large_refusal(error: StorageError) -> Option<(u64, u64, MediaKind)> {
    match error {
        StorageError::MediaRefused(MediaRefusal::TooLarge {
            size, limit, kind, ..
        }) => Some((size, limit, kind)),
        _ => None,
    }
}

async fn direct_repo(root: &Path) -> (SqliteMediaRepo, common::Sandboxed<SqlitePools>) {
    let pools = common::migrated_pools().await;
    (SqliteMediaRepo::new(pools.clone(), root.to_owned()), pools)
}

#[cfg(windows)]
fn open_for_timestamps(path: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .expect("open for timestamps")
}

#[cfg(not(windows))]
fn open_for_timestamps(path: &Path) -> File {
    File::open(path).expect("open for timestamps")
}

fn age(path: &Path, by: Duration) {
    let modified = SystemTime::now()
        .checked_sub(by)
        .expect("the clock reaches back far enough");
    open_for_timestamps(path)
        .set_modified(modified)
        .expect("set mtime");
}

fn staged_file(root: &Path, name: &str, aged_by: Duration) {
    let path = root.join(name);
    std::fs::write(&path, TINY_GIF).expect("write staged file");
    age(&path, aged_by);
}

fn wav_file_of(digit: char) -> String {
    format!("sha256-{}.wav", digit.to_string().repeat(64))
}

fn bare_blob_name() -> String {
    wav_file_of('a').replace(".wav", "")
}

async fn insert_blob_row(pool: &SqlitePool, id: &str) {
    sqlx::query(
        "INSERT INTO media_blobs (id, format, byte_size, label, imported_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(MediaFormat::Gif.as_str())
    .bind(TINY_GIF_BYTES as i64)
    .bind("tampered.gif")
    .bind(0_i64)
    .execute(pool)
    .await
    .expect("insert blob row");
}

mod store {
    use super::*;

    #[rstest]
    #[case::gif(TINY_GIF, TINY_GIF_ID)]
    #[case::wav(TINY_WAV, TINY_WAV_ID)]
    #[tokio::test]
    async fn names_blob_by_content_sha256(#[case] bytes: &[u8], #[case] expected: &str) {
        let fx = fixture().await;

        let blob = stored(&fx, "fixture", bytes).await;

        assert_eq!(blob.as_str(), expected);
    }

    #[tokio::test]
    async fn sanitizes_traversal_label() {
        let fx = fixture().await;

        let blob = fx
            .media()
            .store("../../../escape.gif", TINY_GIF.to_vec())
            .await
            .expect("store a hostile label");

        assert_eq!(blob.label, "escape.gif");
    }

    #[tokio::test]
    async fn writes_only_content_named_file_for_traversal_label() {
        let fx = fixture().await;

        stored(&fx, "../../../escape.gif", TINY_GIF).await;

        assert_eq!(
            (entries(fx.dir.path()), fx.root_entries()),
            (
                vec![MEDIA_SUBDIR.to_owned()],
                vec![TINY_GIF_FILE.to_owned()]
            )
        );
    }

    #[tokio::test]
    async fn deduplicates_identical_content() {
        let fx = fixture().await;
        let first = stored(&fx, "first.gif", TINY_GIF).await;

        let second = stored(&fx, "second.gif", TINY_GIF).await;

        assert_eq!(
            (
                second,
                fx.media().list().await.expect("list").len(),
                fx.root_entries()
            ),
            (first, 1, vec![TINY_GIF_FILE.to_owned()])
        );
    }

    #[tokio::test]
    async fn keeps_first_label_for_identical_content() {
        let fx = fixture().await;
        stored(&fx, "first.gif", TINY_GIF).await;

        let second = fx
            .media()
            .store("second.gif", TINY_GIF.to_vec())
            .await
            .expect("second store");

        assert_eq!(second.label, "first.gif");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_stores_converge_on_one_blob() {
        const RACERS: usize = 8;
        let fx = fixture().await;

        let mut racing = tokio::task::JoinSet::new();
        for index in 0..RACERS {
            let media = fx.media();
            racing.spawn(async move {
                media
                    .store(&format!("racer-{index}.gif"), TINY_GIF.to_vec())
                    .await
            });
        }
        while let Some(joined) = racing.join_next().await {
            let blob = joined.expect("racer task").expect("racing store");
            assert_eq!(blob.id.as_str(), TINY_GIF_ID);
        }

        assert_eq!(
            (
                fx.media().list().await.expect("list").len(),
                fx.root_entries()
            ),
            (1, vec![TINY_GIF_FILE.to_owned()])
        );
    }

    #[tokio::test]
    async fn refused_store_leaves_no_row_or_file() {
        let fx = fixture().await;

        let error = fx
            .media()
            .store("logo.mp3", PNG_HEADER.to_vec())
            .await
            .unwrap_err();

        assert!(
            matches!(error, StorageError::MediaRefused(_)),
            "png bytes named .mp3 were not refused: {error:?}"
        );
        assert_eq!(
            (
                fx.media().list().await.expect("list").len(),
                fx.root_entries()
            ),
            (0, Vec::<String>::new())
        );
    }
}

mod import_file {
    use super::*;

    #[tokio::test]
    async fn labels_blob_with_file_name() {
        let fx = fixture().await;
        let source = fx.dir.path().join("fanfare.gif");
        std::fs::write(&source, TINY_GIF).expect("write source");

        let blob = fx.media().import_file(&source).await.expect("import");

        assert_eq!(blob.label, "fanfare.gif");
    }

    #[tokio::test]
    async fn refuses_unsupported_content_naming_file() {
        let fx = fixture().await;
        let source = fx.dir.path().join("notes.txt");
        std::fs::write(&source, RANDOM).expect("write source");

        let error = fx.media().import_file(&source).await.unwrap_err();

        let StorageError::MediaRefused(MediaRefusal::Unsupported { label }) = error else {
            panic!("random bytes were not refused as unsupported: {error:?}");
        };
        assert_eq!(label, "notes.txt");
    }

    #[tokio::test]
    async fn refuses_source_one_byte_over_kind_cap() {
        let fx = fixture().await;
        let source = fx.dir.path().join("huge.gif");
        let mut bytes = vec![0u8; IMAGE_CAP_BYTES + 1];
        bytes[..TINY_GIF.len()].copy_from_slice(TINY_GIF);
        std::fs::write(&source, &bytes).expect("write source");

        let error = fx.media().import_file(&source).await.unwrap_err();

        assert_eq!(
            too_large_refusal(error),
            Some((
                (IMAGE_CAP_BYTES + 1) as u64,
                IMAGE_CAP_BYTES as u64,
                MediaKind::Image
            ))
        );
    }

    #[cfg(unix)]
    fn make_fifo(path: &Path) {
        let raw = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()))
            .expect("a temp path has no interior nul");
        #[expect(
            unsafe_code,
            reason = "mkfifo has no safe wrapper on every unix target"
        )]
        // SAFETY: `raw` is a nul-terminated string that outlives the call, and mkfifo keeps no pointer to it.
        let created = unsafe { libc::mkfifo(raw.as_ptr(), 0o600) };
        assert_eq!(
            created,
            0,
            "mkfifo refused {path:?}: {}",
            std::io::Error::last_os_error()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stops_reading_endless_source_at_kind_cap() {
        const OVERSHOOT: usize = 64 * 1024;
        const IMPORT_HANG_GUARD: Duration = Duration::from_secs(120);

        let fx = fixture().await;
        let source = fx.dir.path().join("stream.gif");
        make_fifo(&source);

        let feed = source.clone();
        let writer = std::thread::spawn(move || {
            let mut bytes = vec![0u8; IMAGE_CAP_BYTES + OVERSHOOT];
            bytes[..TINY_GIF.len()].copy_from_slice(TINY_GIF);
            let mut pipe = std::fs::OpenOptions::new()
                .write(true)
                .open(&feed)
                .expect("open the fifo for writing");
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the outcome is not under test"
            )]
            let _ = std::io::Write::write_all(&mut pipe, &bytes);
        });

        let error = tokio::time::timeout(IMPORT_HANG_GUARD, fx.media().import_file(&source))
            .await
            .expect("the import must not stall on a source that never ends")
            .unwrap_err();
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the outcome is not under test"
        )]
        let _ = writer.join();

        assert_eq!(
            too_large_refusal(error),
            Some((
                (IMAGE_CAP_BYTES + 1) as u64,
                IMAGE_CAP_BYTES as u64,
                MediaKind::Image
            ))
        );
    }

    #[tokio::test]
    async fn returns_io_error_when_source_missing() {
        let fx = fixture().await;
        let missing = fx.dir.path().join("never-written.gif");

        let error = fx.media().import_file(&missing).await.unwrap_err();

        assert!(
            matches!(error, StorageError::Io(_)),
            "a vanished source did not surface as an io failure: {error:?}"
        );
    }
}

mod resolve {
    use super::*;

    #[tokio::test]
    async fn returns_not_found_when_file_vanished() {
        let fx = fixture().await;
        let blob = stored(&fx, "fanfare.gif", TINY_GIF).await;
        std::fs::remove_file(fx.root.join(TINY_GIF_FILE)).expect("remove the managed file");

        let error = fx.media().resolve(&blob).await.unwrap_err();

        let StorageError::NotFound { key } = error else {
            panic!("a vanished managed file did not surface as not-found: {error:?}");
        };
        assert_eq!(key, TINY_GIF_ID);
    }

    #[tokio::test]
    async fn returns_content_named_path_under_root() {
        let fx = fixture().await;
        let blob = stored(&fx, "fanfare.gif", TINY_GIF).await;

        let path = fx.media().resolve(&blob).await.expect("resolve");

        assert_eq!(path, fx.root.join(TINY_GIF_FILE));
    }
}

mod delete {
    use super::*;

    #[tokio::test]
    async fn refuses_while_blob_referenced() {
        let fx = fixture().await;
        let blob = stored(&fx, "fanfare.gif", TINY_GIF).await;
        retain(&fx, &clip_source(), &blob).await;

        let error = fx.media().delete(&blob).await.unwrap_err();

        assert!(
            matches!(error, StorageError::MediaReferenced { referrer_count: 1 }),
            "a referenced blob was not protected: {error:?}"
        );
        assert_eq!(fx.root_entries(), vec![TINY_GIF_FILE.to_owned()]);
    }
}

mod retain {
    use super::*;

    #[tokio::test]
    async fn returns_not_found_when_blob_unknown() {
        let fx = fixture().await;
        let unknown =
            MediaBlobId::from_stored(TINY_GIF_ID).expect("fixture blob id is well formed");

        let error = fx
            .media()
            .retain(&clip_source(), &unknown)
            .await
            .unwrap_err();

        let StorageError::NotFound { key } = error else {
            panic!("retaining an unknown blob was not refused: {error:?}");
        };
        assert_eq!(key, TINY_GIF_ID);
    }

    #[tokio::test]
    async fn replaces_slot_blob() {
        let fx = fixture().await;
        let first = stored(&fx, "first.gif", TINY_GIF).await;
        let second = stored(&fx, "second.gif", OTHER_GIF).await;
        retain(&fx, &clip_source(), &first).await;

        retain(&fx, &clip_source(), &second).await;

        assert_eq!(
            fx.media().blob_of(&clip_source()).await.expect("blob_of"),
            Some(second)
        );
    }
}

mod blobs_by_referrer_id {
    use super::*;

    #[tokio::test]
    async fn maps_each_holding_row_to_its_blob() {
        let fx = fixture().await;
        let gif = stored(&fx, "one.gif", TINY_GIF).await;
        let wav = stored(&fx, "two.wav", TINY_WAV).await;
        retain(&fx, &clip_source(), &gif).await;
        retain(&fx, &other_clip_source(), &wav).await;

        let held = clip_sources_held(&fx).await;

        assert_eq!(
            held,
            HashMap::from([(CLIP_ID.to_owned(), gif), (OTHER_CLIP_ID.to_owned(), wav)])
        );
    }

    #[rstest]
    #[case::other_slot(MediaReferrer::new(
        MediaReferrerKind::SoundboardClip,
        OTHER_CLIP_ID,
        ICON_SLOT
    ))]
    #[case::other_referrer_kind(MediaReferrer::new(
        MediaReferrerKind::Overlay,
        OVERLAY_ID,
        SOURCE_SLOT
    ))]
    #[tokio::test]
    async fn excludes_unrelated_referrer(#[case] unrelated: MediaReferrer) {
        let fx = fixture().await;
        let blob = stored(&fx, "shared.gif", TINY_GIF).await;
        retain(&fx, &clip_source(), &blob).await;
        retain(&fx, &unrelated, &blob).await;

        let held = clip_sources_held(&fx).await;

        assert_eq!(held.into_keys().collect::<Vec<_>>(), vec![CLIP_ID]);
    }

    #[tokio::test]
    async fn follows_replaced_slot() {
        let fx = fixture().await;
        let gif = stored(&fx, "one.gif", TINY_GIF).await;
        let wav = stored(&fx, "two.wav", TINY_WAV).await;
        retain(&fx, &clip_source(), &gif).await;
        retain(&fx, &clip_source(), &wav).await;

        let held = clip_sources_held(&fx).await;

        assert_eq!(held, HashMap::from([(CLIP_ID.to_owned(), wav)]));
    }

    #[tokio::test]
    async fn omits_released_slot() {
        let fx = fixture().await;
        let gif = stored(&fx, "one.gif", TINY_GIF).await;
        retain(&fx, &clip_source(), &gif).await;
        retain(&fx, &other_clip_source(), &gif).await;
        fx.media()
            .release(&other_clip_source())
            .await
            .expect("release");

        let held = clip_sources_held(&fx).await;

        assert_eq!(held, HashMap::from([(CLIP_ID.to_owned(), gif)]));
    }

    #[tokio::test]
    async fn returns_empty_when_unheld() {
        let fx = fixture().await;

        assert!(clip_sources_held(&fx).await.is_empty());
    }
}

mod release_all {
    use super::*;

    async fn three_slots_held(fx: &Fixture) -> MediaBlobId {
        let blob = stored(fx, "shared.gif", TINY_GIF).await;
        for referrer in [clip_source(), clip_icon(), other_clip_source()] {
            retain(fx, &referrer, &blob).await;
        }
        blob
    }

    async fn release_clip(fx: &Fixture) -> u64 {
        fx.media()
            .release_all(MediaReferrerKind::SoundboardClip, CLIP_ID)
            .await
            .expect("release_all")
    }

    #[tokio::test]
    async fn returns_released_slot_count() {
        let fx = fixture().await;
        three_slots_held(&fx).await;

        assert_eq!(release_clip(&fx).await, 2);
    }

    #[tokio::test]
    async fn drops_only_that_referrer_slots() {
        let fx = fixture().await;
        let blob = three_slots_held(&fx).await;

        release_clip(&fx).await;

        let mut held = Vec::new();
        for referrer in [clip_source(), clip_icon(), other_clip_source()] {
            held.push(fx.media().blob_of(&referrer).await.expect("blob_of"));
        }
        assert_eq!(held, vec![None, None, Some(blob)]);
    }
}

mod total_bytes {
    use super::*;

    #[tokio::test]
    async fn returns_zero_when_empty() {
        let fx = fixture().await;

        assert_eq!(fx.media().total_bytes().await.expect("empty total"), 0);
    }

    #[tokio::test]
    async fn counts_distinct_blobs_once() {
        let fx = fixture().await;
        for bytes in [TINY_GIF, OTHER_GIF, TINY_GIF] {
            stored(&fx, "fixture.gif", bytes).await;
        }

        assert_eq!(
            fx.media().total_bytes().await.expect("total"),
            TINY_GIF_BYTES + OTHER_GIF_BYTES
        );
    }
}

mod read {
    use super::*;

    #[tokio::test]
    async fn returns_stored_bytes() {
        let fx = fixture().await;
        let blob = stored(&fx, "fanfare.gif", TINY_GIF).await;

        assert_eq!(fx.media().read(&blob).await.expect("read"), TINY_GIF);
    }
}

mod sweep {
    use super::*;

    #[derive(Debug, Clone, Copy)]
    enum Sweep {
        StaleIncoming,
        UnindexedBlobs,
    }

    #[rstest]
    #[case::stale_incoming(Sweep::StaleIncoming)]
    #[case::unindexed_blobs(Sweep::UnindexedBlobs)]
    #[tokio::test]
    async fn returns_zero_when_root_missing(#[case] sweep: Sweep) {
        let dir = tempfile::tempdir().expect("temp dir");
        let (repo, _pools) = direct_repo(&dir.path().join(MEDIA_SUBDIR)).await;

        let removed = match sweep {
            Sweep::StaleIncoming => repo.sweep_stale_incoming().await,
            Sweep::UnindexedBlobs => repo.sweep_unindexed_blobs().await,
        }
        .expect("sweep");

        assert_eq!(removed, 0);
    }

    mod stale_incoming {
        use super::*;

        #[derive(Debug, Clone, Copy)]
        enum Staged {
            File,
            Directory,
        }

        #[rstest]
        #[case::abandoned(".incoming-abandoned", Staged::File, STALE_INCOMING_AGE * 2, true)]
        #[case::on_threshold(".incoming-on-the-threshold", Staged::File, STALE_INCOMING_AGE, true)]
        #[case::still_writing(
            ".incoming-still-writing",
            Staged::File,
            STALE_INCOMING_AGE - ONE_MINUTE,
            false
        )]
        #[case::without_dot("incoming-without-the-dot", Staged::File, STALE_INCOMING_AGE * 2, false)]
        #[case::blob_file(TINY_GIF_FILE, Staged::File, STALE_INCOMING_AGE * 2, false)]
        #[case::directory(".incoming-directory", Staged::Directory, STALE_INCOMING_AGE * 2, false)]
        #[tokio::test]
        async fn removes_only_old_staging_files(
            #[case] name: &str,
            #[case] staged: Staged,
            #[case] aged_by: Duration,
            #[case] removed: bool,
        ) {
            let dir = tempfile::tempdir().expect("temp dir");
            let root = dir.path();
            let (repo, _pools) = direct_repo(root).await;
            match staged {
                Staged::File => staged_file(root, name, aged_by),
                Staged::Directory => {
                    std::fs::create_dir(root.join(name)).expect("create directory");
                    age(&root.join(name), aged_by);
                }
            }

            let swept = repo.sweep_stale_incoming().await.expect("sweep");

            let expected = if removed {
                (1, Vec::new())
            } else {
                (0, vec![name.to_owned()])
            };
            assert_eq!((swept, entries(root)), expected);
        }
    }

    mod unindexed_blobs {
        use super::*;

        #[tokio::test]
        async fn keeps_indexed_file() {
            let dir = tempfile::tempdir().expect("temp dir");
            let (repo, _pools) = direct_repo(dir.path()).await;
            repo.store("fixture", TINY_GIF.to_vec())
                .await
                .expect("store");
            age(&dir.path().join(TINY_GIF_FILE), STALE_INCOMING_AGE * 2);

            let removed = repo.sweep_unindexed_blobs().await.expect("sweep");

            assert_eq!(
                (removed, entries(dir.path())),
                (0, vec![TINY_GIF_FILE.to_owned()])
            );
        }

        #[tokio::test]
        async fn removes_file_whose_format_differs_from_row() {
            let dir = tempfile::tempdir().expect("temp dir");
            let (repo, _pools) = direct_repo(dir.path()).await;
            repo.store("fixture", TINY_GIF.to_vec())
                .await
                .expect("store");
            staged_file(
                dir.path(),
                &format!("{TINY_GIF_ID}.wav"),
                STALE_INCOMING_AGE * 2,
            );

            let removed = repo.sweep_unindexed_blobs().await.expect("sweep");

            assert_eq!(
                (removed, entries(dir.path())),
                (1, vec![TINY_GIF_FILE.to_owned()])
            );
        }

        #[rstest]
        #[case::over_hour(STALE_INCOMING_AGE + ONE_MINUTE, true)]
        #[case::under_hour(STALE_INCOMING_AGE - ONE_MINUTE, false)]
        #[tokio::test]
        async fn removes_unindexed_file_by_age(#[case] aged_by: Duration, #[case] removed: bool) {
            let dir = tempfile::tempdir().expect("temp dir");
            let (repo, _pools) = direct_repo(dir.path()).await;
            staged_file(dir.path(), &wav_file_of('a'), aged_by);

            let swept = repo.sweep_unindexed_blobs().await.expect("sweep");

            let expected = if removed {
                (1, Vec::new())
            } else {
                (0, vec![wav_file_of('a')])
            };
            assert_eq!((swept, entries(dir.path())), expected);
        }

        #[rstest]
        #[case::text_file("notes.txt".to_owned())]
        #[case::short_hash("sha256-abc.wav".to_owned())]
        #[case::unknown_extension(format!("{}.exe", bare_blob_name()))]
        #[case::other_algorithm(format!("sha1-{}.wav", "a".repeat(64)))]
        #[case::uppercase_hash(format!("sha256-{}.wav", "A".repeat(64)))]
        #[case::staging_name(format!(".incoming-{}.wav", bare_blob_name()))]
        #[case::bare_id(bare_blob_name())]
        #[tokio::test]
        async fn keeps_file_not_named_like_blob(#[case] name: String) {
            let dir = tempfile::tempdir().expect("temp dir");
            let (repo, _pools) = direct_repo(dir.path()).await;
            staged_file(dir.path(), &name, STALE_INCOMING_AGE * 2);

            let removed = repo.sweep_unindexed_blobs().await.expect("sweep");

            assert_eq!((removed, entries(dir.path())), (0, vec![name]));
        }

        #[tokio::test]
        async fn keeps_directory_named_like_blob() {
            let dir = tempfile::tempdir().expect("temp dir");
            let (repo, _pools) = direct_repo(dir.path()).await;
            std::fs::create_dir(dir.path().join(wav_file_of('a'))).expect("create directory");

            let removed = repo.sweep_unindexed_blobs().await.expect("sweep");

            assert_eq!((removed, entries(dir.path())), (0, vec![wav_file_of('a')]));
        }
    }
}

mod open {
    use super::*;

    #[rstest]
    #[case::unindexed_blob(wav_file_of('a'))]
    #[case::abandoned_staging(".incoming-abandoned".to_owned())]
    #[tokio::test]
    async fn sweeps_stale_file(#[case] name: String) {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join(MEDIA_SUBDIR);
        std::fs::create_dir(&root).expect("create media root");
        staged_file(&root, &name, STALE_INCOMING_AGE * 2);

        let _backend = SqliteBackend::open(OpenConfig::fixed_key(
            "sqlite::memory:",
            TEST_KEY,
            root.clone(),
        ))
        .await
        .expect("open backend");

        tokio::time::timeout(STARTUP_SWEEP_DEADLINE, async {
            while !entries(&root).is_empty() {
                tokio::time::sleep(STARTUP_SWEEP_POLL).await;
            }
        })
        .await
        .expect("the startup sweep never removed the stale file");
    }
}

mod list {
    use super::*;

    #[rstest]
    #[case::traversal(TRAVERSAL_ID)]
    #[case::uppercase(UPPERCASE_ID)]
    #[case::short(SHORT_ID)]
    #[tokio::test]
    async fn returns_parse_error_for_malformed_stored_id(#[case] malformed: &str) {
        let dir = tempfile::tempdir().expect("temp dir");
        let (repo, pools) = direct_repo(dir.path()).await;
        insert_blob_row(pools.writer(), malformed).await;

        let error = repo.list().await.unwrap_err();

        assert!(
            matches!(&error, StorageError::Parse(reason) if reason.contains(malformed)),
            "{malformed:?} was answered with {error:?}"
        );
    }
}

mod blob_of {
    use super::*;

    #[rstest]
    #[case::traversal(TRAVERSAL_ID)]
    #[case::uppercase(UPPERCASE_ID)]
    #[case::short(SHORT_ID)]
    #[tokio::test]
    async fn reports_malformed_stored_id(#[case] malformed: &str) {
        let dir = tempfile::tempdir().expect("temp dir");
        let (repo, pools) = direct_repo(dir.path()).await;
        insert_blob_row(pools.writer(), malformed).await;
        let referrer = overlay_icon();
        sqlx::query(
            "INSERT INTO media_references (referrer_kind, referrer_id, slot, blob_id) VALUES (?, ?, ?, ?)",
        )
        .bind(referrer.kind.as_str())
        .bind(&referrer.id)
        .bind(&referrer.slot)
        .bind(malformed)
        .execute(pools.writer())
        .await
        .expect("insert reference row");

        let error = repo.blob_of(&referrer).await.unwrap_err();

        assert!(
            matches!(&error, StorageError::MalformedMediaBlobId { raw } if raw == malformed),
            "{malformed:?} was answered with {error:?}"
        );
    }
}
