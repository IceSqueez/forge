use forge_storage::{SettingSpec, SettingsCatalog};

use crate::app::first_run::FIRST_RUN_COMPLETED;
use crate::app::window_placement::WINDOW_PLACEMENT;
use crate::automation::midi_screen::MIDI_KNOWN_DEVICES;
use crate::automation::shortcut_overrides::KEYBOARD_SHORTCUTS;
use crate::data_flows::scheduled_backup_notices::SCHEDULED_BACKUP_FAILURE_OS_NOTICE;
use crate::data_flows::update_leftover::LEFTOVER_INSTALL_NOTICED;
use crate::data_flows::update_report::ROLLED_BACK_VERSION;
use crate::preferences::settings::DENSITY;
use crate::ui_base::interface_zoom::INTERFACE_ZOOM;
use crate::ui_base::stay_awake::STAY_AWAKE;
use crate::ui_base::window_chrome::INTEGRATED_TITLEBAR;
use forge_donatello::DONATELLO_POLL_INTERVAL_SECS;
use forge_host::audio_routes::{CLIPS_ROUTE, SPEECH_ROUTE};
use forge_obs::{OBS_AUTO_RECONNECT, OBS_CONNECT_ON_LAUNCH};
use forge_vtube::{VTUBE_AUTO_RECONNECT, VTUBE_CONNECT_ON_LAUNCH};

const SETTING_SPECS: &[SettingSpec] = &[
    DENSITY.spec(),
    KEYBOARD_SHORTCUTS.spec(),
    SPEECH_ROUTE.spec(),
    CLIPS_ROUTE.spec(),
    FIRST_RUN_COMPLETED.spec(),
    STAY_AWAKE.spec(),
    INTEGRATED_TITLEBAR.spec(),
    INTERFACE_ZOOM.spec(),
    WINDOW_PLACEMENT.spec(),
    ROLLED_BACK_VERSION.spec(),
    LEFTOVER_INSTALL_NOTICED.spec(),
    OBS_AUTO_RECONNECT.spec(),
    OBS_CONNECT_ON_LAUNCH.spec(),
    VTUBE_AUTO_RECONNECT.spec(),
    VTUBE_CONNECT_ON_LAUNCH.spec(),
    MIDI_KNOWN_DEVICES.spec(),
    DONATELLO_POLL_INTERVAL_SECS.spec(),
    SCHEDULED_BACKUP_FAILURE_OS_NOTICE.spec(),
];

const OWNER_SPECS: &[&[SettingSpec]] = &[
    forge_script::settings::SETTING_SPECS,
    forge_soundboard::settings::SETTING_SPECS,
    forge_hotkey::SETTING_SPECS,
    forge_server::settings::SETTING_SPECS,
    forge_runtime::settings::SETTING_SPECS,
    SETTING_SPECS,
];

pub(crate) fn registered_settings_catalog() -> SettingsCatalog {
    let mut catalog = SettingsCatalog::core();
    for specs in OWNER_SPECS {
        if let Err(error) = catalog.register(specs) {
            tracing::error!(%error, "owner settings specs left unregistered");
        }
    }
    catalog
}
