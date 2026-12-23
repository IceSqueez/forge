use crate::overlays::error::OverlayDeliveryError;
use forge_bus::DateNamesHandle;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_events::{Event, EventSeverity, EventSource};
use forge_net::TaskOwner;
use forge_overlay::{
    DEFAULT_DISPLAY_SECS, DeliveryDisposition, GENERATOR_VERSION, MaterializeReport,
    OverlayInstance, OverlayKindDescriptor, OverlayKindRegistry, OverlayMedia, RowAvatar,
    RowRemoval, RowRemovalScope, SampleContext, delivered_content, ensure_shared_directory,
    joined_to_show, latest_binding, latest_content, materialize_overlay, read_overlay_source,
    refresh_config_credential, remove_overlay_directory, sample_content_from, settle_badge_images,
    settle_chat_avatar, settle_message_parts, settle_row_platform, show_media_key,
    show_media_overrides, show_media_page_path, show_timing, take_speech, without_show_media,
    write_overlay_source,
};
use forge_registry::CancelSignal;
use forge_storage::{
    OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo, read_setting,
    settings::core_settings,
};
use forge_types::{ArgStack, EventId, LatestValueReader, PlatformId, Variant};
use serde_json::json;
use ulid::Ulid;

use crate::overlays::chat_avatars::{ChatAvatars, KnownAvatar};
use crate::overlays::chat_emotes::ChatEmotes;
use crate::overlays::overlay_definition_revision::{
    OverlayDefinitionChanges, OverlayDefinitionRevision,
};
use crate::overlays::overlay_lanes::OverlayLanes;
use crate::overlays::overlay_media::{OverlayMediaLibrary, unresolvable};
use crate::overlays::overlay_samples::OverlaySampleSource;
use crate::overlays::overlay_shows::{
    QueueFull, SHOW_CEILING, SHOW_QUEUE_CAPACITY, Show, ShowDepthWatch, ShowEnd, ShowSequencer,
    ShowTicket,
};
use crate::overlays::show_media_holds::{ShowMediaHolds, ShowMediaLease};
use crate::speech::speak_dispatcher::{ShowSpeaker, ShowSpeech, SpeechOrigin, SpeechStartSignal};
use forge_bus::EventBus;

use forge_overlay::kinds::chat::KIND_ID as CHAT_KIND_ID;

pub const OVERLAY_TEST_FIRE_KIND: &str = "overlay.test_fire";

pub const OVERLAY_SPEECH_FAILED_KIND: &str = "overlay.speech.failed";

pub const OVERLAY_NAME_KEY: &str = "overlayName";

pub const SPEECH_FAILURE_ERROR_KEY: &str = "error";

pub const SPEECH_FAILURE_MESSAGE_KEY: &str = "errorMessage";

const SPEECH_FAILURE_VOICE_KEY: &str = "voice";

const OVERLAY_ID_KEY: &str = "overlayId";

