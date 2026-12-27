use forge_types::SubActionOutcome;

use crate::error::SoundboardError;
use crate::vocabulary::messages;

pub(crate) fn outcome(result: &Result<(), SoundboardError>) -> SubActionOutcome {
    match result {
        Ok(()) => SubActionOutcome::Success,
        Err(error) => SubActionOutcome::Failed(messages::failure(error).into()),
    }
}
