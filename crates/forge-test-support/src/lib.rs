#![allow(clippy::expect_used, clippy::panic)]

pub mod catalog_coverage;
mod catalog_parity;
mod fixed_clock;
mod ftl;
mod instant;
mod interest_floor;
mod local_path;
pub mod log_capture;
mod quiescence;
mod settle;
mod step_fixtures;
mod step_outcome;

pub use catalog_parity::assert_localizes_exactly;
pub use fixed_clock::{FixedClock, fixed_now};
pub use ftl::ftl_variables;
pub use instant::instant;
pub use interest_floor::install_tracing_interest_floor;
pub use local_path::local_path;
pub use quiescence::{Quiescence, run_with_quiescence};
pub use settle::{HANG_GUARD, settle_until};
pub use step_fixtures::{
    action_running, args_set, case, chain_step, if_cfg, inline, loop_cfg, sequential_action, step,
    switch_cfg, toggled_step,
};
pub use step_outcome::{
    code_of, detail_of, failure_message, is_field_problem, message_of, nested_problem,
    rejected_field, verbatim_arg,
};
