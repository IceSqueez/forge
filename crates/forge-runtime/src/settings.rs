use forge_storage::SettingSpec;

use crate::sub_action_runners::step_settings;
use forge_integration_lifecycle::{ACTION_FAILURE_OS_NOTICE, CONNECTION_LOSS_SOUND};

pub const SETTING_SPECS: &[SettingSpec] = &[
    step_settings::CORE_HTTP_ALLOW_LOCAL.spec(),
    ACTION_FAILURE_OS_NOTICE.spec(),
    CONNECTION_LOSS_SOUND.spec(),
];
