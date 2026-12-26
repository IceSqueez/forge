pub mod pack_flow;

use std::collections::BTreeMap;

use crate::BundleInput;

pub use crate::backup_schedule::rig::{
    ScheduleRig, ScheduleSeed, key_for, schedule_rig, unattended_seeds,
};

pub fn bundle_config(input: &BundleInput) -> &BTreeMap<String, String> {
    &input.config
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures;
