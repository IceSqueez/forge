use std::sync::Arc;

use forge_audience_state::ChatHistoryRetentionHandle;
use forge_audio::DeviceSink;
use forge_bus::DateNamesHandle;
use forge_host::audio_router::AudioRouter;
use forge_host::boot_warnings::BootWarnings;
use forge_host::integrations::BuiltinRegistry;
use forge_host::voice_gate::VoiceGateOwner;
use forge_hotkey::HotkeyClient;
use forge_integration_lifecycle::NotificationPolicyHandle;
use forge_overlay_delivery::{OverlaySampleSource, OverlayServiceHandle};
use forge_server::ServerHandle;
use forge_storage::{DataProvider, Language};
use forge_transfer::{ScheduledBackupHandle, TransferExclusivity};
use forge_types::Shared;

use crate::diagnostics::log_tail::LogTail;
use crate::ui_base::stay_awake::StayAwakeSetting;

pub(crate) struct SettingsServices {
    pub(crate) backend: Arc<dyn DataProvider>,
    pub(crate) rt_handle: tokio::runtime::Handle,
    pub(crate) stay_awake: StayAwakeSetting,
    pub(crate) anonymous_donor: Shared<String>,
    pub(crate) date_names: DateNamesHandle,
    pub(crate) install_language: fn(Language),
}

pub(crate) struct SettingsAudioLaunch {
    pub(crate) backend: Arc<dyn DataProvider>,
    pub(crate) rt_handle: tokio::runtime::Handle,
    pub(crate) speech_output: Arc<DeviceSink>,
    pub(crate) overlays: OverlayServiceHandle,
    pub(crate) audio_router: Arc<AudioRouter>,
    pub(crate) server_available: bool,
    pub(crate) voice_gate: Arc<VoiceGateOwner>,
}

pub(crate) struct SettingsLaunch {
    pub(crate) services: SettingsServices,
    pub(crate) audio: SettingsAudioLaunch,
    pub(crate) log_tail: LogTail,
    pub(crate) server: Option<ServerHandle>,
    pub(crate) overlays: OverlayServiceHandle,
    pub(crate) overlay_samples: Arc<dyn OverlaySampleSource>,
    pub(crate) hotkey_client: Option<Arc<HotkeyClient>>,
    pub(crate) notification_policy: NotificationPolicyHandle,
    pub(crate) scheduled_backups: ScheduledBackupHandle,
    pub(crate) transfer_exclusivity: TransferExclusivity,
    pub(crate) chat_history_retention: ChatHistoryRetentionHandle,
    pub(crate) builtins: BuiltinRegistry,
    pub(crate) boot_warnings: BootWarnings,
}
