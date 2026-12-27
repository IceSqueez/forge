#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test fixtures assert directly"
)]
use forge_events::test_support::CapturingPublisher;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_events::{EventPublisher, EventSource};
use forge_soundboard::{
    AdoptionVerdict, ClipAvailability, ClipLibrary, ClipSource, SoundboardError,
};
use forge_storage::MediaRefusal;
use forge_storage::{
    MediaBlob, MediaBlobId, MediaFormat, MediaReferrer, MediaReferrerKind, MediaRepo,
    SoundboardClipsRepo, StorageError, StoredClip,
};
use forge_test_support::local_path;
use forge_types::{ClipId, OutputDevice};
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

const SETTLE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);
const ADOPTION_EVENT: &str = "soundboard.clip.adopted";
const FANFARE_BLOB: &str =
    "sha256-fafafafafafafafafafafafafafafafafafafafafafafafafafafafafafafafa";
const AIRHORN_BLOB: &str =
    "sha256-a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
const MANAGED_FANFARE: &str = "/data/media/sha256-fanfare.wav";
const MANAGED_AIRHORN: &str = "/data/media/sha256-airhorn.wav";

#[derive(Debug, PartialEq, Eq)]
enum MediaCall {
    Import(PathBuf),
    Retain(MediaReferrer, MediaBlobId),
    ReleaseAll(MediaReferrerKind, String),
    Delete(MediaBlobId),
}

#[derive(Default)]
struct MediaState {
    known: HashMap<PathBuf, MediaBlobId>,
    resolvable: HashMap<MediaBlobId, PathBuf>,
    retained: HashMap<(String, String, String), MediaBlobId>,
    flaky: HashSet<PathBuf>,
    retain_fails: bool,
}

struct FakeMedia {
    state: Mutex<MediaState>,
    calls: UnboundedSender<MediaCall>,
    gate: Option<Arc<Notify>>,
}

impl FakeMedia {
    fn new(gate: Option<Arc<Notify>>) -> (Arc<Self>, UnboundedReceiver<MediaCall>) {
        let (calls, rx) = unbounded_channel();
        (
            Arc::new(Self {
                state: Mutex::new(MediaState::default()),
                calls,
                gate,
            }),
            rx,
        )
    }

    fn knows(&self, source: &Path, blob: &str, managed: &str) {
        let id = MediaBlobId::from_stored(blob).expect("fixture blob id is well formed");
        let mut state = self.state.lock().unwrap();
        state.known.insert(source.to_path_buf(), id.clone());
        state.resolvable.insert(id, PathBuf::from(managed));
    }

    fn forget_file(&self, blob: &str) {
        self.state
            .lock()
            .unwrap()
            .resolvable
            .remove(&MediaBlobId::from_stored(blob).expect("fixture blob id is well formed"));
    }

    fn already_retained(&self, clip_id: ClipId, blob: &str) {
        self.state.lock().unwrap().retained.insert(
            slot_key(&clip_source(clip_id)),
            MediaBlobId::from_stored(blob).expect("fixture blob id is well formed"),
        );
    }

    fn stumbles_on(&self, source: &Path) {
        self.state
            .lock()
            .unwrap()
            .flaky
            .insert(source.to_path_buf());
    }

    fn breaks_retain(&self) {
        self.state.lock().unwrap().retain_fails = true;
    }
}

fn slot_key(referrer: &MediaReferrer) -> (String, String, String) {
    (
        referrer.kind.as_str().to_owned(),
        referrer.id.clone(),
        referrer.slot.clone(),
    )
}

fn clip_source(clip_id: ClipId) -> MediaReferrer {
    forge_storage::clip_source_referrer(clip_id)
}

