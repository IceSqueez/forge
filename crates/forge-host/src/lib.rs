#![cfg_attr(
    not(any(test, feature = "test-support")),
    expect(
        unreachable_pub,
        unnameable_types,
        reason = "these items are public only behind test-support"
    )
)]

mod audio_routing;
mod boot_signal;
mod boot_warnings;
mod cloud_tts_boot;
mod core_boot;
mod donation_factories;
mod donation_services;
mod host;
mod host_handles;
mod integration_catalog;
mod integration_factories;
mod integration_sign_out;
mod integration_start_errors;
mod integrations;
mod obs_stream_wake;
mod os_adapters;
mod overlay_boot;
mod parked_revokers;
mod pending_revocation;
mod platform_credentials;
mod platform_identities;
mod pre_connection;
mod runtime_erasures;
mod safety_copy_prune;
mod server_boot;
mod soundboard_boot;
mod speak_alias_reload;
mod speak_boot;
mod speak_bridge;
mod stop;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod twitch_device_code_sign_in;

pub use audio_routing::{
    AppliedRoutes, AudioDestination, AudioDomain, AudioRouter, AudioRoutes, CLIPS_ROUTE,
    OverlayRemoval, RouteFallback, RoutePlan, SPEECH_ROUTE, assign_receiver, current_receiver,
    load_audio_routes, plan_route, remove_overlay, resolve_destination, set_destination, set_route,
};
pub use boot_signal::BOOT_TARGET;
pub use boot_warnings::{BootWarning, BootWarnings};
pub use donation_services::{DonationService, DonationServices};
pub use host::{HostInputs, build_host};
pub use host_handles::{
    AudioHandles, AutomationHandles, BootOutcomes, CoreHandles, Host, IntegrationHandles,
    OverlayHandles, SpeechHandles,
};
pub use integration_catalog::{
    INTEGRATION_MESSAGE_CATALOGS, chat_limits, declaration_of, declarations, endpoint_surfaces,
    event_relay_platform, is_sender_fallback, loopback_authorize_endpoint, reply_step,
    timeout_range, viewer_step,
};
pub use integration_sign_out::{IntegrationSignOut, SignOutEntry, SignOutOutcome};
pub use integrations::{
    BuiltinObject, BuiltinRegistry, BuiltinRegistryChanges, InstallSeed, ObsInstallSeed,
    SeededClient, VTubeInstallSeed,
};
pub use os_adapters::SystemNotifyPort;
pub use platform_identities::PlatformIdentities;
pub use pre_connection::PreConnectionPorts;
pub use server_boot::ServerUnavailable;
pub use speak_boot::{LocalTtsEngine, TtsEngineAdmission};
pub use stop::{GRACEFUL_BUDGET, OrderedStop};
