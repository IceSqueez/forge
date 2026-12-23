use forge_storage::SettingSpec;

use crate::integrations::notification_policy::notification_settings;
use crate::sub_action_runners::step_settings;

pub const SETTING_SPECS: &[SettingSpec] = &[
    step_settings::CORE_HTTP_ALLOW_LOCAL.spec(),
    notification_settings::ACTION_FAILURE_OS_NOTICE.spec(),
    notification_settings::CONNECTION_LOSS_SOUND.spec(),
];
