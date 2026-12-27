use forge_types::{OutputDevice, RecoverRwLock};
use std::sync::{Arc, RwLock};

use forge_storage::SettingDisclosure::{Presence, Verbatim};
use forge_storage::SettingPortability::{MachineLocal, Portable};
use forge_storage::settings::{FULL_LEVEL, SILENT_LEVEL};
use forge_storage::{
    Flag, Level, OptionalText, Setting, SettingSpec, SettingsRepo, StorageError, read_setting,
    write_setting,
};
use tokio::sync::watch;

const ENABLED: Setting<Flag> = Setting::new(
    "soundboard.enabled",
    Flag { default: true },
    Portable,
    Verbatim,
);

pub const OUTPUT_DEVICE: Setting<OptionalText> = Setting::new(
    "soundboard.output_device",
    OptionalText,
    MachineLocal,
    Presence,
);

pub(crate) const MASTER_VOLUME: Setting<Level> = Setting::new(
    "soundboard.master_volume",
    Level {
        default: FULL_LEVEL,
        min: SILENT_LEVEL,
        max: FULL_LEVEL,
    },
    Portable,
    Verbatim,
);

const ALSO_HEADPHONES: Setting<Flag> = Setting::new(
    "soundboard.also_headphones",
    Flag { default: false },
    Portable,
    Verbatim,
);

pub const SETTING_SPECS: &[SettingSpec] = &[
    ENABLED.spec(),
    OUTPUT_DEVICE.spec(),
    MASTER_VOLUME.spec(),
    ALSO_HEADPHONES.spec(),
];

#[derive(Debug, Clone, PartialEq)]
pub struct SoundboardSettings {
    pub enabled: bool,
    pub output_device_id: Option<String>,
    pub master_volume: f32,
    pub also_headphones: bool,
}

impl Default for SoundboardSettings {
    fn default() -> Self {
        Self {
            enabled: ENABLED.codec().default,
            output_device_id: None,
            master_volume: MASTER_VOLUME.codec().default,
            also_headphones: ALSO_HEADPHONES.codec().default,
        }
    }
}

impl SoundboardSettings {
    pub(crate) fn output_device(&self) -> OutputDevice {
        match &self.output_device_id {
            Some(id) => OutputDevice::ById { id: id.clone() },
            None => OutputDevice::Default,
        }
    }
}

#[derive(Clone)]
pub struct SoundboardSettingsHandle {
    current: Arc<RwLock<Arc<SoundboardSettings>>>,
    revision: Arc<watch::Sender<u64>>,
}

pub struct SoundboardSettingsChanges(watch::Receiver<u64>);

impl SoundboardSettingsChanges {
    pub async fn changed(&mut self) -> bool {
        self.0.changed().await.is_ok()
    }
}

impl SoundboardSettingsHandle {
    pub fn new(initial: SoundboardSettings) -> Self {
        let (revision, _) = watch::channel(0);
        Self {
            current: Arc::new(RwLock::new(Arc::new(initial))),
            revision: Arc::new(revision),
        }
    }

    pub fn load(&self) -> Arc<SoundboardSettings> {
        Arc::clone(&self.current.read_recover())
    }

    pub fn changes(&self) -> SoundboardSettingsChanges {
        SoundboardSettingsChanges(self.revision.subscribe())
    }

    pub(crate) fn update(
        &self,
        change: impl FnOnce(&mut SoundboardSettings),
    ) -> Arc<SoundboardSettings> {
        let next = {
            let mut guard = self.current.write_recover();
            let mut next = (**guard).clone();
            change(&mut next);
            let next = Arc::new(next);
            *guard = Arc::clone(&next);
            next
        };
        self.announce_change();
        next
    }

    fn announce_change(&self) {
        self.revision
            .send_modify(|revision| *revision = revision.wrapping_add(1));
    }
}

impl Default for SoundboardSettingsHandle {
    fn default() -> Self {
        Self::new(SoundboardSettings::default())
    }
}

async fn read_soundboard_settings(
    repo: &dyn SettingsRepo,
) -> Result<SoundboardSettings, StorageError> {
    Ok(SoundboardSettings {
        enabled: read_setting(repo, &ENABLED).await?,
        output_device_id: read_setting(repo, &OUTPUT_DEVICE).await?,
        master_volume: read_setting(repo, &MASTER_VOLUME).await?,
        also_headphones: read_setting(repo, &ALSO_HEADPHONES).await?,
    })
}

pub async fn load_soundboard_settings(repo: &dyn SettingsRepo) -> SoundboardSettings {
    read_soundboard_settings(repo)
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "soundboard settings cannot be read; the soundboard stays off");
            SoundboardSettings {
                enabled: false,
                ..SoundboardSettings::default()
            }
        })
}

