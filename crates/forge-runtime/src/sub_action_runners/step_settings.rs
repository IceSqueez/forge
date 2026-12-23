use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{Flag, Setting};

pub const CORE_HTTP_ALLOW_LOCAL: Setting<Flag> = Setting::new(
    "core.http_allow_local",
    Flag { default: false },
    MachineLocal,
    Verbatim,
);
