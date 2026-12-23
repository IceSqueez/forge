use forge_storage::SettingDisclosure::Withheld;
use forge_storage::SettingPortability::Portable;
use forge_storage::{Flag, Setting};

pub const ACTION_FAILURE_OS_NOTICE: Setting<Flag> = Setting::new(
    "notifications.action_failure_os_notice",
    Flag { default: true },
    Portable,
    Withheld,
);

pub const CONNECTION_LOSS_SOUND: Setting<Flag> = Setting::new(
    "notifications.connection_loss_sound",
    Flag { default: false },
    Portable,
    Withheld,
);
