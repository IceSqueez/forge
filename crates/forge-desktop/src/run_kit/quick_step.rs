use forge_runtime::{ActionEngineHandle, QuickActionOrigin};
use forge_types::{SubActionOutcome, SubActionStep, integration_disabled_message};

use crate::automation::engine_failure::engine_failure;
use crate::shared::repo_failure::RepoFailure;

pub(crate) async fn run_quick_step(
    engine: ActionEngineHandle,
    step: SubActionStep,
    origin: QuickActionOrigin,
) -> Result<(), RepoFailure> {
    let pending = engine
        .execute_quick_action(step, origin, None)
        .await
        .map_err(engine_failure)?;
    match pending.outcome().await.map_err(engine_failure)? {
        SubActionOutcome::Success => Ok(()),
        SubActionOutcome::Failed(reason) | SubActionOutcome::Skipped(reason) => {
            Err(RepoFailure::shown(reason.clone(), reason.code_or_text()))
        }
        SubActionOutcome::IntegrationDisabled(integration) => Err(RepoFailure::shown(
            integration_disabled_message(&integration),
            integration.as_str(),
        )),
    }
}
