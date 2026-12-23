use forge_components::STICKY_TOAST;

use forge_components::{PushToast, ToastAction, ToastKind, tr};
use forge_host::boot_warnings::{BootWarning, BootWarnings};
use gpui::App;

use crate::ui_base::navigation::{Navigator, Screen, SettingsSection};

fn message_key(warning: BootWarning) -> &'static str {
    match warning {
        BootWarning::Scripts => "boot_warning_scripts",
        BootWarning::CoreSubActions => "boot_warning_core_sub_actions",
        BootWarning::ScheduledRunSubActions => "boot_warning_scheduled_run_sub_actions",
        BootWarning::DonationSubActions => "boot_warning_donation_sub_actions",
        BootWarning::LatestValueSubActions => "boot_warning_latest_value_sub_actions",
        BootWarning::CoreTriggers => "boot_warning_core_triggers",
        BootWarning::SoundboardSubActions => "boot_warning_soundboard_sub_actions",
        BootWarning::SpeechSubActions => "boot_warning_speech_sub_actions",
        BootWarning::TriggerDefaults => "boot_warning_trigger_defaults",
        BootWarning::Queues => "boot_warning_queues",
        BootWarning::OverlayTypes => "boot_warning_overlay_types",
        BootWarning::BotAccounts => "boot_warning_bot_accounts",
        BootWarning::VoiceGate => "boot_warning_voice_gate",
        BootWarning::VoiceAliases => "boot_warning_voice_aliases",
        BootWarning::ServerBindAddress => "boot_warning_server_bind_address",
    }
}

pub(crate) fn boot_warning_message(warning: BootWarning) -> String {
    tr!(message_key(warning))
}

pub(crate) fn raise_boot_warnings(warnings: &BootWarnings, navigator: Navigator, cx: &mut App) {
    if warnings.is_empty() {
        return;
    }
    let count = i64::try_from(warnings.len()).unwrap_or(i64::MAX);
    let action = ToastAction::new(tr!("boot_warnings_open"), move |_window, cx| {
        navigator.open(Screen::Settings(Some(SettingsSection::Diagnostics)), cx);
    });
    cx.push_toast_full(
        ToastKind::Warn,
        tr!("boot_warnings_toast", count = count),
        None,
        Some(action),
        STICKY_TOAST,
    );
}
