use std::collections::BTreeMap;

use forge_overlay::{ContentSchemaByIdentity, OverlayKindRegistry};
use forge_registry::InternalNamespace;
use forge_storage::settings::core_settings;
use forge_storage::{
    MediaBlobId, NewOverlay, OverlayConfig, OverlayDefinition, OverlayId, SettingRow, StorageError,
    StoreChange, setting_row, unique_overlay_id,
};
use forge_types::ClipId;

use crate::documents::apply::{
    ClipTarget, MediaIntake, clip_changes, overlay_media_retains, remapped_media, script_changes,
    staged_source,
};
use crate::documents::convert::{action_of, queue_of, trigger_of};
use crate::documents::model::{ClipSourceDocument, OverlayDocument};
use crate::documents::overlay_content_backfill::{
    OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION, OverlayFallbacks, backfill_overlay_content,
    overlay_content_fallbacks,
};
use crate::documents::overlay_files::{place_overlay_files, rewrite_overlay_media};
use crate::error::TransferError;
use crate::setup::documents::ID_KEYED_ALIASES_DOCUMENTS_VERSION;
use crate::setup::import_apply::{SetupImport, SetupLivePart, SkippedSetting};

const TTS_SETTINGS: [&str; 3] = [
    core_settings::TTS_DISABLED_ENGINES.name(),
    core_settings::TTS_SYNTHESIS_DEFAULTS.name(),
    core_settings::TTS_MASTER_VOLUME.name(),
];

