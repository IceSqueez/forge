use forge_components::{PushToast, ToastKind, tr};
use forge_registry::TriggerRegistry;
use forge_types::TriggerConfig;
use gpui::Context;

use crate::form_kit::config_problem_text::config_problem_text;

pub(crate) fn refuse_invalid_config<V: 'static>(
    registry: &TriggerRegistry,
    kind_id: &str,
    config: &TriggerConfig,
    cx: &mut Context<V>,
) -> bool {
    let Some(descriptor) = registry.get(kind_id) else {
        return false;
    };
    let Err(problem) = descriptor.check_config(config) else {
        return false;
    };
    let message = config_problem_text(&problem, kind_id, &descriptor.config_fields());
    cx.push_toast(
        ToastKind::Error,
        tr!("triggers_toast_error", message = message.as_str()),
    );
    true
}
