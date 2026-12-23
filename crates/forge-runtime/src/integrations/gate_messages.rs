use forge_types::{MessageCode, MessageRef};

const CORE_NAMESPACE: &str = "core";

pub(crate) const NESTED_STEPS_UNAVAILABLE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "nested_steps_unavailable");

pub(crate) fn nested_steps_unavailable() -> MessageRef {
    MessageRef::new(NESTED_STEPS_UNAVAILABLE)
}