#[async_trait]
impl MediaRepo for FakeMedia {
    async fn store(&self, _label: &str, _bytes: Vec<u8>) -> Result<MediaBlob, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn import_file(&self, source: &Path) -> Result<MediaBlob, StorageError> {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self.calls.send(MediaCall::Import(source.to_path_buf()));
        if let Some(gate) = &self.gate {
            gate.notified().await;
        }
        let (known, flaky) = {
            let state = self.state.lock().unwrap();
            (
                state.known.get(source).cloned(),
                state.flaky.contains(source),
            )
        };
        if flaky {
            return Err(StorageError::Connection {
                reason: "the media store is busy".to_owned(),
            });
        }
        match known {
            Some(id) => Ok(MediaBlob {
                id,
                format: MediaFormat::Wav,
                byte_size: 12,
                label: "fixture.wav".to_owned(),
                imported_at: OffsetDateTime::UNIX_EPOCH,
            }),
            None => Err(StorageError::MediaRefused(MediaRefusal::Unsupported {
                label: source
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            })),
        }
    }

    async fn get(&self, _id: &MediaBlobId) -> Result<Option<MediaBlob>, StorageError> {
        Ok(None)
    }

    async fn list(&self) -> Result<Vec<MediaBlob>, StorageError> {
        Ok(Vec::new())
    }

    async fn total_bytes(&self) -> Result<u64, StorageError> {
        Ok(0)
    }

    async fn resolve(&self, id: &MediaBlobId) -> Result<PathBuf, StorageError> {
        self.state
            .lock()
            .unwrap()
            .resolvable
            .get(id)
            .cloned()
            .ok_or_else(|| StorageError::NotFound {
                key: id.as_str().to_owned(),
            })
    }

    async fn read(&self, _id: &MediaBlobId) -> Result<Vec<u8>, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn delete(&self, id: &MediaBlobId) -> Result<bool, StorageError> {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self.calls.send(MediaCall::Delete(id.clone()));
        Ok(true)
    }

    async fn retain(&self, referrer: &MediaReferrer, id: &MediaBlobId) -> Result<(), StorageError> {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self
            .calls
            .send(MediaCall::Retain(referrer.clone(), id.clone()));
        let mut state = self.state.lock().unwrap();
        if state.retain_fails {
            return Err(StorageError::Connection {
                reason: "the reference table is locked".to_owned(),
            });
        }
        state.retained.insert(slot_key(referrer), id.clone());
        Ok(())
    }

    async fn release(&self, referrer: &MediaReferrer) -> Result<bool, StorageError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .retained
            .remove(&slot_key(referrer))
            .is_some())
    }

    async fn release_all(
        &self,
        kind: MediaReferrerKind,
        referrer_id: &str,
    ) -> Result<u64, StorageError> {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = self
            .calls
            .send(MediaCall::ReleaseAll(kind, referrer_id.to_owned()));
        let mut state = self.state.lock().unwrap();
        let doomed: Vec<_> = state
            .retained
            .keys()
            .filter(|(row_kind, row_id, _)| row_kind == kind.as_str() && row_id == referrer_id)
            .cloned()
            .collect();
        for key in &doomed {
            state.retained.remove(key);
        }
        Ok(doomed.len() as u64)
    }
    async fn blob_of(&self, referrer: &MediaReferrer) -> Result<Option<MediaBlobId>, StorageError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .retained
            .get(&slot_key(referrer))
            .cloned())
    }

    async fn blobs_by_referrer_id(
        &self,
        _kind: forge_storage::MediaReferrerKind,
        _slot: &str,
    ) -> Result<HashMap<String, MediaBlobId>, StorageError> {
        Ok(HashMap::new())
    }
}

#[derive(Default)]
struct FakeClips {
    rows: Mutex<HashMap<ClipId, StoredClip>>,
    saved: Mutex<Vec<ClipId>>,
}

#[async_trait]
impl SoundboardClipsRepo for FakeClips {
    async fn list(&self) -> Result<Vec<StoredClip>, StorageError> {
        let mut rows: Vec<StoredClip> = self.rows.lock().unwrap().values().cloned().collect();
        rows.sort_by_key(|row| row.name.clone());
        Ok(rows)
    }

    async fn get(&self, id: ClipId) -> Result<Option<StoredClip>, StorageError> {
        Ok(self.rows.lock().unwrap().get(&id).cloned())
    }

