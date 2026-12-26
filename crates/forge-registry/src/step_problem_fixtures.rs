#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_types::{MessageArg, MessageCode, MessageRef, UserText};

use crate::config_problem::{ConfigProblem, ConfigReason};

pub fn step_problem(kind: &str, problem: &ConfigProblem) -> UserText {
    problem
        .message(|keys| MessageArg::StepFields {
            kind: kind.to_owned(),
            keys: keys.to_vec(),
        })
        .into()
}

pub fn plain_field_problem(kind: &str, key: &str, code: &str) -> UserText {
    let reason = ConfigReason::Coded(MessageRef::new(
        MessageCode::parse(code).expect("a valid message code"),
    ));
    step_problem(kind, &ConfigProblem::field(key, reason))
}
