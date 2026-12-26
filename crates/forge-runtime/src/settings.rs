use forge_storage::SettingSpec;

use forge_integration_lifecycle::{ACTION_FAILURE_OS_NOTICE, CONNECTION_LOSS_SOUND};

pub const SETTING_SPECS: &[SettingSpec] = &[
    forge_engine::CORE_HTTP_ALLOW_LOCAL.spec(),
    ACTION_FAILURE_OS_NOTICE.spec(),
    CONNECTION_LOSS_SOUND.spec(),
];
