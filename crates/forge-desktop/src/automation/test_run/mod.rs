mod dispatch;
mod launch;
mod modal;

pub(crate) use launch::{TestRunRegistries, default_test_trigger};
pub(crate) use modal::{TestRunEvent, TestRunLaunch, TestRunModal};

#[cfg(test)]
pub(crate) use modal::tests::{WatchedRig, press_run_again, toasts};
