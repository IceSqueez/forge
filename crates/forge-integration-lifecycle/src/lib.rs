mod integration_gate;
mod integration_start_error;
mod integration_supervisor;
mod lifecycle_messages;
mod notification_policy;
#[cfg(feature = "test-support")]
pub mod test_support;

pub use integration_gate::{IntegrationGate, run_gated_step, step_owner};
pub use integration_start_error::{IntegrationStartError, StartFailureCategory};
pub use integration_supervisor::{
    IntegrationFactory, IntegrationObjects, IntegrationSlot, IntegrationSupervisor, LifecycleState,
    LifecycleStates, LifecycleWatch, RunningIntegration,
};
pub use lifecycle_messages::LIFECYCLE_MESSAGES;
pub use notification_policy::notification_settings::{
    ACTION_FAILURE_OS_NOTICE, CONNECTION_LOSS_SOUND,
};
pub use notification_policy::{
    ActionFailureNotice, NotificationIntent, NotificationIntents, NotificationPolicyHandle,
    NotificationPreferences, spawn_notification_policy,
};
