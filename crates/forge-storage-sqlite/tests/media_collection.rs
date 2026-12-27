#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use forge_storage::{
    DataProvider, MediaBlobId, MediaReferrer, MediaReferrerKind, MediaRepo, StorageError,
    StoreChange,
};
use forge_storage_sqlite::{OpenConfig, SqliteBackend};
use rstest::rstest;
use tempfile::TempDir;

use common::TEST_KEY;

const TINY_WAV: &[u8] = b"RIFF\x04\x00\x00\x00WAVE";
const OTHER_WAV: &[u8] = b"RIFF\x08\x00\x00\x00WAVE";
const TINY_GIF: &[u8] = b"GIF89a";
const UNKNOWN_BLOB: &str =
    "sha256-abababababababababababababababababababababababababababababababab";
const CLIP_ID: &str = "clip-alpha";
const OVERLAY_ID: &str = "alert-box";
const SOURCE_SLOT: &str = "source";
const SOUND_SLOT: &str = "sound";
const DATABASE_FILE: &str = "forge.db";
const MEDIA_DIR: &str = "media";
const STARTUP_SWEEP_DEADLINE: Duration = Duration::from_secs(30);
const STARTUP_SWEEP_POLL: Duration = Duration::from_millis(10);

struct Fixture {
    backend: SqliteBackend,
    dir: TempDir,
}

async fn open_at(dir: &TempDir) -> SqliteBackend {
    let url = common::sqlite_url(&dir.path().join(DATABASE_FILE));
    SqliteBackend::open(OpenConfig::fixed_key(
        &url,
        TEST_KEY,
        dir.path().join(MEDIA_DIR),
    ))
    .await
    .expect("a file-backed backend over the fixture directory")
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let backend = open_at(&dir).await;
    Fixture { backend, dir }
}

impl Fixture {
    fn media(&self) -> Arc<dyn MediaRepo> {
        self.backend.media_repo()
    }

    async fn stored(&self, label: &str, bytes: &[u8]) -> (MediaBlobId, PathBuf) {
        let blob = self
            .media()
            .store(label, bytes.to_vec())
            .await
            .expect("store");
        let path = self.media().resolve(&blob.id).await.expect("resolve");
        (blob.id, path)
    }

    async fn retained(&self, referrer: &MediaReferrer, label: &str, bytes: &[u8]) -> PathBuf {
        let (id, path) = self.stored(label, bytes).await;
        self.media().retain(referrer, &id).await.expect("retain");
        path
    }

    async fn reopened(self) -> Self {
        self.backend.shutdown().await;
        drop(self.backend);
        let backend = open_at(&self.dir).await;
        Self {
            backend,
            dir: self.dir,
        }
    }

    async fn kept(&self, id: &MediaBlobId, path: &std::path::Path) -> (bool, bool) {
        (
            self.media().get(id).await.expect("get").is_some(),
            path.exists(),
        )
    }
}

fn blob_id_at(path: &std::path::Path) -> MediaBlobId {
    let stem = path
        .file_stem()
        .expect("a managed file has a stem")
        .to_string_lossy();
    MediaBlobId::from_stored(stem.into_owned()).expect("managed files are named after their blob")
}

fn clip_source() -> MediaReferrer {
    MediaReferrer::new(MediaReferrerKind::SoundboardClip, CLIP_ID, SOURCE_SLOT)
}

fn overlay_sound() -> MediaReferrer {
    MediaReferrer::new(MediaReferrerKind::Overlay, OVERLAY_ID, SOUND_SLOT)
}

#[derive(Debug, Clone, Copy)]
enum ReleaseRoute {
    Release,
    ReleaseAll,
    BatchRelease,
    BatchReleaseAll,
}