pub async fn save_master_volume(repo: &dyn SettingsRepo, volume: f32) -> Result<(), StorageError> {
    write_setting(repo, &MASTER_VOLUME, &volume).await
}

pub async fn save_enabled(repo: &dyn SettingsRepo, enabled: bool) -> Result<(), StorageError> {
    write_setting(repo, &ENABLED, &enabled).await
}

pub async fn save_also_headphones(
    repo: &dyn SettingsRepo,
    enabled: bool,
) -> Result<(), StorageError> {
    write_setting(repo, &ALSO_HEADPHONES, &enabled).await
}

pub async fn save_output_device(
    repo: &dyn SettingsRepo,
    device_id: Option<String>,
) -> Result<(), StorageError> {
    write_setting(repo, &OUTPUT_DEVICE, &device_id).await
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_storage::test_support::MemorySettings;

    use super::*;

    fn golden_rows(store: &MemorySettings) -> BTreeMap<String, String> {
        store
            .rows()
            .into_iter()
            .map(|row| (row.key, row.value))
            .collect()
    }

    async fn save_every_setting(store: &MemorySettings) {
        save_enabled(store, false).await.unwrap();
        save_output_device(store, Some("hw:2,0".to_owned()))
            .await
            .unwrap();
        save_master_volume(store, 0.75).await.unwrap();
        save_also_headphones(store, true).await.unwrap();
    }

    async fn store_with_cleared_output_device() -> MemorySettings {
        let store = MemorySettings::new();
        save_output_device(&store, Some("hw:2,0".to_owned()))
            .await
            .unwrap();
        save_output_device(&store, None).await.unwrap();
        store
    }

    mod changes {
        use super::*;

        #[tokio::test]
        async fn update_wakes_listener_with_new_settings() {
            let handle = SoundboardSettingsHandle::default();
            let mut listener = handle.changes();

            handle.update(|settings| settings.master_volume = 0.25);

            assert!(listener.changed().await);
            assert_eq!(handle.load().master_volume, 0.25);
        }

        #[tokio::test]
        async fn end_when_every_handle_is_dropped() {
            let handle = SoundboardSettingsHandle::default();
            let mut listener = handle.changes();

            drop(handle);

            assert!(!listener.changed().await);
        }
    }

    mod save {
        use super::*;

        #[tokio::test]
        async fn writes_golden_strings() {
            let store = MemorySettings::new();

            save_every_setting(&store).await;

            assert_eq!(
                golden_rows(&store),
                BTreeMap::from(
                    [
                        ("soundboard.also_headphones", "true"),
                        ("soundboard.enabled", "false"),
                        ("soundboard.master_volume", "0.75"),
                        ("soundboard.output_device", "hw:2,0"),
                    ]
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                )
            );
        }

        #[tokio::test]
        async fn clearing_output_device_deletes_its_row() {
            let store = store_with_cleared_output_device().await;

            assert_eq!(golden_rows(&store), BTreeMap::new());
        }
    }

    mod load {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn reads_back_saved_settings() {
            let store = MemorySettings::new();
            save_every_setting(&store).await;

            assert_eq!(
                load_soundboard_settings(&store).await,
                SoundboardSettings {
                    enabled: false,
                    output_device_id: Some("hw:2,0".to_owned()),
                    master_volume: 0.75,
                    also_headphones: true,
                }
            );
        }

        #[tokio::test]
        async fn returns_default_device_when_output_device_cleared() {
            let store = store_with_cleared_output_device().await;

            assert_eq!(
                load_soundboard_settings(&store).await.output_device(),
                OutputDevice::Default
            );
        }

        #[tokio::test]
        async fn returns_defaults_with_soundboard_off_when_store_unreadable() {
            let store = MemorySettings::new();
            store.seed(&ENABLED, &true).unwrap();
            store.fail_reads(true);

            assert_eq!(
                load_soundboard_settings(&store).await,
                SoundboardSettings {
                    enabled: false,
                    ..SoundboardSettings::default()
                }
            );
        }

        #[rstest]
        #[case::enabled(ENABLED.name())]
        #[case::output_device(OUTPUT_DEVICE.name())]
        #[case::master_volume(MASTER_VOLUME.name())]
        #[case::also_headphones(ALSO_HEADPHONES.name())]
        #[tokio::test]
        async fn keeps_soundboard_off_when_one_key_unreadable(#[case] key: &str) {
            let store = MemorySettings::new();
            store.seed(&ENABLED, &true).unwrap();
            store.fail_reads_for(key);

            assert!(!load_soundboard_settings(&store).await.enabled);
        }
    }
}