impl<'a> SetupImport<'_, 'a> {
    async fn store_staged(
        &mut self,
        setup_path: &str,
        label: &str,
    ) -> Result<MediaBlobId, TransferError> {
        let source = staged_source(self.staged.file(setup_path), setup_path)?;
        let blob = MediaIntake {
            provider: self.provider,
            known_media: &mut self.known_media,
            undo: &mut self.journal,
        }
        .store(source, label)
        .await?;
        self.carried_media.insert(blob.clone());
        Ok(blob)
    }

    pub(super) async fn write_media(&mut self) -> Result<(), TransferError> {
        let staged = self.staged;
        for media in &staged.documents().configuration.media {
            let blob = self.store_staged(&media.file, &media.label).await?;
            if blob.as_str() != media.id {
                self.remap.insert(
                    InternalNamespace::ManagedMedia,
                    media.id.clone(),
                    blob.as_str(),
                );
            }
        }
        Ok(())
    }

    pub(super) fn write_queues(&mut self) {
        let staged = self.staged;
        for document in &staged.documents().configuration.queues {
            let queue = queue_of(document);
            match self.inventory.configuration.queues.get(&queue.id) {
                None => self.queues.added.push(queue.clone()),
                Some(local) if *local != queue => self.queues.changed.push(queue.clone()),
                Some(_) => {}
            }
            self.changes.push(StoreChange::SaveQueue(queue));
            self.refresh.insert(SetupLivePart::Queues);
        }
    }

    pub(super) fn write_scripts(&mut self) {
        let staged = self.staged;
        for document in &staged.documents().configuration.scripts {
            let previous = self.inventory.configuration.stored_script(document.id);
            self.changes.extend(script_changes(
                document,
                document.id,
                &document.name,
                previous,
            ));
            self.refresh.insert(SetupLivePart::Scripts);
        }
    }

    pub(super) fn write_globals(&mut self) {
        let staged = self.staged;
        let documents = staged.documents();
        for document in &documents.configuration.globals {
            let value = documents
                .global_values
                .get(&document.name)
                .cloned()
                .unwrap_or_else(|| document.default_value.clone());
            self.changes.push(StoreChange::SetGlobal {
                name: document.name.clone(),
                value,
                persisted: document.persisted,
            });
        }
    }

    pub(super) async fn write_clips(&mut self) -> Result<(), TransferError> {
        let staged = self.staged;
        let documents = staged.documents();
        let hotkeys: BTreeMap<ClipId, &str> = documents
            .clip_hotkeys
            .iter()
            .map(|binding| (binding.clip_id, binding.hotkey.as_str()))
            .collect();
        for document in &documents.configuration.clips {
            let blob = match &document.source {
                ClipSourceDocument::Media { media_id } => {
                    Some(remapped_media(&self.remap, media_id)?)
                }
                ClipSourceDocument::File { file, label } => {
                    Some(self.store_staged(file, label).await?)
                }
                ClipSourceDocument::Missing => None,
            };
            let previous = self
                .inventory
                .configuration
                .clips
                .get(&document.id)
                .cloned();
            let changes = clip_changes(
                self.provider,
                document,
                ClipTarget {
                    id: document.id,
                    name: &document.name,
                    previous: previous.as_ref(),
                    hotkey: hotkeys.get(&document.id).map(|hotkey| (*hotkey).to_owned()),
                },
                blob,
            )
            .await?;
            self.changes.extend(changes);
            self.refresh.insert(SetupLivePart::Hotkeys);
        }
        Ok(())
    }

    pub(super) async fn write_overlays(&mut self) -> Result<(), TransferError> {
        let staged = self.staged;
        for document in &staged.documents().configuration.overlays {
            let mut config = document.config.clone();
            rewrite_overlay_media(&mut config, &self.remap);
            let local = self
                .inventory
                .configuration
                .overlays
                .get(&OverlayId::new(document.id.as_str()))
                .cloned();
            let id = match local {
                Some(local) => {
                    let id = local.id.clone();
                    self.changes
                        .push(StoreChange::SaveOverlay(Box::new(replaced_overlay(
                            local, document, &config,
                        ))));
                    id
                }
                None => {
                    let id = self.mint_overlay_id(&document.display_name);
                    self.changes
                        .push(StoreChange::CreateOverlay(Box::new(NewOverlay {
                            id: id.clone(),
                            display_name: document.display_name.clone(),
                            kind_id: document.kind_id.clone(),
                            enabled: document.enabled,
                            position: Some(document.position),
                            config: config.clone(),
                            config_schema_version: document.config_schema_version,
                            source_overrides: document.source_overrides.clone(),
                        })));
                    id
                }
            };
            if id.as_str() != document.id {
                self.remap
                    .insert(InternalNamespace::Overlay, document.id.clone(), id.as_str());
            }
            place_overlay_files(
                &self.overlay_root,
                &id,
                &document.files,
                |file| staged.file(file),
                &mut self.journal,
            )
            .await?;
            self.changes
                .extend(overlay_media_retains(&config, &id, &self.known_media));
            self.refresh.insert(SetupLivePart::Overlays);
        }
        Ok(())
    }

    fn mint_overlay_id(&mut self, display_name: &str) -> OverlayId {
        let id = unique_overlay_id(display_name, |candidate| {
            self.inventory
                .configuration
                .overlays
                .contains_key(candidate)
                || self.minted_overlays.contains(candidate)
        });
        self.minted_overlays.insert(id.clone());
        id
    }

    fn backfill_fallbacks(&self) -> Option<OverlayFallbacks> {
        if self.staged.manifest().schema_version >= OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION {
            return None;
        }
        let stored = self
            .inventory
            .configuration
            .overlays
            .values()
            .map(|overlay| {
                (
                    overlay.id.as_str(),
                    overlay.kind_id.as_str(),
                    &overlay.config,
                )
            });
        let carried = self
            .staged
            .documents()
            .configuration
            .overlays
            .iter()
            .map(|overlay| {
                (
                    overlay.id.as_str(),
                    overlay.kind_id.as_str(),
                    &overlay.config,
                )
            });
        Some(overlay_content_fallbacks(
            self.registries.overlays,
            stored.chain(carried),
        ))
    }

    fn staged_content_schema(&self) -> ContentSchemaByIdentity<&'a OverlayKindRegistry> {
        let staged = self.staged;
        self.registries.content_schema(
            staged
                .documents()
                .configuration
                .overlays
                .iter()
                .map(|overlay| (overlay.id.as_str(), overlay.kind_id.as_str())),
        )
    }

    pub(super) fn write_triggers(&mut self) {
        let staged = self.staged;
        let schema = self.staged_content_schema();
        let catalog = self.registries.catalog(&schema);
        for document in &staged.documents().configuration.triggers {
            let mut trigger = trigger_of(document);
            catalog.rewrite_trigger_instance(&mut trigger, &self.remap);
            self.changes
                .push(StoreChange::SaveTrigger(Box::new(trigger)));
            self.refresh.insert(SetupLivePart::Hotkeys);
        }
    }

    pub(super) fn write_actions(&mut self) -> Result<(), TransferError> {
        let queues = self.setup_queue_ids();
        let staged = self.staged;
        let schema = self.staged_content_schema();
        let catalog = self.registries.catalog(&schema);
        let fallbacks = self.backfill_fallbacks();
        for document in &staged.documents().configuration.actions {
            let mut action = action_of(document);
            if let Some(fallbacks) = &fallbacks {
                backfill_overlay_content(&mut action.sub_actions, fallbacks);
            }
            catalog
                .rewrite_action(&mut action, &self.remap)
                .map_err(TransferError::damaged)?;
            if !queues.contains(&action.queue_id) {
                return Err(TransferError::damaged(format!(
                    "action '{}' refers to a queue the setup does not carry",
                    action.name
                )));
            }
            let created = self
                .inventory
                .configuration
                .stored_action(&action.id)
                .is_none();
            let id = action.id;
            self.changes.push(StoreChange::SaveAction(Box::new(action)));
            if created {
                self.changes.push(StoreChange::RestoreAction(id));
            }
        }
        Ok(())
    }

    pub(super) fn link_triggers(&mut self) {
        let carried = self.setup_trigger_ids();
        let staged = self.staged;
        for document in &staged.documents().configuration.actions {
            let linked = document
                .trigger_ids
                .iter()
                .filter(|trigger| carried.contains(*trigger));
            for trigger in linked {
                self.changes.push(StoreChange::LinkTrigger {
                    action: document.id,
                    trigger: *trigger,
                });
                self.refresh.insert(SetupLivePart::Hotkeys);
            }
        }
    }

    pub(super) fn write_tts(&mut self) {
        let tts = &self.staged.documents().tts;
        self.changes.push(StoreChange::SetPipelineSettings(Box::new(
            tts.pipeline.clone(),
        )));
        self.changes
            .push(StoreChange::ReplaceFilterRules(tts.filter_rules.clone()));
        self.refresh.insert(SetupLivePart::Tts);
    }

    pub(super) fn write_voices(&mut self) -> Result<(), StorageError> {
        let documents = self.staged.documents();
        let voices = &documents.voices;
        let aliases_keyed_by_id = documents.version >= ID_KEYED_ALIASES_DOCUMENTS_VERSION;
        for alias in &voices.aliases {
            let alias = Box::new(alias.clone());
            self.changes.push(if aliases_keyed_by_id {
                StoreChange::UpsertIdKeyedVoiceAlias(alias)
            } else {
                StoreChange::UpsertVoiceAlias(alias)
            });
        }
        self.changes.push(StoreChange::PutSetting(setting_row(
            &core_settings::VOICE_ASSIGNMENT_STRATEGY,
            &voices.strategy,
        )?));
        self.changes.push(StoreChange::SetIgnoreProfile(Box::new(
            voices.ignore_profile.clone(),
        )));
        self.refresh.insert(SetupLivePart::Tts);
        Ok(())
    }

    fn admit_incoming_settings(&self) -> (BTreeMap<String, SettingRow>, Vec<SkippedSetting>) {
        let mut admitted = BTreeMap::new();
        let mut skipped = Vec::new();
        for (key, value) in &self.staged.documents().settings {
            let value = if key == core_settings::AUDIO_OVERLAY_ID.name() {
                self.remap
                    .get(InternalNamespace::Overlay, value)
                    .unwrap_or(value)
            } else {
                value.as_str()
            };
            match self.settings_catalog.admit(key, value) {
                Ok(row) => {
                    admitted.insert(key.clone(), row);
                }
                Err(reason) => skipped.push(SkippedSetting {
                    key: key.clone(),
                    reason,
                }),
            }
        }
        (admitted, skipped)
    }

    pub(super) fn write_settings(&mut self) {
        let (incoming, skipped) = self.admit_incoming_settings();
        self.skipped_settings = skipped;
        let local = self.inventory.portable_settings.clone();
        for (key, row) in &incoming {
            if local
                .get(key)
                .is_some_and(|local_row| local_row.value() == row.value())
            {
                continue;
            }
            self.changes.push(StoreChange::PutSetting(row.clone()));
            self.note_setting_change(key);
        }
        let carried = &self.staged.documents().settings;
        for (key, row) in local {
            if carried.contains_key(&key) {
                continue;
            }
            self.changes.push(StoreChange::DeleteSetting(row));
            self.note_setting_change(&key);
        }
    }

    fn note_setting_change(&mut self, key: &str) {
        self.settings_changed = true;
        if self
            .hotkey_settings
            .iter()
            .any(|spec| spec.key.name() == key)
        {
            self.refresh.insert(SetupLivePart::Hotkeys);
        }
        if TTS_SETTINGS.contains(&key) || key.starts_with(core_settings::TTS_ENGINE_PARAMS.prefix())
        {
            self.refresh.insert(SetupLivePart::Tts);
        }
    }
}

fn replaced_overlay(
    mut definition: OverlayDefinition,
    document: &OverlayDocument,
    config: &OverlayConfig,
) -> OverlayDefinition {
    definition.display_name = document.display_name.clone();
    definition.kind_id = document.kind_id.clone();
    definition.enabled = document.enabled;
    definition.position = document.position;
    definition.config = config.clone();
    definition.config_schema_version = document.config_schema_version;
    definition.source_overrides = document.source_overrides.clone();
    definition
}