    async fn save(&self, clip: &StoredClip) -> Result<(), StorageError> {
        self.saved.lock().unwrap().push(clip.id);
        self.rows.lock().unwrap().insert(clip.id, clip.clone());
        Ok(())
    }

    async fn delete(&self, id: ClipId) -> Result<bool, StorageError> {
        Ok(self.rows.lock().unwrap().remove(&id).is_some())
    }

    async fn save_with_source(
        &self,
        clip: &StoredClip,
        source: &forge_storage::MediaBlobId,
        media: std::sync::Arc<dyn forge_storage::MediaRepo>,
    ) -> Result<(), StorageError> {
        self.save(clip).await?;
        media
            .retain(&forge_storage::clip_source_referrer(clip.id), source)
            .await
    }

    async fn delete_with_sources(
        &self,
        id: ClipId,
        media: std::sync::Arc<dyn forge_storage::MediaRepo>,
    ) -> Result<bool, StorageError> {
        media
            .release_all(
                forge_storage::MediaReferrerKind::SoundboardClip,
                &id.to_string(),
            )
            .await?;
        self.delete(id).await
    }
}

struct Harness {
    library: Arc<ClipLibrary>,
    clips: Arc<FakeClips>,
    media: Arc<FakeMedia>,
    calls: UnboundedReceiver<MediaCall>,
    publisher: Arc<CapturingPublisher>,
}

fn harness() -> Harness {
    harness_with_gate(None)
}

fn harness_with_gate(gate: Option<Arc<Notify>>) -> Harness {
    let clips = Arc::new(FakeClips::default());
    let (media, calls) = FakeMedia::new(gate);
    let publisher = Arc::new(CapturingPublisher::default());
    let library = Arc::new(ClipLibrary::new(
        Arc::clone(&clips) as Arc<dyn SoundboardClipsRepo>,
        Arc::clone(&media) as Arc<dyn MediaRepo>,
        Arc::clone(&publisher) as Arc<dyn EventPublisher>,
    ));
    Harness {
        library,
        clips,
        media,
        calls,
        publisher,
    }
}

impl Harness {
    fn listen(&self) -> Arc<CapturingPublisher> {
        Arc::clone(&self.publisher)
    }

    fn adopt_a_later_row_in_background(&self) -> tempfile::NamedTempFile {
        let source = legacy_source(".wav");
        self.media
            .knows(source.path(), AIRHORN_BLOB, MANAGED_AIRHORN);
        self.library
            .adopt_in_background(ClipId::new(), source.path().to_path_buf());
        source
    }

    fn shelve_one_row_of_each_outcome(&self) -> MixedRows {
        let managed_source = legacy_source(".wav");
        let adoptable_source = legacy_source(".wav");
        let refused_source = legacy_source(".txt");

        let managed = clip("Managed", managed_source.path());
        self.media.knows(
            managed_source.path(),
            FANFARE_BLOB,
            &managed_source.path().to_string_lossy(),
        );
        self.media.already_retained(managed.id, FANFARE_BLOB);

        let adoptable = clip("Adoptable", adoptable_source.path());
        self.media
            .knows(adoptable_source.path(), AIRHORN_BLOB, MANAGED_AIRHORN);

        let refused = clip("Refused", refused_source.path());
        MixedRows {
            managed,
            adoptable,
            refused,
            gone: clip("Gone", &fanfare()),
            refused_label: file_name(refused_source.path()),
            _sources: [managed_source, adoptable_source, refused_source],
        }
    }
}

struct MixedRows {
    managed: StoredClip,
    adoptable: StoredClip,
    refused: StoredClip,
    gone: StoredClip,
    refused_label: String,
    _sources: [tempfile::NamedTempFile; 3],
}

impl MixedRows {
    fn in_order(&self) -> [StoredClip; 4] {
        [
            self.managed.clone(),
            self.adoptable.clone(),
            self.refused.clone(),
            self.gone.clone(),
        ]
    }
}

fn fanfare() -> PathBuf {
    local_path("sounds/fanfare.wav")
}