async fn release_clip_source(fx: &Fixture, route: ReleaseRoute) {
    let referrer = clip_source();
    match route {
        ReleaseRoute::Release => {
            fx.media().release(&referrer).await.expect("release");
        }
        ReleaseRoute::ReleaseAll => {
            fx.media()
                .release_all(referrer.kind, &referrer.id)
                .await
                .expect("release_all");
        }
        ReleaseRoute::BatchRelease => fx
            .backend
            .commit_changes(&[StoreChange::ReleaseMedia(referrer)])
            .await
            .expect("batch release"),
        ReleaseRoute::BatchReleaseAll => fx
            .backend
            .commit_changes(&[StoreChange::ReleaseAllMedia {
                kind: referrer.kind,
                referrer_id: referrer.id,
            }])
            .await
            .expect("batch release_all"),
    }
}

#[derive(Debug, Clone, Copy)]
enum RetainRoute {
    Direct,
    Batched,
}

async fn retain_clip_source(fx: &Fixture, route: RetainRoute, blob: MediaBlobId) {
    match route {
        RetainRoute::Direct => fx
            .media()
            .retain(&clip_source(), &blob)
            .await
            .expect("retain"),
        RetainRoute::Batched => fx
            .backend
            .commit_changes(&[StoreChange::RetainMedia {
                referrer: clip_source(),
                blob,
            }])
            .await
            .expect("batch retain"),
    }
}

async fn wait_for_removal(path: &std::path::Path) {
    tokio::time::timeout(STARTUP_SWEEP_DEADLINE, async {
        while path.exists() {
            tokio::time::sleep(STARTUP_SWEEP_POLL).await;
        }
    })
    .await
    .expect("the startup sweep never removed the unreferenced file");
}

mod release {
    use super::*;

    #[rstest]
    #[case::release(ReleaseRoute::Release)]
    #[case::release_all(ReleaseRoute::ReleaseAll)]
    #[case::batch_release(ReleaseRoute::BatchRelease)]
    #[case::batch_release_all(ReleaseRoute::BatchReleaseAll)]
    #[tokio::test]
    async fn last_release_removes_audio(#[case] route: ReleaseRoute) {
        let fx = fixture().await;
        let path = fx.retained(&clip_source(), "fanfare.wav", TINY_WAV).await;

        release_clip_source(&fx, route).await;

        assert_eq!(fx.kept(&blob_id_at(&path), &path).await, (false, false));
    }

    #[tokio::test]
    async fn keeps_audio_held_by_other_referrer() {
        let fx = fixture().await;
        let path = fx.retained(&clip_source(), "fanfare.wav", TINY_WAV).await;
        let id = blob_id_at(&path);
        fx.media()
            .retain(&overlay_sound(), &id)
            .await
            .expect("retain by the overlay");

        release_clip_source(&fx, ReleaseRoute::Release).await;

        assert_eq!(fx.kept(&id, &path).await, (true, true));
    }

    #[rstest]
    #[case::release(ReleaseRoute::Release)]
    #[case::batch_release_all(ReleaseRoute::BatchReleaseAll)]
    #[tokio::test]
    async fn last_release_keeps_library_image(#[case] route: ReleaseRoute) {
        let fx = fixture().await;
        let path = fx.retained(&clip_source(), "badge.gif", TINY_GIF).await;

        release_clip_source(&fx, route).await;

        assert_eq!(fx.kept(&blob_id_at(&path), &path).await, (true, true));
    }
}

mod retain {
    use super::*;

    #[rstest]
    #[case::direct(RetainRoute::Direct)]
    #[case::batched(RetainRoute::Batched)]
    #[tokio::test]
    async fn replacing_slot_audio_removes_previous(#[case] route: RetainRoute) {
        let fx = fixture().await;
        let old_path = fx.retained(&clip_source(), "old.wav", TINY_WAV).await;
        let (new_id, _) = fx.stored("new.wav", OTHER_WAV).await;

        retain_clip_source(&fx, route, new_id).await;

        assert_eq!(
            fx.kept(&blob_id_at(&old_path), &old_path).await,
            (false, false)
        );
    }
}

