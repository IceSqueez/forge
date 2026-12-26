mod actions;
mod chat_history;
mod credentials;
mod globals;
mod memory;

pub use actions::MemoryActions;
pub use chat_history::{ChatHistoryScript, ScriptedChatHistoryRepo};
pub use credentials::{MemoryCredentials, REFUSED_WRITE_REASON};
pub use globals::MemoryGlobals;
pub use memory::MemorySettings;

use crate::{RowClasses, RowGate, SettingDisclosure, SettingPortability};

pub const OPEN_ROW_GATE: RowGate = RowGate::open();

pub const FAIL_CLOSED_CLASSES: RowClasses = RowClasses {
    portability: SettingPortability::MachineLocal,
    disclosure: SettingDisclosure::Withheld,
};

pub const INJECTED_FAILURE_REASON: &str = "injected settings failure";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSettingRow {
    pub key: String,
    pub value: String,
    pub classes: RowClasses,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsWrite {
    Put {
        key: String,
        value: String,
        classes: RowClasses,
    },
    Delete {
        key: String,
    },
}
