use forge_engine::{EngineError, script_input_failure};
use forge_script::ScriptError;

use forge_run_kit::{script_rejected, script_rejection};
use forge_ui_base::RepoFailure;

pub(crate) fn script_failure(error: &ScriptError) -> RepoFailure {
    script_rejection(script_input_failure(error), error)
}

pub(crate) fn script_catalog_failure(error: EngineError) -> RepoFailure {
    match &error {
        EngineError::Storage(storage) => RepoFailure::from_storage_ref(storage),
        EngineError::ScriptCompile(detail) => {
            RepoFailure::shown(script_rejected(detail.as_str()), error)
        }
        _ => RepoFailure::operation(error),
    }
}
