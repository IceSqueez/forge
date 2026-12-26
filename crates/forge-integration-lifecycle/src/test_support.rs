use forge_types::{MessageRef, UpstreamDetail};

use crate::{IntegrationStartError, StartFailureCategory};

pub fn start_failure(detail: &str) -> IntegrationStartError {
    IntegrationStartError::new(
        StartFailureCategory::Internal,
        MessageRef::upstream_failure(UpstreamDetail::from_redacted(detail)),
    )
}
