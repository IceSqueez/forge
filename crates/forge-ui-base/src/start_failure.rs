use forge_components::{Icon, tr};
use forge_integration_lifecycle::{IntegrationStartError, StartFailureCategory};

use crate::user_text::{ResolvedText, resolve_message};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartRemedy {
    SignIn,
    Retry,
}

impl StartRemedy {
    pub fn of(error: &IntegrationStartError) -> Self {
        match error.category() {
            StartFailureCategory::Credentials => Self::SignIn,
            StartFailureCategory::Unreachable
            | StartFailureCategory::Refused
            | StartFailureCategory::Internal => Self::Retry,
        }
    }

    pub fn opens_detail(self) -> bool {
        !matches!(self, Self::Retry)
    }

    pub fn label(self) -> String {
        match self {
            Self::SignIn => tr!("integration_failed_sign_in"),
            Self::Retry => tr!("integration_retry"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::SignIn => Icon::Plug,
            Self::Retry => Icon::Refresh,
        }
    }
}

pub fn start_failure_text(error: &IntegrationStartError) -> ResolvedText {
    resolve_message(error.message())
}

pub fn start_failure_tooltip(error: &IntegrationStartError) -> String {
    let text = start_failure_text(error);
    match text.secondary {
        Some(secondary) => format!("{}\n{secondary}", text.primary),
        None => text.primary,
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{MessageRef, UPSTREAM_FAILURE};
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::credentials_sign_in(StartFailureCategory::Credentials, StartRemedy::SignIn, true)]
    #[case::unreachable_retries(StartFailureCategory::Unreachable, StartRemedy::Retry, false)]
    #[case::refused_retries(StartFailureCategory::Refused, StartRemedy::Retry, false)]
    #[case::internal_retries(StartFailureCategory::Internal, StartRemedy::Retry, false)]
    fn remedy_follows_failure_category(
        #[case] category: StartFailureCategory,
        #[case] remedy: StartRemedy,
        #[case] opens_detail: bool,
    ) {
        let error = IntegrationStartError::new(category, MessageRef::new(UPSTREAM_FAILURE));
        let chosen = StartRemedy::of(&error);

        assert_eq!((chosen, chosen.opens_detail()), (remedy, opens_detail));
    }
}
