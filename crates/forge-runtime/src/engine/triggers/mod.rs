mod donation_received;
mod script_event_custom;
mod timer_tick;

pub use donation_received::{DONATION_PROVIDER_OPTIONS_KEY, DonationReceivedDescriptor};
pub(crate) use script_event_custom::{EVENT_NAME_KEY, ScriptEventCustomDescriptor};
pub use timer_tick::{TIMER_TICK_KIND, TimerSchedule, TimerTickDescriptor, timer_every_message};

use forge_registry::{RegistryError, TriggerRegistry};

pub fn register_core_triggers(reg: &mut TriggerRegistry) -> Result<(), RegistryError> {
    reg.register(Box::new(ScriptEventCustomDescriptor))?;
    reg.register(Box::new(TimerTickDescriptor))?;
    reg.register(Box::new(DonationReceivedDescriptor))?;
    Ok(())
}