mod commit_changes {
    use super::*;

    async fn failing_batch_after_last_release(fx: &Fixture) {
        let error = fx
            .backend
            .commit_changes(&[
                StoreChange::ReleaseMedia(clip_source()),
                StoreChange::RetainMedia {
                    referrer: overlay_sound(),
                    blob: MediaBlobId::from_stored(UNKNOWN_BLOB).expect("well formed blob id"),
                },
            ])
            .await
            .expect_err("retaining an unknown blob fails the batch");
        assert!(matches!(error, StorageError::NotFound { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn release_then_retain_in_one_batch_keeps_audio() {
        let fx = fixture().await;
        let path = fx.retained(&clip_source(), "fanfare.wav", TINY_WAV).await;
        let id = blob_id_at(&path);

        fx.backend
            .commit_changes(&[
                StoreChange::ReleaseMedia(clip_source()),
                StoreChange::RetainMedia {
                    referrer: overlay_sound(),
                    blob: id.clone(),
                },
            ])
            .await
            .expect("batch");

        assert_eq!(fx.kept(&id, &path).await, (true, true));
    }

    #[tokio::test]
    async fn failed_batch_keeps_released_audio() {
        let fx = fixture().await;
        let path = fx.retained(&clip_source(), "fanfare.wav", TINY_WAV).await;

        failing_batch_after_last_release(&fx).await;

        assert_eq!(fx.kept(&blob_id_at(&path), &path).await, (true, true));
    }

    #[tokio::test]
    async fn failed_batch_keeps_released_holder() {
        let fx = fixture().await;
        let path = fx.retained(&clip_source(), "fanfare.wav", TINY_WAV).await;

        failing_batch_after_last_release(&fx).await;

        assert_eq!(
            fx.media().blob_of(&clip_source()).await.expect("blob_of"),
            Some(blob_id_at(&path))
        );
    }
}

mod delete {
    use super::*;

    #[tokio::test]
    async fn removes_library_only_image() {
        let fx = fixture().await;
        let path = fx.retained(&clip_source(), "badge.gif", TINY_GIF).await;
        let id = blob_id_at(&path);
        release_clip_source(&fx, ReleaseRoute::Release).await;

        let deleted = fx.media().delete(&id).await.expect("delete");

        assert_eq!((deleted, fx.kept(&id, &path).await), (true, (false, false)));
    }
}

mod reopen {
    use super::*;

    #[tokio::test]
    async fn drops_unheld_audio_row() {
        let fx = fixture().await;
        let (id, _) = fx.stored("stranded.wav", TINY_WAV).await;

        let fx = fx.reopened().await;

        assert!(fx.media().get(&id).await.expect("get").is_none());
    }

    #[tokio::test]
    async fn removes_unheld_audio_file() {
        let fx = fixture().await;
        let (_, path) = fx.stored("stranded.wav", TINY_WAV).await;

        let _fx = fx.reopened().await;

        wait_for_removal(&path).await;
    }

    #[tokio::test]
    async fn keeps_held_audio() {
        let fx = fixture().await;
        let (_, stranded) = fx.stored("stranded.wav", TINY_WAV).await;
        let held = fx.retained(&clip_source(), "fanfare.wav", OTHER_WAV).await;

        let fx = fx.reopened().await;
        wait_for_removal(&stranded).await;

        assert_eq!(fx.kept(&blob_id_at(&held), &held).await, (true, true));
    }

    #[tokio::test]
    async fn keeps_library_image() {
        let fx = fixture().await;
        let (_, stranded) = fx.stored("stranded.wav", TINY_WAV).await;
        let (image, image_path) = fx.stored("badge.gif", TINY_GIF).await;

        let fx = fx.reopened().await;
        wait_for_removal(&stranded).await;

        assert_eq!(fx.kept(&image, &image_path).await, (true, true));
    }
}
