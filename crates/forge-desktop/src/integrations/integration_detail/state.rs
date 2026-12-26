use super::{ActiveConnect, DonationSettingsLink};
use crate::integrations::integration_quick_actions::QuickActionSource;
use crate::integrations::obs_settings_modal::ObsSettingsModal;
use crate::integrations::twitch_bot_section::TwitchBotSection;
use crate::run_kit::in_flight_steps::InFlightSteps;
use forge_components::Confirm;
use forge_engine::ActionEngineHandle;
use forge_events::{ConnectionState, EventPublisher};
use forge_host::integration_sign_out::IntegrationSignOut;
use forge_host::integrations::BuiltinObject;
use forge_host::integrations::ObsInstallSeed;
use forge_integration_lifecycle::IntegrationSlot;
use forge_platform_core::{
    BuiltinCollections, BuiltinContent, BuiltinControl, BuiltinCurrentValues, BuiltinHealth,
    BuiltinOptionSource, BuiltinStatus, CapabilityFlags, CredentialState, DetailSection,
    HeaderAction, HealthMetric, QuickActions,
};
use forge_registry::TriggerRegistry;
use forge_storage::{CredentialsRepo, HistoryRepo, SettingsRepo};
use gpui::{Entity, Subscription, Task};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

pub(crate) struct DetailServices {
    pub(crate) rt_handle: tokio::runtime::Handle,
    pub(crate) action_engine: ActionEngineHandle,
    pub(crate) credentials: Arc<dyn CredentialsRepo>,
    pub(crate) settings: Arc<dyn SettingsRepo>,
    pub(crate) history: Arc<dyn HistoryRepo>,
    pub(crate) trigger_registry: Arc<TriggerRegistry>,
    pub(crate) bus: Arc<dyn EventPublisher>,
    pub(crate) twitch_slot: Option<IntegrationSlot<BuiltinObject>>,
    pub(crate) kick_slot: Option<IntegrationSlot<BuiltinObject>>,
    pub(crate) youtube_slot: Option<IntegrationSlot<BuiltinObject>>,
    pub(crate) twitch_sign_in: Option<forge_platform_twitch::TwitchSignIn>,
    pub(crate) youtube_sign_in: Option<forge_platform_youtube::YouTubeSignIn>,
    pub(crate) kick_sign_in: Option<forge_platform_kick::KickSignIn>,
    pub(crate) obs_install_seed: ObsInstallSeed,
    pub(crate) sign_out: IntegrationSignOut,
}

pub(super) struct BuiltinPorts {
    pub(super) status: Arc<dyn BuiltinStatus>,
    pub(super) health: Arc<dyn BuiltinHealth>,
    pub(super) content: Arc<dyn BuiltinContent>,
    pub(super) quick: Arc<dyn QuickActions>,
    pub(super) control: Option<Arc<dyn BuiltinControl>>,
    collections: Option<Arc<dyn BuiltinCollections>>,
    pub(super) option_source: Option<Arc<dyn BuiltinOptionSource>>,
    current_values: Option<Arc<dyn BuiltinCurrentValues>>,
}

impl BuiltinPorts {
    pub(super) fn from_object(object: BuiltinObject) -> Self {
        let BuiltinObject {
            status,
            health,
            content,
            quick,
            control,
            collections,
            option_source,
            current_values,
            follow: _,
            ban_list: _,
        } = object;
        Self {
            status,
            health,
            content,
            quick,
            control,
            collections,
            option_source,
            current_values,
        }
    }
}

impl BuiltinPorts {
    pub(super) fn quick_action_source(&self) -> QuickActionSource {
        QuickActionSource {
            id: self.status.id().clone(),
            quick: Arc::clone(&self.quick),
            collections: self.collections.clone(),
            option_source: self.option_source.clone(),
            current_values: self.current_values.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct SignInState {
    pub(super) connect: Option<ActiveConnect>,
    pub(super) donation_settings: Option<DonationSettingsLink>,
    pub(super) twitch_bot: Option<Entity<TwitchBotSection>>,
    pub(super) _twitch_bot_subs: Vec<Subscription>,
}

pub(super) struct ShownState {
    pub(super) credential: CredentialState,
    pub(super) display_name: String,
    pub(super) version: Option<String>,
    pub(super) connection: ConnectionState,
    pub(super) capability_flags: CapabilityFlags,
    pub(super) header_actions: Vec<HeaderAction>,
    pub(super) health_metrics: [HealthMetric; 4],
    pub(super) health_display: [HealthMetric; 4],
    pub(super) token_countdown: Option<String>,
    pub(super) sections: Vec<DetailSection>,
}

impl ShownState {
    pub(super) fn read(ports: &BuiltinPorts) -> Self {
        let health_metrics = ports.health.metrics();
        Self {
            credential: ports.status.credential_state(),
            display_name: ports.status.display_name().to_owned(),
            version: ports.status.version(),
            connection: ports.status.connection(),
            capability_flags: ports.status.capability_flags(),
            header_actions: ports.status.header_actions(),
            health_display: health_metrics.clone(),
            health_metrics,
            token_countdown: None,
            sections: ports.content.sections(),
        }
    }
}

#[derive(Default)]
pub(super) struct LiveTallies {
    pub(super) row_steps_in_flight: InFlightSteps,
    pub(super) viewer_samples: VecDeque<(Instant, u64)>,
    pub(super) signing_out: bool,
}

#[derive(Default)]
pub(super) struct DetailModals {
    pub(super) pending_disconnect: Confirm<()>,
    pub(super) obs_settings_modal: Option<Entity<ObsSettingsModal>>,
    pub(super) _obs_modal_sub: Option<Subscription>,
}

pub(super) struct DetailBackground {
    pub(super) _quick_sub: Subscription,
    pub(super) _health_bridge: Task<()>,
    pub(super) _change_bridge: Task<()>,
    pub(super) _token_countdown_repaint: Option<Task<()>>,
}
