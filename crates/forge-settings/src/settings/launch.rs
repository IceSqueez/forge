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

use forge_diagnostics::LogTail;
use forge_ui_base::StayAwakeSetting;

pub struct SettingsServices {
    pub backend: Arc<dyn DataProvider>,
    pub rt_handle: tokio::runtime::Handle,
    pub stay_awake: StayAwakeSetting,
    pub anonymous_donor: Shared<String>,
    pub date_names: DateNamesHandle,
    pub install_language: fn(Language),
}

pub struct SettingsAudioLaunch {
    pub backend: Arc<dyn DataProvider>,
    pub rt_handle: tokio::runtime::Handle,
    pub speech_output: Arc<DeviceSink>,
    pub overlays: OverlayServiceHandle,
    pub audio_router: Arc<AudioRouter>,
    pub server_available: bool,
    pub voice_gate: Arc<VoiceGateOwner>,
}

pub struct SettingsLaunch {
    pub services: SettingsServices,
    pub audio: SettingsAudioLaunch,
    pub log_tail: LogTail,
    pub server: Option<ServerHandle>,
    pub overlays: OverlayServiceHandle,
    pub overlay_samples: Arc<dyn OverlaySampleSource>,
    pub hotkey_client: Option<Arc<HotkeyClient>>,
    pub notification_policy: NotificationPolicyHandle,
    pub scheduled_backups: ScheduledBackupHandle,
    pub transfer_exclusivity: TransferExclusivity,
    pub chat_history_retention: ChatHistoryRetentionHandle,
    pub builtins: BuiltinRegistry,
    pub boot_warnings: BootWarnings,
}