fn airhorn() -> PathBuf {
    local_path("sounds/airhorn.wav")
}

fn unreadable() -> PathBuf {
    local_path("sounds/notes.txt")
}

fn clip(name: &str, source: &Path) -> StoredClip {
    StoredClip {
        id: ClipId::new(),
        name: name.to_owned(),
        file_path: source.to_path_buf(),
        volume: 1.0,
        output_device: OutputDevice::Default,
        hotkey: None,
        created_at: OffsetDateTime::UNIX_EPOCH,
        category: String::new(),
        loop_playback: false,
        duration_secs: None,
        builtin_id: None,
    }
}

fn legacy_source(suffix: &str) -> tempfile::NamedTempFile {
    tempfile::Builder::new()
        .suffix(suffix)
        .tempfile()
        .expect("legacy stand-in")
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .expect("a named source")
        .to_string_lossy()
        .into_owned()
}

fn drain(calls: &mut UnboundedReceiver<MediaCall>) -> Vec<MediaCall> {
    let mut seen = Vec::new();
    while let Ok(call) = calls.try_recv() {
        seen.push(call);
    }
    seen
}

fn blob(raw: &str) -> MediaBlobId {
    MediaBlobId::from_stored(raw).expect("fixture blob id is well formed")
}

fn settled(publisher: &CapturingPublisher) -> Vec<Value> {
    publisher
        .events()
        .into_iter()
        .filter(|event| event.source == EventSource::Audio && event.kind == ADOPTION_EVENT)
        .map(|event| event.payload)
        .collect()
}

fn settled_for(publisher: &CapturingPublisher, row: &StoredClip) -> usize {
    let clip_id = json!(row.id.to_string());
    settled(publisher)
        .iter()
        .filter(|payload| payload["clip_id"] == clip_id)
        .count()
}

struct RefusedRow {
    fx: Harness,
    bus: Arc<CapturingPublisher>,
    row: StoredClip,
    source: tempfile::NamedTempFile,
}

async fn row_refused_then_made_adoptable() -> RefusedRow {
    let mut fx = harness();
    let bus = fx.listen();
    let source = legacy_source(".txt");
    let row = clip("Notes", source.path());
    let refused = fx.library.adopt_now(&row).await.expect("refusal settles");
    assert!(
        matches!(refused, AdoptionVerdict::Refused(_)),
        "{refused:?}"
    );
    let _ = drain(&mut fx.calls);
    fx.media.knows(source.path(), FANFARE_BLOB, MANAGED_FANFARE);
    RefusedRow {
        fx,
        bus,
        row,
        source,
    }
}

struct RunningAdoption {
    fx: Harness,
    bus: Arc<CapturingPublisher>,
    row: StoredClip,
    _source: tempfile::NamedTempFile,
}

async fn adoption_held_at_import() -> RunningAdoption {
    let gate = Arc::new(Notify::new());
    let mut fx = harness_with_gate(Some(gate));
    let bus = fx.listen();
    let source = legacy_source(".wav");
    fx.media.knows(source.path(), FANFARE_BLOB, MANAGED_FANFARE);
    let row = clip("Alert", source.path());
    fx.library
        .adopt_in_background(row.id, source.path().to_path_buf());
    assert_eq!(
        fx.calls.recv().await,
        Some(MediaCall::Import(source.path().to_path_buf()))
    );
    RunningAdoption {
        fx,
        bus,
        row,
        _source: source,
    }
}

async fn second_adopt_now(running: &RunningAdoption) -> AdoptionVerdict {
    tokio::time::timeout(SETTLE_DEADLINE, running.fx.library.adopt_now(&running.row))
        .await
        .expect("second caller must not wait on running import")
        .expect("second caller settles")
}

#[cfg(windows)]
fn device_path_to(source: &Path) -> PathBuf {
    PathBuf::from(format!(r"\\.\{}", source.display()))
}

mod save {
    use super::*;

