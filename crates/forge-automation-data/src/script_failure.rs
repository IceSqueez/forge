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

#[cfg(test)]
mod tests {
    use forge_engine::EngineError;
    use forge_script::ScriptError;
    use forge_storage::Language;
    use forge_ui_base::RepoFailure;
    use rstest::rstest;

    use super::{script_catalog_failure, script_failure};
    use crate::test_support::install_language;

    #[rstest]
    #[case::script(
        || script_failure(&ScriptError::Compile {
            reason: "unexpected token".to_owned(),
        }),
        "unexpected token"
    )]
    #[case::script_catalog(
        || script_catalog_failure(EngineError::ScriptCompile("missing brace".to_owned())),
        "missing brace"
    )]
    fn shows_compile_detail_beside_message(
        #[case] failure: fn() -> RepoFailure,
        #[case] detail: &str,
    ) {
        install_language(Language::En);

        let text = failure().text();

        assert!(text.contains(detail), "{text}");
    }
}
