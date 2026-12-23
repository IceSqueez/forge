use std::sync::Arc;

use crate::app::runtime_handles::RuntimeHandles;
use crate::data_flows::pack_import_live::SetupLiveHandles;
use crate::data_flows::pack_services::PackServices;
use crate::preferences::settings::{SettingsAudioLaunch, SettingsLaunch, SettingsServices};

pub(super) fn pack_services(handles: &RuntimeHandles) -> PackServices {
    PackServices {
        backend: Arc::clone(&handles.backend),
        settings_catalog: Arc::clone(&handles.settings_catalog),
        sub_actions: Arc::clone(&handles.automation.sub_action_registry),
        triggers: Arc::clone(&handles.automation.trigger_registry),
        overlay_kinds: Arc::clone(&handles.overlays.kinds),
        overlays: handles.overlays.service.clone(),
        overlay_samples: Arc::clone(&handles.overlays.samples),
        scheduler: handles.automation.scheduler.clone(),
        scripts: Arc::clone(&handles.automation.script_catalog),
        database_schema: crate::app::boot::database_file_schema(),
        rt_handle: handles.rt_handle.clone(),
    }
}

pub(super) fn setup_live_handles(handles: &RuntimeHandles) -> SetupLiveHandles {
    SetupLiveHandles {
        hotkeys: Some(handles.integrations.hotkey_reconciler.clone()),
        speak: handles.speech.speak.clone(),
        pipeline_config: handles.speech.pipeline_config.clone(),
        bot_accounts: Some(handles.automation.bot_accounts.clone()),
    }
}

pub(super) fn settings_launch(handles: &RuntimeHandles) -> SettingsLaunch {
    SettingsLaunch {
        services: SettingsServices {
            backend: Arc::clone(&handles.backend),
            rt_handle: handles.rt_handle.clone(),
            stay_awake: handles.stay_awake.clone(),
            anonymous_donor: handles.anonymous_donor.clone(),
            date_names: handles.date_names.clone(),
            install_language: crate::app::i18n::install_process_language,
        },
        audio: SettingsAudioLaunch {
            backend: Arc::clone(&handles.backend),
            rt_handle: handles.rt_handle.clone(),
            speech_output: Arc::clone(&handles.speech.speech_output),
            overlays: handles.overlays.service.clone(),
            audio_router: Arc::clone(&handles.audio.audio_router),
            server_available: handles.server.is_some(),
            voice_gate: Arc::clone(&handles.speech.voice_gate),
        },
        log_tail: handles.log_tail.clone(),
        server: handles.server.clone(),
        overlays: handles.overlays.service.clone(),
        overlay_samples: Arc::clone(&handles.overlays.samples),
        hotkey_client: handles.integrations.hotkey_client.clone(),
        notification_policy: handles.core.notification_policy.clone(),
        scheduled_backups: handles.core.scheduled_backups.clone(),
        transfer_exclusivity: handles.core.transfer_exclusivity.clone(),
        chat_history_retention: handles.core.chat_history_retention.clone(),
        builtins: handles.integrations.builtins.clone(),
        boot_warnings: handles.boot_warnings.clone(),
    }
}