const PREVIEW_HOLD: Duration = Duration::from_secs(DEFAULT_DISPLAY_SECS.unsigned_abs());

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayReceivers {
    pub sources: usize,
    pub preview_tabs: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OverlayPage(u64);

impl OverlayPage {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlaySendOptions {
    pub duration_ms: Option<u64>,
    pub caused_by: Option<EventId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContentRetention {
    Retain,
    RestoreAfterHold,
}

#[derive(Debug)]
pub enum OverlayDispatch {
    Applied(OverlayDelivery),
    Queued(ShowTicket),
    Withheld,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayDelivery {
    Delivered { sources: usize },
    OnlyPreview { tabs: usize },
    NoPage,
}

impl OverlayReceivers {
    pub fn outcome(self) -> OverlayDelivery {
        match (self.sources, self.preview_tabs) {
            (0, 0) => OverlayDelivery::NoPage,
            (0, tabs) => OverlayDelivery::OnlyPreview { tabs },
            (sources, _) => OverlayDelivery::Delivered { sources },
        }
    }
}

#[async_trait]
pub trait OverlayFrameSink: Send + Sync {
    async fn deliver_content(
        &self,
        identity: &OverlayId,
        content: serde_json::Value,
        duration_ms: Option<u64>,
    ) -> OverlayReceivers;

    async fn deliver_content_to_page(
        &self,
        _identity: &OverlayId,
        _page: OverlayPage,
        _content: serde_json::Value,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, identity: &OverlayId);

    async fn revoke(&self, identity: &OverlayId);

    async fn deliver_removal(&self, _identity: &OverlayId, _removal: &RowRemoval) {}

    async fn deliver_avatar(&self, _identity: &OverlayId, _avatar: &RowAvatar) {}

    async fn receivers(&self, _identity: &OverlayId) -> OverlayReceivers {
        OverlayReceivers::default()
    }
}

#[async_trait]
pub trait OverlayConnectListener: Send + Sync {
    async fn overlay_connected(&self, identity: &OverlayId, page: OverlayPage);
}

pub struct OverlayConnectFanout(Vec<Arc<dyn OverlayConnectListener>>);

impl OverlayConnectFanout {
    pub fn new(listeners: Vec<Arc<dyn OverlayConnectListener>>) -> Self {
        Self(listeners)
    }
}

#[async_trait]
impl OverlayConnectListener for OverlayConnectFanout {
    async fn overlay_connected(&self, identity: &OverlayId, page: OverlayPage) {
        for listener in &self.0 {
            listener.overlay_connected(identity, page).await;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EnabledOverlay {
    pub id: OverlayId,
    pub(crate) latest_slot: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TestFire {
    pub content: OverlayConfig,
    pub delivery: OverlayDelivery,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaterializePass {
    pub materialized: usize,
    pub unavailable: usize,
    pub failed: usize,
}

struct OverlayService {
    repo: Arc<dyn OverlayRepo>,
    settings: Arc<dyn SettingsRepo>,
    kinds: Arc<OverlayKindRegistry>,
    bus: Arc<EventBus>,
    frames: Arc<dyn OverlayFrameSink>,
    media: Option<OverlayMediaLibrary>,
    lanes: Arc<OverlayLanes>,
    shows: Arc<ShowSequencer>,
    speaker: Option<Arc<dyn ShowSpeaker>>,
    latest: Option<Arc<dyn LatestValueReader>>,
    avatars: ChatAvatars,
    emotes: ChatEmotes,
    definitions: OverlayDefinitionRevision,
    date_names: DateNamesHandle,
    tasks: TaskOwner,
    default_root: PathBuf,
    show_media: ShowMediaHolds,
}

pub struct OverlayServiceParts {
    pub repo: Arc<dyn OverlayRepo>,
    pub settings: Arc<dyn SettingsRepo>,
    pub kinds: Arc<OverlayKindRegistry>,
    pub bus: Arc<EventBus>,
    pub frames: Arc<dyn OverlayFrameSink>,
    pub media: Option<OverlayMediaLibrary>,
    pub speaker: Option<Arc<dyn ShowSpeaker>>,
    pub latest: Option<Arc<dyn LatestValueReader>>,
    pub date_names: DateNamesHandle,
    pub tasks: TaskOwner,
    pub default_root: PathBuf,
}

#[derive(Clone)]
pub struct OverlayServiceHandle {
    inner: Arc<OverlayService>,
}

impl OverlayServiceHandle {
    pub fn new(parts: OverlayServiceParts) -> Self {
        let OverlayServiceParts {
            repo,
            settings,
            kinds,
            bus,
            frames,
            media,
            speaker,
            latest,
            date_names,
            tasks,
            default_root,
        } = parts;
        let shows = Arc::new(ShowSequencer::new(
            Arc::clone(&frames),
            speaker.clone(),
            tasks.clone(),
        ));
        Self {
            inner: Arc::new(OverlayService {
                repo,
                settings,
                kinds,
                bus,
                frames,
                media,
                lanes: Arc::default(),
                shows,
                speaker,
                latest,
                avatars: ChatAvatars::default(),
                emotes: ChatEmotes::default(),
                definitions: OverlayDefinitionRevision::default(),
                date_names,
                tasks,
                default_root,
                show_media: ShowMediaHolds::default(),
            }),
        }
    }

    pub fn chat_avatars(&self) -> ChatAvatars {
        self.inner.avatars.clone()
    }

    pub fn chat_emotes(&self) -> ChatEmotes {
        self.inner.emotes.clone()
    }

    pub fn definition_changes(&self) -> OverlayDefinitionChanges {
        self.inner.definitions.subscribe()
    }

    pub(crate) async fn enabled_overlays(
        &self,
    ) -> Result<Vec<EnabledOverlay>, OverlayDeliveryError> {
        let definitions = self.inner.repo.list().await?;
        Ok(definitions
            .into_iter()
            .filter(|definition| definition.enabled)
            .map(|definition| {
                let latest_slot = self
                    .inner
                    .kinds
                    .get(&definition.kind_id)
                    .and_then(|descriptor| latest_binding(descriptor, &definition.config))
                    .map(|binding| binding.slot);
                EnabledOverlay {
                    id: definition.id,
                    latest_slot,
                }
            })
            .collect())
    }

    pub async fn root(&self) -> PathBuf {
        match read_setting(
            self.inner.settings.as_ref(),
            &core_settings::SERVER_OVERLAY_ROOT,
        )
        .await
        {
            Ok(Some(root)) if !root.is_empty() => PathBuf::from(root),
            Ok(_) => self.inner.default_root.clone(),
            Err(error) => {
                tracing::warn!(%error, "overlay root setting unreadable; using the default");
                self.inner.default_root.clone()
            }
        }
    }

    pub async fn materialize_all(
        &self,
        samples: &dyn OverlaySampleSource,
    ) -> Result<MaterializePass, OverlayDeliveryError> {
        let root = self.root().await;
        blocking(move || ensure_shared_directory(&root)).await??;

        let definitions = self.inner.repo.list().await?;
        let mut pass = MaterializePass::default();

        for definition in definitions {
            if self.inner.kinds.get(&definition.kind_id).is_none() {
                tracing::info!(
                    overlay = %definition.id,
                    kind_id = %definition.kind_id,
                    "overlay type is not in this build; record kept, page not regenerated"
                );
                match self.refresh_credential(&definition).await {
                    Ok(_) => pass.unavailable += 1,
                    Err(error) => {
                        tracing::error!(overlay = %definition.id, %error, "credential in the kept overlay config could not be refreshed");
                        pass.failed += 1;
                    }
                }
                continue;
            }
            match self.write_files(&definition, samples).await {
                Ok(_) => pass.materialized += 1,
                Err(error) => {
                    tracing::error!(overlay = %definition.id, %error, "overlay materialization failed");
                    pass.failed += 1;
                }
            }
        }

        Ok(pass)
    }

    async fn refresh_credential(
        &self,
        definition: &OverlayDefinition,
    ) -> Result<(), OverlayDeliveryError> {
        let root = self.root().await;
        let identity = definition.id.as_str().to_owned();
        let credential = definition.credential.expose().to_owned();
        blocking(move || refresh_config_credential(&root, &identity, &credential)).await??;
        Ok(())
    }

    pub async fn materialize(
        &self,
        id: &OverlayId,
        samples: &dyn OverlaySampleSource,
    ) -> Result<MaterializeReport, OverlayDeliveryError> {
        let definition = self.load(id).await?;
        if self.inner.kinds.get(&definition.kind_id).is_none() {
            return Err(OverlayDeliveryError::UnavailableOverlayKind {
                id: definition.id,
                kind_id: definition.kind_id,
            });
        }

        let report = self.write_files(&definition, samples).await?;
        self.inner.definitions.advance();
        self.reload_page(id).await;
        Ok(report)
    }

    pub async fn read_source(
        &self,
        id: &OverlayId,
        file: &str,
    ) -> Result<Option<String>, OverlayDeliveryError> {
        let root = self.root().await;
        let identity = id.as_str().to_owned();
        let name = file.to_owned();
        Ok(blocking(move || read_overlay_source(&root, &identity, &name)).await??)
    }

    async fn write_source(
        &self,
        id: &OverlayId,
        file: &str,
        body: String,
    ) -> Result<(), OverlayDeliveryError> {
        let root = self.root().await;
        let identity = id.as_str().to_owned();
        let name = file.to_owned();
        Ok(blocking(move || write_overlay_source(&root, &identity, &name, &body)).await??)
    }

    pub async fn write_override(
        &self,
        id: &OverlayId,
        file: &str,
        body: String,
    ) -> Result<bool, OverlayDeliveryError> {
        let Some(mut definition) = self.inner.repo.get(id).await? else {
            return Ok(false);
        };
        let newly_held = !definition.source_overrides.iter().any(|held| held == file);
        if newly_held {
            definition.source_overrides.push(file.to_owned());
            self.inner.repo.save(&definition).await?;
        }
        if let Err(error) = self.write_source(id, file, body).await {
            if newly_held {
                definition.source_overrides.retain(|held| held != file);
                if let Err(rollback) = self.inner.repo.save(&definition).await {
                    tracing::warn!(overlay = %id, error = %rollback, "source override left recorded after a failed write");
                }
            }
            return Err(error);
        }
        self.reload_page(id).await;
        Ok(true)
    }

    pub async fn revert_override(
        &self,
        id: &OverlayId,
        file: &str,
        samples: &dyn OverlaySampleSource,
    ) -> Result<Option<MaterializeReport>, OverlayDeliveryError> {
        let Some(mut definition) = self.inner.repo.get(id).await? else {
            return Ok(None);
        };
        definition.source_overrides.retain(|held| held != file);
        self.inner.repo.save(&definition).await?;
        self.materialize(id, samples).await.map(Some)
    }

    pub async fn change_look(
        &self,
        id: &OverlayId,
        kind_id: String,
        config: OverlayConfig,
        config_schema_version: u32,
    ) -> Result<bool, OverlayDeliveryError> {
        let Some(mut definition) = self.inner.repo.get(id).await? else {
            return Ok(false);
        };
        definition.kind_id = kind_id;
        definition.config = config;
        definition.config_schema_version = config_schema_version;
        self.save(&definition).await?;
        Ok(true)
    }

    pub async fn discard_assets(&self, id: &OverlayId) -> Result<bool, OverlayDeliveryError> {
        if let Err(error) = self.release_media(id).await {
            tracing::warn!(overlay = %id, %error, "overlay media references not released");
        }
        self.remove_folder(id).await
    }

    pub async fn release_media(&self, id: &OverlayId) -> Result<u64, OverlayDeliveryError> {
        let Some(library) = &self.inner.media else {
            return Ok(0);
        };
        Ok(library.release(id).await?)
    }

    pub async fn remove_folder(&self, id: &OverlayId) -> Result<bool, OverlayDeliveryError> {
        let root = self.root().await;
        let identity = id.as_str().to_owned();
        Ok(blocking(move || remove_overlay_directory(&root, &identity)).await??)
    }

    pub async fn delete(&self, id: &OverlayId) -> Result<bool, OverlayDeliveryError> {
        let removed = self.inner.repo.delete(id).await?;
        if removed {
            self.inner.definitions.advance();
            self.withdraw_shows(id);
            self.inner.show_media.keep_applied(id, None);
            self.inner.frames.revoke(id).await;
        }
        Ok(removed)
    }

    pub async fn save(&self, definition: &OverlayDefinition) -> Result<(), OverlayDeliveryError> {
        self.inner
            .kinds
            .validate_stored(&definition.kind_id, &definition.config)?;
        Ok(self.inner.repo.save(definition).await?)
    }

    pub async fn update_config(
        &self,
        id: &OverlayId,
        config: &OverlayConfig,
    ) -> Result<bool, OverlayDeliveryError> {
        let Some(definition) = self.inner.repo.get(id).await? else {
            return Ok(false);
        };
        self.inner
            .kinds
            .validate_stored(&definition.kind_id, config)?;
        let stored = self.inner.repo.update_config(id, config).await?;
        if stored {
            self.retain_panel_content(&definition, config).await?;
        }
        Ok(stored)
    }

    async fn retain_panel_content(
        &self,
        before: &OverlayDefinition,
        after: &OverlayConfig,
    ) -> Result<(), OverlayDeliveryError> {
        let Some(descriptor) = self.inner.kinds.get(&before.kind_id) else {
            return Ok(());
        };
        if !descriptor.panel_replaces_content(&before.config, after) {
            return Ok(());
        }
        let Some(content) = descriptor.opening_content(after) else {
            return Ok(());
        };
        let _lane = self.inner.lanes.enter(&before.id).await;
        self.inner
            .repo
            .set_retained_content(&before.id, &content)
            .await?;
        Ok(())
    }

    pub async fn rename(
        &self,
        id: &OverlayId,
        display_name: &str,
    ) -> Result<bool, OverlayDeliveryError> {
        Ok(self.inner.repo.rename(id, display_name).await?)
    }

    pub async fn set_enabled(
        &self,
        id: &OverlayId,
        enabled: bool,
    ) -> Result<bool, OverlayDeliveryError> {
        let changed = self.inner.repo.set_enabled(id, enabled).await?;
        if changed {
            self.inner.definitions.advance();
        }
        if changed && !enabled {
            self.withdraw_shows(id);
            self.inner.frames.revoke(id).await;
        }
        Ok(changed)
    }

    pub async fn reload_page(&self, id: &OverlayId) {
        self.inner.frames.deliver_reload(id).await;
    }

    pub async fn remove_chat_rows(&self, removal: &RowRemoval) {
        let definitions = match self.inner.repo.list().await {
            Ok(definitions) => definitions,
            Err(error) => {
                tracing::warn!(%error, "overlays unreadable; chat removal not pushed");
                return;
            }
        };
        for definition in definitions
            .iter()
            .filter(|definition| definition.enabled && definition.kind_id == CHAT_KIND_ID)
        {
            self.inner
                .frames
                .deliver_removal(&definition.id, removal)
                .await;
        }
    }

    pub async fn clear_platform_chat_rows(&self, platform: PlatformId) {
        self.remove_chat_rows(&RowRemoval {
            platform,
            scope: RowRemovalScope::Platform,
        })
        .await;
    }

    pub async fn receivers(&self, id: &OverlayId) -> OverlayReceivers {
        self.inner.frames.receivers(id).await
    }

    pub async fn deliver_audio(
        &self,
        id: &OverlayId,
        content: OverlayConfig,
    ) -> Result<OverlayDelivery, OverlayDeliveryError> {
        let definition = self.load(id).await?;
        Ok(self.send(&definition.id, &content, None).await)
    }

    pub async fn send_to(
        &self,
        id: &OverlayId,
        supplied: &OverlayConfig,
        args: &ArgStack,
        options: OverlaySendOptions,
    ) -> Result<OverlayDispatch, OverlayDeliveryError> {
        self.dispatch(id, supplied, args, options, ContentRetention::Retain)
            .await
    }

    pub async fn preview_send(
        &self,
        id: &OverlayId,
        supplied: &OverlayConfig,
        args: &ArgStack,
        options: OverlaySendOptions,
    ) -> Result<OverlayDispatch, OverlayDeliveryError> {
        self.dispatch(
            id,
            supplied,
            args,
            options,
            ContentRetention::RestoreAfterHold,
        )
        .await
    }

    async fn dispatch(
        &self,
        id: &OverlayId,
        supplied: &OverlayConfig,
        args: &ArgStack,
        options: OverlaySendOptions,
        retention: ContentRetention,
    ) -> Result<OverlayDispatch, OverlayDeliveryError> {
        let OverlaySendOptions {
            duration_ms,
            caused_by,
        } = options;
        let definition = self.load(id).await?;
        let Some(descriptor) = self.inner.kinds.get(&definition.kind_id) else {
            return Err(OverlayDeliveryError::UnavailableOverlayKind {
                id: definition.id,
                kind_id: definition.kind_id,
            });
        };
        if latest_binding(descriptor, &definition.config).is_some() {
            return Err(OverlayDeliveryError::SlotBound(definition.id));
        }
        let mut content = delivered_content(descriptor, supplied, args);
        if descriptor.withholds(&definition.config, &content, args) {
            return Ok(OverlayDispatch::Withheld);
        }
        settle_row_platform(descriptor, &mut content);
        if let Some(slot) = settle_chat_avatar(descriptor, &definition.config, &mut content) {
            self.fill_avatar(slot, &mut content);
        }
        settle_badge_images(descriptor, &mut content, args);
        let emotes = &self.inner.emotes;
        settle_message_parts(
            descriptor,
            &definition.config,
            &mut content,
            args,
            &|code| emotes.image(PlatformId::Twitch, code),
        );
        let speech = take_speech(descriptor, &definition.config, &mut content)
            .filter(|_| self.inner.speaker.is_some())
            .map(|program| ShowSpeech {
                text: program.text,
                voice: program.voice,
                overlay: definition.id.as_str().to_owned(),
                show: Ulid::generate().to_string(),
                origin: SpeechOrigin::from_args(args, caused_by),
            });
        let speech =
            speech.and_then(|speech| self.with_installed_voice(&definition, speech, caused_by));
        let picked_media = show_media_overrides(descriptor, supplied, args);
        let media_lease = self
            .place_show_media(&definition.id, &picked_media, &mut content)
            .await;
        let Some(timing) = show_timing(descriptor, &definition.config, duration_ms) else {
            let disposition = descriptor.delivery_disposition();
            let delivery = if retention == ContentRetention::RestoreAfterHold
                && disposition.retains_last_content()
            {
                self.show_preview(&definition.id, &content, duration_ms)
                    .await
            } else {
                self.push(&definition.id, disposition, &content, duration_ms)
                    .await?
            };
            self.inner
                .show_media
                .keep_applied(&definition.id, media_lease);
            if let Some(speech) = speech {
                self.speak_unheld(speech);
            }
            return Ok(OverlayDispatch::Applied(delivery));
        };

        if let Some(speech) = &speech {
            content = joined_to_show(content, &speech.show);
        }
        let ceiling_ms = u64::try_from(SHOW_CEILING.as_millis()).unwrap_or(u64::MAX);
        let show = Show {
            content: content_json(&content),
            duration_ms: duration_ms.map(|ms| ms.min(ceiling_ms)),
            window: timing.window.min(SHOW_CEILING),
            exit_tail: timing.exit_tail,
            speech,
            media: media_lease,
        };
        self.inner
            .shows
            .enqueue(&definition.id, show)
            .map(OverlayDispatch::Queued)
            .map_err(|QueueFull| OverlayDeliveryError::ShowQueueFull {
                id: definition.id,
                capacity: SHOW_QUEUE_CAPACITY,
            })
    }

    async fn place_show_media(
        &self,
        id: &OverlayId,
        picked: &OverlayConfig,
        content: &mut OverlayConfig,
    ) -> Option<ShowMediaLease> {
        if picked.is_empty() {
            return None;
        }
        let Some(library) = &self.inner.media else {
            tracing::warn!(overlay = %id, "show media skipped; the media library is not available");
            return None;
        };
        let pass = library.resolve(picked).await;
        for issue in &pass.media.issues {
            tracing::warn!(overlay = %id, slot = issue.key(), ?issue, "show media did not resolve; the overlay keeps its own");
        }
        let resolved = pass.media.resolved;
        if resolved.is_empty() {
            return None;
        }
        let placed: Vec<(&'static str, String)> = resolved
            .iter()
            .filter_map(|media| Some((show_media_key(media.key())?, show_media_page_path(media))))
            .collect();
        let root = self.root().await;
        let identity = id.as_str().to_owned();
        let holds = self.inner.show_media.clone();
        let written = blocking(move || holds.place(root, identity, &resolved))
            .await
            .and_then(|written| written.map_err(OverlayDeliveryError::from));
        match written {
            Ok(Some(lease)) => {
                for (key, path) in placed {
                    content.insert(key.to_owned(), Variant::String(path));
                }
                Some(lease)
            }
            Ok(None) => {
                tracing::debug!(overlay = %id, "show media skipped; the overlay has no folder yet");
                None
            }
            Err(error) => {
                tracing::warn!(overlay = %id, %error, "show media could not be written; the overlay keeps its own");
                None
            }
        }
    }

    fn fill_avatar(&self, slot: forge_overlay::ChatAvatarSlot, content: &mut OverlayConfig) {
        let avatars = &self.inner.avatars;
        match avatars.known(&slot) {
            KnownAvatar::Image(url) => RowAvatar { slot, url }.fill(content),
            KnownAvatar::NoImage => {}
            KnownAvatar::Unknown => {
                let platform = slot.platform;
                if avatars.ask(slot) {
                    avatars.spawn_drain(
                        platform,
                        Arc::clone(&self.inner.repo),
                        Arc::clone(&self.inner.frames),
                        &self.inner.tasks,
                    );
                }
            }
        }
    }

    fn with_installed_voice(
        &self,
        definition: &OverlayDefinition,
        speech: ShowSpeech,
        caused_by: Option<EventId>,
    ) -> Option<ShowSpeech> {
        let (Some(voice), Some(speaker)) = (speech.voice.as_deref(), self.inner.speaker.as_ref())
        else {
            return Some(speech);
        };
        let Err(error) = speaker.check_voice(voice) else {
            return Some(speech);
        };
        tracing::info!(
            overlay = %definition.id,
            reason = %error.code(),
            "show speech skipped; the show is shown without it"
        );
        let payload = json!({
            OVERLAY_ID_KEY: definition.id.as_str(),
            OVERLAY_NAME_KEY: definition.display_name,
            SPEECH_FAILURE_VOICE_KEY: voice,
            SPEECH_FAILURE_ERROR_KEY: error.code().to_string(),
            SPEECH_FAILURE_MESSAGE_KEY: error,
        });
        let mut event = match caused_by {
            Some(parent) => Event::child_of(
                EventSource::Core,
                OVERLAY_SPEECH_FAILED_KIND,
                payload,
                parent,
            ),
            None => Event::new(EventSource::Core, OVERLAY_SPEECH_FAILED_KIND, payload),
        };
        event.severity = EventSeverity::Failure;
        self.inner.bus.publish(event);
        None
    }

    fn speak_unheld(&self, speech: ShowSpeech) {
        let Some(speaker) = self.inner.speaker.clone() else {
            return;
        };
        self.inner.tasks.spawn_until_stopped(async move {
            let overlay = speech.overlay.clone();
            if let Err(e) = speaker
                .speak_for_show(speech, CancelSignal::new(), SpeechStartSignal::new())
                .await
            {
                tracing::info!(overlay = %overlay, reason = %e.code(), "overlay speech did not play in full");
            }
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_shows(&self, id: &OverlayId) -> usize {
        self.inner.shows.depth(id)
    }

    pub fn watch_pending_shows(&self, id: &OverlayId) -> ShowDepthWatch {
        self.inner.shows.watch_depth(id)
    }

    pub fn clear_shows(&self, id: &OverlayId) -> usize {
        self.inner.shows.drop_pending(id, ShowEnd::Cleared)
    }

    fn withdraw_shows(&self, id: &OverlayId) {
        let withdrawn = self.inner.shows.drop_pending(id, ShowEnd::Withdrawn);
        if withdrawn > 0 {
            tracing::info!(overlay = %id, withdrawn, "queued overlay shows dropped with their overlay");
        }
    }

    pub async fn test_fire_sample(
        &self,
        id: &OverlayId,
        sample: &OverlayConfig,
        samples: &dyn OverlaySampleSource,
    ) -> Result<TestFire, OverlayDeliveryError> {
        let definition = self.load(id).await?;
        let Some(descriptor) = self.inner.kinds.get(&definition.kind_id) else {
            return Err(OverlayDeliveryError::UnavailableOverlayKind {
                id: definition.id,
                kind_id: definition.kind_id,
            });
        };

        let context = samples.sample(&definition.id).await;
        let content = sample_content_from(descriptor, &definition.config, sample, &context);
        let disposition = descriptor.delivery_disposition();
        self.inner.bus.record(Event::new(
            EventSource::Core,
            OVERLAY_TEST_FIRE_KIND,
            json!({ OVERLAY_ID_KEY: definition.id.as_str() }),
        ));

        if latest_binding(descriptor, &definition.config).is_some()
            || disposition.retains_last_content()
        {
            let delivery = self.show_preview(&definition.id, &content, None).await;
            return Ok(TestFire { content, delivery });
        }

        let delivery = self
            .push(&definition.id, disposition, &content, None)
            .await?;

        Ok(TestFire { content, delivery })
    }

    async fn show_preview(
        &self,
        id: &OverlayId,
        content: &OverlayConfig,
        duration_ms: Option<u64>,
    ) -> OverlayDelivery {
        let delivery = {
            let _lane = self.inner.lanes.enter(id).await;
            self.send(id, content, duration_ms).await
        };
        self.restore_after_preview(id.clone());
        delivery
    }

    fn restore_after_preview(&self, id: OverlayId) {
        let handle = self.clone();
        self.inner.tasks.spawn_until_stopped(async move {
            tokio::time::sleep(PREVIEW_HOLD).await;
            if let Err(error) = handle.replay_retained(&id, None).await {
                tracing::warn!(overlay = %id, %error, "shown content did not return after a preview");
            }
        });
    }

    pub async fn refresh_latest(&self, slot: Option<&str>) {
        let definitions = match self.inner.repo.list().await {
            Ok(definitions) => definitions,
            Err(error) => {
                tracing::warn!(%error, "overlays unreadable; latest values not pushed");
                return;
            }
        };
        for definition in definitions.iter().filter(|definition| definition.enabled) {
            let Some(descriptor) = self.inner.kinds.get(&definition.kind_id) else {
                continue;
            };
            let Some(binding) = latest_binding(descriptor, &definition.config) else {
                continue;
            };
            if slot.is_some_and(|changed| changed != binding.slot) {
                continue;
            }
            let _lane = self.inner.lanes.enter(&definition.id).await;
            if let Some(content) = self.live_latest_content(definition, descriptor) {
                self.send(&definition.id, &content, None).await;
            }
        }
    }

    fn live_latest_content(
        &self,
        definition: &OverlayDefinition,
        descriptor: &dyn OverlayKindDescriptor,
    ) -> Option<OverlayConfig> {
        let binding = latest_binding(descriptor, &definition.config)?;
        let value = self
            .inner
            .latest
            .as_ref()
            .and_then(|reader| reader.latest(&binding.slot, binding.scope()));
        Some(latest_content(
            descriptor,
            &definition.config,
            value.as_ref(),
            self.inner.date_names.language(),
        ))
    }

    async fn replay_retained(
        &self,
        id: &OverlayId,
        page: Option<OverlayPage>,
    ) -> Result<(), OverlayDeliveryError> {
        let _lane = self.inner.lanes.enter(id).await;
        let definition = self.load(id).await?;
        let Some(descriptor) = self.inner.kinds.get(&definition.kind_id) else {
            return Ok(());
        };
        if let Some(content) = self.live_latest_content(&definition, descriptor) {
            self.replay(id, page, &content).await;
            return Ok(());
        }
        if !descriptor.delivery_disposition().retains_last_content() {
            return Ok(());
        }
        let retained = self.inner.repo.get_retained_content(id).await?;
        let Some(content) = retained.or_else(|| descriptor.opening_content(&definition.config))
        else {
            return Ok(());
        };
        self.replay(id, page, &content).await;
        Ok(())
    }

    async fn replay(&self, id: &OverlayId, page: Option<OverlayPage>, content: &OverlayConfig) {
        match page {
            Some(page) => {
                self.inner
                    .frames
                    .deliver_content_to_page(id, page, content_json(content))
                    .await;
            }
            None => {
                self.send(id, content, None).await;
            }
        }
    }

    async fn push(
        &self,
        id: &OverlayId,
        disposition: DeliveryDisposition,
        content: &OverlayConfig,
        duration_ms: Option<u64>,
    ) -> Result<OverlayDelivery, OverlayDeliveryError> {
        if !disposition.retains_last_content() {
            return Ok(self.send(id, content, duration_ms).await);
        }
        let _lane = self.inner.lanes.enter(id).await;
        self.inner
            .repo
            .set_retained_content(id, &without_show_media(content))
            .await?;
        Ok(self.send(id, content, duration_ms).await)
    }

    async fn send(
        &self,
        id: &OverlayId,
        content: &OverlayConfig,
        duration_ms: Option<u64>,
    ) -> OverlayDelivery {
        self.inner
            .frames
            .deliver_content(id, content_json(content), duration_ms)
            .await
            .outcome()
    }

    async fn load(&self, id: &OverlayId) -> Result<OverlayDefinition, OverlayDeliveryError> {
        self.inner
            .repo
            .get(id)
            .await?
            .ok_or_else(|| OverlayDeliveryError::UnknownOverlay(id.clone()))
    }

    async fn write_files(
        &self,
        definition: &OverlayDefinition,
        samples: &dyn OverlaySampleSource,
    ) -> Result<MaterializeReport, OverlayDeliveryError> {
        let root = self.root().await;
        let instance = instance_of(
            definition,
            self.media_pass(definition).await,
            samples.sample(&definition.id).await,
        );
        let kinds = Arc::clone(&self.inner.kinds);
        let report = blocking(move || materialize_overlay(&root, &instance, &kinds)).await??;

        if !report.media_sweep_failures.is_empty() {
            tracing::warn!(
                overlay = %definition.id,
                paths = ?report.media_sweep_failures,
                "generated overlay media could not be swept"
            );
        }
        if !report.media_issues.is_empty() {
            tracing::warn!(
                overlay = %definition.id,
                issues = ?report.media_issues,
                "overlay media reference did not resolve; the page receives no file for it"
            );
        }

        let mut stamped = definition.clone();
        stamped.generator_version = GENERATOR_VERSION;
        if stamped != *definition {
            self.inner.repo.save(&stamped).await?;
        }

        Ok(report)
    }

    async fn media_pass(&self, definition: &OverlayDefinition) -> OverlayMedia {
        let config = match self
            .inner
            .kinds
            .effective_config(&definition.kind_id, &definition.config)
        {
            Ok(config) => config,
            Err(error) => {
                tracing::warn!(
                    overlay = %definition.id,
                    %error,
                    "overlay config defaults unavailable; resolving media from the stored config"
                );
                definition.config.clone()
            }
        };

        let Some(library) = &self.inner.media else {
            return unresolvable(&config).media;
        };

        let pass = library.resolve(&config).await;
        library.record(&definition.id, &pass).await;
        pass.media
    }
}

#[async_trait]
impl OverlayConnectListener for OverlayServiceHandle {
    async fn overlay_connected(&self, identity: &OverlayId, page: OverlayPage) {
        if let Err(error) = self.replay_retained(identity, Some(page)).await {
            tracing::warn!(overlay = %identity, %error, "retained overlay content did not replay");
        }
    }
}

pub(crate) fn content_json(content: &OverlayConfig) -> serde_json::Value {
    serde_json::Value::Object(
        content
            .iter()
            .map(|(key, value)| (key.clone(), value.to_plain_json()))
            .collect(),
    )
}

fn instance_of(
    definition: &OverlayDefinition,
    media: OverlayMedia,
    sample: SampleContext,
) -> OverlayInstance {
    OverlayInstance {
        id: definition.id.as_str().to_owned(),
        display_name: definition.display_name.clone(),
        kind_id: definition.kind_id.clone(),
        config: definition.config.clone(),
        source_overrides: definition.source_overrides.clone(),
        credential: Some(definition.credential.clone()),
        media,
        sample,
    }
}

async fn blocking<T, F>(work: F) -> Result<T, OverlayDeliveryError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| OverlayDeliveryError::FileWorkInterrupted)
}

#[cfg(test)]
mod tests {
    use forge_storage::MockOverlayRepo;
    use forge_storage::test_support::MemorySettings;

    use super::*;
    use forge_bus::NullEventLogRepo;

    const STAGE: &str = "stage-audio";

    struct CountingSink {
        identity: OverlayId,
        connected: OverlayReceivers,
    }

    #[async_trait]
    impl OverlayFrameSink for CountingSink {
        async fn deliver_content(
            &self,
            _: &OverlayId,
            _: serde_json::Value,
            _: Option<u64>,
        ) -> OverlayReceivers {
            unreachable!("counting the connected pages must never push a frame")
        }

        async fn deliver_reload(&self, _: &OverlayId) {
            unreachable!("counting the connected pages must never reload one")
        }

        async fn revoke(&self, _: &OverlayId) {
            unreachable!("counting the connected pages must never close one")
        }

        async fn receivers(&self, identity: &OverlayId) -> OverlayReceivers {
            if identity == &self.identity {
                self.connected
            } else {
                OverlayReceivers::default()
            }
        }
    }

    struct SilentSink;

    #[async_trait]
    impl OverlayFrameSink for SilentSink {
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

    fn handle_with(frames: Arc<dyn OverlayFrameSink>) -> OverlayServiceHandle {
        OverlayServiceHandle::new(OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: DateNamesHandle::default(),
            tasks: forge_net::TaskOwner::new(),
            repo: Arc::new(MockOverlayRepo::new()),
            settings: Arc::new(MemorySettings::new()),
            kinds: Arc::new(OverlayKindRegistry::new()),
            bus: EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
            frames,
            media: None,
            speaker: None,
            latest: None,
        })
    }

    #[tokio::test]
    async fn the_connected_page_count_comes_from_the_sink_for_the_identity_asked() {
        let connected = OverlayReceivers {
            sources: 2,
            preview_tabs: 1,
        };
        let handle = handle_with(Arc::new(CountingSink {
            identity: OverlayId::new(STAGE),
            connected,
        }));

        assert_eq!(handle.receivers(&OverlayId::new(STAGE)).await, connected);
        assert_eq!(
            handle.receivers(&OverlayId::new("alert-box")).await,
            OverlayReceivers::default(),
            "the handle asked the sink about an identity the caller never named"
        );
    }

    #[tokio::test]
    async fn no_pages_are_reported_when_the_sink_does_not_count_its_connections() {
        let handle = handle_with(Arc::new(SilentSink));

        assert_eq!(
            handle.receivers(&OverlayId::new(STAGE)).await,
            OverlayReceivers::default()
        );
    }

    #[derive(Default)]
    struct RevokeLog(std::sync::Mutex<Vec<OverlayId>>);

    impl RevokeLog {
        fn revoked(&self) -> Vec<OverlayId> {
            self.0.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl OverlayFrameSink for RevokeLog {
        async fn deliver_content(
            &self,
            _: &OverlayId,
            _: serde_json::Value,
            _: Option<u64>,
        ) -> OverlayReceivers {
            unreachable!("deleting an overlay must never push content")
        }

        async fn deliver_reload(&self, _: &OverlayId) {
            unreachable!("deleting an overlay must never reload a page")
        }

        async fn revoke(&self, identity: &OverlayId) {
            self.0.lock().unwrap().push(identity.clone());
        }
    }

    fn handle_deleting(
        outcome: fn() -> Result<bool, forge_storage::StorageError>,
        log: &Arc<RevokeLog>,
    ) -> OverlayServiceHandle {
        let mut repo = MockOverlayRepo::new();
        repo.expect_delete().times(1).returning(move |_| outcome());
        OverlayServiceHandle::new(OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: DateNamesHandle::default(),
            tasks: forge_net::TaskOwner::new(),
            repo: Arc::new(repo),
            settings: Arc::new(MemorySettings::new()),
            kinds: Arc::new(OverlayKindRegistry::new()),
            bus: EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
            frames: Arc::clone(log) as Arc<dyn OverlayFrameSink>,
            media: None,
            speaker: None,
            latest: None,
        })
    }

    #[tokio::test]
    async fn deleting_an_overlay_revokes_its_live_pages_exactly_once() {
        let log = Arc::new(RevokeLog::default());
        let handle = handle_deleting(|| Ok(true), &log);

        assert!(handle.delete(&OverlayId::new(STAGE)).await.unwrap());

        assert_eq!(log.revoked(), [OverlayId::new(STAGE)]);
    }

    #[tokio::test]
    async fn a_delete_that_removes_no_row_revokes_nothing() {
        for (case, outcome) in [
            (
                "an identity the store does not hold",
                (|| Ok(false)) as fn() -> Result<bool, forge_storage::StorageError>,
            ),
            ("a store that failed the delete", || {
                Err(forge_storage::StorageError::Connection {
                    reason: "overlay store offline".to_owned(),
                })
            }),
        ] {
            let log = Arc::new(RevokeLog::default());
            let handle = handle_deleting(outcome, &log);

            let result = handle.delete(&OverlayId::new(STAGE)).await;

            assert!(!matches!(result, Ok(true)), "{case} reported a removal");
            assert!(log.revoked().is_empty(), "{case} closed live pages");
        }
    }
}
