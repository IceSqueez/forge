use forge_components::{Icon, tr};
use forge_runtime::{IntegrationStartError, StartFailureCategory};

use crate::shared::user_text::{ResolvedText, resolve_message};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartRemedy {
    SignIn,
    Retry,
}

impl StartRemedy {
    pub(crate) fn of(error: &IntegrationStartError) -> Self {
        match error.category() {
            StartFailureCategory::Credentials => Self::SignIn,
            StartFailureCategory::Unreachable
            | StartFailureCategory::Refused
            | StartFailureCategory::Internal => Self::Retry,
        }
    }

    pub(crate) fn opens_detail(self) -> bool {
        !matches!(self, Self::Retry)
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::SignIn => tr!("integration_failed_sign_in"),
            Self::Retry => tr!("integration_retry"),
        }
    }

    pub(crate) fn icon(self) -> Icon {
        match self {
            Self::SignIn => Icon::Plug,
            Self::Retry => Icon::Refresh,
        }
    }
}

pub(crate) fn start_failure_text(error: &IntegrationStartError) -> ResolvedText {
    resolve_message(error.message())
}

pub(crate) fn start_failure_tooltip(error: &IntegrationStartError) -> String {
    let text = start_failure_text(error);
    match text.secondary {
        Some(secondary) => format!("{}\n{secondary}", text.primary),
        None => text.primary,
    }
}
