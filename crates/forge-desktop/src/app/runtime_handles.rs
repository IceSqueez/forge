use std::sync::Arc;

use forge_host::host_handles::{
    AudioHandles, AutomationHandles, CoreHandles, IntegrationHandles, OverlayHandles, SpeechHandles,
};
use forge_host::stop::OrderedStop;
use forge_runtime::DateNamesHandle;
use forge_storage::{CredentialsKeyLoss, DataProvider, Language, SettingsCatalog};

use crate::diagnostics::log_tail::LogTail;

pub(crate) struct RuntimeHandles {
    pub(crate) rt_handle: tokio::runtime::Handle,
    pub(crate) log_tail: LogTail,
    pub(crate) backend: Arc<dyn DataProvider>,
    pub(crate) settings_catalog: Arc<SettingsCatalog>,
    pub(crate) startup_language: Language,
    pub(crate) startup_display_formats: forge_components::DisplayFormatChoices,
    pub(crate) anonymous_donor: forge_types::Shared<String>,
    pub(crate) date_names: DateNamesHandle,
    pub(crate) credentials_key_loss: Option<CredentialsKeyLoss>,
    pub(crate) overlay_build_failure:
        Option<crate::tools::overlay_build_failure::OverlayBuildFailure>,
    pub(crate) boot_warnings: forge_host::boot_warnings::BootWarnings,
    pub(crate) server_unavailable: Option<crate::shared::repo_failure::RepoFailure>,
    pub(crate) stay_awake: crate::ui_base::stay_awake::StayAwakeSetting,
    pub(crate) first_run: crate::app::first_run::FirstRun,
    pub(crate) core: CoreHandles,
    pub(crate) automation: AutomationHandles,
    pub(crate) integrations: IntegrationHandles,
    pub(crate) speech: SpeechHandles,
    pub(crate) audio: AudioHandles,
    pub(crate) overlays: OverlayHandles,
    pub(crate) server: Option<forge_server::ServerHandle>,
    pub(crate) stop: OrderedStop,
}