    #[tokio::test]
    async fn returns_import_refused_when_source_unsupported() {
        let fx = harness();

        let error = fx
            .library
            .save_clip(&clip("Notes", &unreadable()))
            .await
            .unwrap_err();

        assert!(
            matches!(
                error,
                SoundboardError::ImportRefused(MediaRefusal::Unsupported { .. })
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn stores_nothing_when_import_refused() {
        let mut fx = harness();

        fx.library
            .save_clip(&clip("Notes", &unreadable()))
            .await
            .unwrap_err();

        assert_eq!(
            (
                fx.clips.saved.lock().unwrap().is_empty(),
                drain(&mut fx.calls)
            ),
            (true, vec![MediaCall::Import(unreadable())])
        );
    }

    #[tokio::test]
    async fn retains_blob_of_new_file_when_path_changed() {
        let mut fx = harness();
        fx.media.knows(&fanfare(), FANFARE_BLOB, MANAGED_FANFARE);
        fx.media.knows(&airhorn(), AIRHORN_BLOB, MANAGED_AIRHORN);
        let mut row = clip("Alert", &fanfare());
        fx.library.save_clip(&row).await.expect("first save");
        let _ = drain(&mut fx.calls);

        row.file_path = airhorn();
        fx.library.save_clip(&row).await.expect("second save");

        assert_eq!(
            drain(&mut fx.calls),
            vec![
                MediaCall::Import(airhorn()),
                MediaCall::Retain(clip_source(row.id), blob(AIRHORN_BLOB)),
            ]
        );
    }

    #[tokio::test]
    async fn imports_nothing_when_untouched_clip_already_managed() {
        let mut fx = harness();
        fx.media.knows(&fanfare(), FANFARE_BLOB, MANAGED_FANFARE);
        let row = clip("Alert", &fanfare());
        fx.library.save_clip(&row).await.expect("first save");
        let _ = drain(&mut fx.calls);

        fx.library.save_clip(&row).await.expect("second save");

        assert!(drain(&mut fx.calls).is_empty());
    }

    #[tokio::test]
    async fn reports_storage_failure_when_reference_write_fails() {
        let fx = harness();
        let source = legacy_source(".wav");
        fx.media.knows(source.path(), FANFARE_BLOB, MANAGED_FANFARE);
        fx.media.breaks_retain();

        let error = fx
            .library
            .save_clip(&clip("Alert", source.path()))
            .await
            .unwrap_err();

        assert!(matches!(error, SoundboardError::Storage(_)), "{error:?}");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn refuses_non_local_source_without_import() {
        let mut fx = harness();
        let source = legacy_source(".wav");
        let row = clip("Device", &device_path_to(source.path()));

        let error = fx.library.save_clip(&row).await.unwrap_err();

        assert!(
            matches!(&error, SoundboardError::SourceNotLocal(name) if name == "Device"),
            "{error:?}"
        );
        assert_eq!(
            (fx.clips.saved.lock().unwrap().len(), drain(&mut fx.calls)),
            (0, Vec::new())
        );
    }
}

mod delete {
    use super::*;

    async fn saved_clip(fx: &mut Harness) -> StoredClip {
        fx.media.knows(&fanfare(), FANFARE_BLOB, MANAGED_FANFARE);
        let row = clip("Alert", &fanfare());
        fx.library.save_clip(&row).await.expect("save");
        let _ = drain(&mut fx.calls);
        row
    }

    #[tokio::test]
    async fn reports_stored_clip_deleted() {
        let mut fx = harness();
        let row = saved_clip(&mut fx).await;

        assert!(fx.library.delete_clip(row.id).await.expect("delete"));
    }

    #[tokio::test]
    async fn releases_reference_without_deleting_blob() {
        let mut fx = harness();
        let row = saved_clip(&mut fx).await;

        fx.library.delete_clip(row.id).await.expect("delete");

        assert_eq!(
            drain(&mut fx.calls),
            vec![MediaCall::ReleaseAll(
                MediaReferrerKind::SoundboardClip,
                row.id.to_string()
            )]
        );
    }
}

mod create {
    use super::*;

    #[tokio::test]
    async fn starts_at_full_volume_on_default_output_with_unknown_length() {
        let fx = harness();
        let source = legacy_source(".wav");
        fx.media.knows(source.path(), AIRHORN_BLOB, MANAGED_AIRHORN);

        let id = fx
            .library
            .create_clip(forge_soundboard::NewClip {
                name: "Airhorn".to_owned(),
                file_path: source.path().to_path_buf(),
                hotkey: Some("F13".to_owned()),
                category: "Memes".to_owned(),
                loop_playback: true,
                builtin_id: None,
            })
            .await
            .expect("clip is stored");

        let row = fx
            .clips
            .get(id)
            .await
            .expect("clip store answers")
            .expect("clip row exists");
        assert_eq!(
            (row.volume, row.output_device, row.duration_secs),
            (1.0, OutputDevice::Default, None)
        );
    }

    #[tokio::test]
    async fn stores_no_row_when_source_refused() {
        let fx = harness();

        let created = fx
            .library
            .create_clip(forge_soundboard::NewClip {
                name: "Gone".to_owned(),
                file_path: PathBuf::from("/nonexistent/forge/clip.wav"),
                hotkey: None,
                category: String::new(),
                loop_playback: false,
                builtin_id: None,
            })
            .await;

        assert!(created.is_err(), "{created:?}");
        assert!(fx.clips.saved.lock().unwrap().is_empty());
    }
}

mod adopt_now {
    use super::*;

    #[tokio::test]
    async fn adopts_source_already_refused_when_retried() {
        let refused = row_refused_then_made_adoptable().await;

        let verdict = refused.fx.library.adopt_now(&refused.row).await;

        assert_eq!(verdict.expect("retry settles"), AdoptionVerdict::Adopted);
    }

    #[tokio::test]
    async fn announces_retry_of_refused_source() {
        let refused = row_refused_then_made_adoptable().await;

        refused
            .fx
            .library
            .adopt_now(&refused.row)
            .await
            .expect("retry settles");

        assert_eq!(settled_for(&refused.bus, &refused.row), 2);
    }

    #[tokio::test]
    async fn reports_storage_failure_when_reference_write_fails() {
        let fx = harness();
        let source = legacy_source(".wav");
        fx.media.knows(source.path(), FANFARE_BLOB, MANAGED_FANFARE);
        fx.media.breaks_retain();

        let error = fx
            .library
            .adopt_now(&clip("Alert", source.path()))
            .await
            .unwrap_err();

        assert!(matches!(error, SoundboardError::Storage(_)), "{error:?}");
    }

    #[tokio::test]
    async fn returns_storage_error_when_import_fails_transiently() {
        let fx = harness();
        let source = legacy_source(".wav");
        fx.media.stumbles_on(source.path());

        let error = fx
            .library
            .adopt_now(&clip("Alert", source.path()))
            .await
            .unwrap_err();

        assert!(matches!(error, SoundboardError::Storage(_)), "{error:?}");
    }

    #[tokio::test]
    async fn leaves_row_open_to_another_attempt_when_import_fails_transiently() {
        let fx = harness();
        let source = legacy_source(".wav");
        fx.media.stumbles_on(source.path());
        let row = clip("Alert", source.path());

        fx.library.adopt_now(&row).await.unwrap_err();

        assert_eq!(
            fx.library.availability_of(std::slice::from_ref(&row)).await,
            vec![(row.id, ClipAvailability::Unadopted { refusal: None })]
        );
    }

    #[tokio::test]
    async fn refusal_event_names_reason_without_source_path() {
        let fx = harness();
        let bus = fx.listen();
        let source = legacy_source(".txt");

        fx.library
            .adopt_now(&clip("Notes", source.path()))
            .await
            .expect("unsupported source settles with verdict");

        let announced = settled(&bus);
        let [payload] = announced.as_slice() else {
            panic!("expected exactly one settled event, got {announced:?}");
        };
        let text = payload.to_string();
        let directory = source.path().parent().expect("temp file has parent");
        assert!(
            !text.contains(&*source.path().to_string_lossy())
                && !text.contains(&*directory.to_string_lossy()),
            "refusal event carried source location: {text}",
        );
    }

    #[tokio::test]
    async fn reports_in_flight_when_adoption_already_running() {
        let running = adoption_held_at_import().await;

        assert_eq!(second_adopt_now(&running).await, AdoptionVerdict::InFlight);
    }

    #[tokio::test]
    async fn announces_nothing_while_adoption_in_flight() {
        let running = adoption_held_at_import().await;

        second_adopt_now(&running).await;

        assert_eq!(settled(&running.bus), Vec::<Value>::new());
    }

    #[tokio::test]
    async fn settles_while_no_publisher_is_installed() {
        let fx = harness();
        let source = legacy_source(".wav");
        fx.media.knows(source.path(), FANFARE_BLOB, MANAGED_FANFARE);

        let verdict = fx.library.adopt_now(&clip("Alert", source.path())).await;

        assert_eq!(
            verdict.expect("adoption settles without bus"),
            AdoptionVerdict::Adopted
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn reports_non_local_source_missing_without_import() {
        let mut fx = harness();
        let source = legacy_source(".wav");
        let row = clip("Device", &device_path_to(source.path()));

        let verdict = fx.library.adopt_now(&row).await.unwrap();

        assert_eq!(
            (verdict, drain(&mut fx.calls)),
            (AdoptionVerdict::SourceMissing, Vec::new())
        );
    }
}

mod adopt_in_background {
    use super::*;

    #[tokio::test]
    async fn imports_once_while_adoption_in_flight() {
        const TRIGGERS: usize = 5;
        let gate = Arc::new(Notify::new());
        let mut fx = harness_with_gate(Some(Arc::clone(&gate)));
        fx.media.knows(&fanfare(), FANFARE_BLOB, MANAGED_FANFARE);
        let row = clip("Alert", &fanfare());

        for _ in 0..TRIGGERS {
            fx.library.adopt_in_background(row.id, fanfare());
        }

        assert_eq!(fx.calls.recv().await, Some(MediaCall::Import(fanfare())));
        gate.notify_one();
        assert_eq!(
            fx.calls.recv().await,
            Some(MediaCall::Retain(clip_source(row.id), blob(FANFARE_BLOB)))
        );
        assert!(drain(&mut fx.calls).is_empty());
    }

    #[tokio::test]
    async fn skips_source_already_refused() {
        let mut refused = row_refused_then_made_adoptable().await;

        refused
            .fx
            .library
            .adopt_in_background(refused.row.id, refused.source.path().to_path_buf());
        let later = refused.fx.adopt_a_later_row_in_background();

        assert_eq!(
            refused.fx.calls.recv().await,
            Some(MediaCall::Import(later.path().to_path_buf()))
        );
    }

    #[tokio::test]
    async fn announces_nothing_for_skipped_refused_source() {
        let mut refused = row_refused_then_made_adoptable().await;

        refused
            .fx
            .library
            .adopt_in_background(refused.row.id, refused.source.path().to_path_buf());
        let _later = refused.fx.adopt_a_later_row_in_background();
        refused.fx.calls.recv().await;

        assert_eq!(settled_for(&refused.bus, &refused.row), 1);
    }
}

mod adopt_all_now {
    use super::*;

    #[tokio::test]
    async fn settles_every_row_with_its_own_verdict() {
        let fx = harness();
        let rows = fx.shelve_one_row_of_each_outcome();

        let verdicts: HashMap<ClipId, AdoptionVerdict> = fx
            .library
            .adopt_all_now(&rows.in_order())
            .await
            .into_iter()
            .map(|(id, verdict)| (id, verdict.expect("every row settles with verdict")))
            .collect();

        assert_eq!(
            verdicts,
            HashMap::from([
                (rows.managed.id, AdoptionVerdict::AlreadyManaged),
                (rows.adoptable.id, AdoptionVerdict::Adopted),
                (
                    rows.refused.id,
                    AdoptionVerdict::Refused(MediaRefusal::Unsupported {
                        label: rows.refused_label.clone()
                    })
                ),
                (rows.gone.id, AdoptionVerdict::SourceMissing),
            ])
        );
    }

    #[tokio::test]
    async fn announces_one_settled_event_per_row_with_its_verdict() {
        let fx = harness();
        let bus = fx.listen();
        let rows = fx.shelve_one_row_of_each_outcome();

        fx.library.adopt_all_now(&rows.in_order()).await;

        assert_eq!(
            settled(&bus),
            vec![
                json!({ "clip_id": rows.managed.id.to_string(), "verdict": "already_managed" }),
                json!({ "clip_id": rows.adoptable.id.to_string(), "verdict": "adopted" }),
                json!({
                    "clip_id": rows.refused.id.to_string(),
                    "verdict": "refused",
                    "reason": MediaRefusal::Unsupported {
                        label: rows.refused_label.clone(),
                    }
                    .to_string(),
                }),
                json!({ "clip_id": rows.gone.id.to_string(), "verdict": "source_missing" }),
            ],
        );
    }

    #[tokio::test]
    async fn publishes_nothing_but_adoption_verdicts() {
        let fx = harness();
        let bus = fx.listen();
        let rows = fx.shelve_one_row_of_each_outcome();

        fx.library.adopt_all_now(&rows.in_order()).await;

        assert_eq!(bus.events().len(), settled(&bus).len());
    }
}

mod source_of {
    use super::*;

    #[tokio::test]
    async fn falls_back_to_legacy_path_when_managed_file_vanished() {
        let fx = harness();
        let legacy = tempfile::NamedTempFile::new().expect("legacy stand-in");
        let legacy_path = legacy.path().to_path_buf();
        let row = clip("Alert", &legacy_path);
        fx.media.already_retained(row.id, FANFARE_BLOB);
        fx.media.forget_file(FANFARE_BLOB);

        assert_eq!(
            fx.library.source_of(&row).await,
            ClipSource::Legacy(legacy_path)
        );
    }

    #[tokio::test]
    async fn returns_missing_when_no_copy_resolves() {
        let fx = harness();
        let row = clip("Alert", &fanfare());

        assert_eq!(fx.library.source_of(&row).await, ClipSource::Missing);
    }
}

mod availability_of {
    use super::*;

    #[tokio::test]
    async fn reports_each_clip_in_mixed_list() {
        let fx = harness();
        let managed_source = tempfile::NamedTempFile::new().expect("managed stand-in");
        let legacy_source = tempfile::NamedTempFile::new().expect("legacy stand-in");
        let managed = clip("Managed", managed_source.path());
        let legacy = clip("Legacy", legacy_source.path());
        let gone = clip("Gone", &fanfare());
        fx.media.knows(
            managed_source.path(),
            FANFARE_BLOB,
            &managed_source.path().to_string_lossy(),
        );
        fx.media.already_retained(managed.id, FANFARE_BLOB);

        let states: HashMap<ClipId, ClipAvailability> = fx
            .library
            .availability_of(&[managed.clone(), legacy.clone(), gone.clone()])
            .await
            .into_iter()
            .collect();

        assert_eq!(
            states,
            HashMap::from([
                (managed.id, ClipAvailability::Managed),
                (legacy.id, ClipAvailability::Unadopted { refusal: None }),
                (gone.id, ClipAvailability::Missing),
            ])
        );
    }

    #[tokio::test]
    async fn explains_row_with_refusal_recorded_while_saving() {
        let mut fx = harness();
        let source = legacy_source(".txt");
        let row = clip("Notes", source.path());
        fx.clips.save(&row).await.expect("seed row");
        fx.library
            .save_clip(&row)
            .await
            .expect("refused adoption must not fail save");
        let _ = drain(&mut fx.calls);

        assert_eq!(
            fx.library.availability_of(std::slice::from_ref(&row)).await,
            vec![(
                row.id,
                ClipAvailability::Unadopted {
                    refusal: Some(MediaRefusal::Unsupported {
                        label: file_name(source.path())
                    })
                }
            )]
        );
    }
}
