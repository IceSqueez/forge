use forge_engine::script_input_failure;
use forge_runtime::ScriptCatalogError;
use forge_script::ScriptError;

use crate::run_kit::script_rejection::{script_rejected, script_rejection};
use crate::shared::repo_failure::RepoFailure;

pub(crate) fn script_failure(error: &ScriptError) -> RepoFailure {
    script_rejection(script_input_failure(error), error)
}

pub(crate) fn script_catalog_failure(error: ScriptCatalogError) -> RepoFailure {
    match &error {
        ScriptCatalogError::Storage(storage) => RepoFailure::from_storage_ref(storage),
        ScriptCatalogError::Compile(detail) => {
            RepoFailure::shown(script_rejected(detail.as_str()), error)
        }
    }
}
