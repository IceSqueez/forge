use forge_platform_core::{
    BannerLevel, BuiltinContent, DetailSection, InfoField, PollerPhase, QuickAction, QuickActions,
    test_donation_quick_action,
};

use forge_types::{MessageCode, MessageRef, UserText, VerbatimText};

use crate::messages;
use crate::provider::DonatelloProvider;
use crate::status::{PollFailure, PollStatus};

const NOT_SET: &str = "-";

impl BuiltinContent for DonatelloProvider {
    fn sections(&self) -> Vec<DetailSection> {
        let status = self.poll_status();
        let mut sections: Vec<DetailSection> = action_banner(&status).into_iter().collect();
        sections.push(account_card(&status));
        sections
    }

    fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        None
    }
}

impl QuickActions for DonatelloProvider {
    fn actions(&self) -> Vec<QuickAction> {
        vec![test_donation_quick_action(self.poll.id())]
    }
}

fn account_card(status: &PollStatus) -> DetailSection {
    let account = status.subject.as_ref();
    let field = |label: MessageCode, value: Option<UserText>| InfoField {
        label: label.into(),
        value: value.unwrap_or_else(|| VerbatimText::new(NOT_SET).into()),
        value_is_identifier: false,
    };
    let known = |value: Option<&String>| value.map(|text| VerbatimText::new(text.as_str()).into());
    DetailSection::InfoCard {
        title: messages::LABEL_ACCOUNT_TITLE.into(),
        live: status.phase == PollerPhase::Polling,
        fields: vec![
            field(
                messages::LABEL_NICKNAME,
                known(account.and_then(|account| account.nickname.as_ref())),
            ),
            field(
                messages::LABEL_PAGE,
                known(account.and_then(|account| account.page.as_ref())),
            ),
            field(
                messages::LABEL_STATUS,
                Some(
                    status
                        .phase
                        .message(&messages::POLL_VOCABULARY.phases)
                        .into(),
                ),
            ),
            InfoField {
                label: messages::LABEL_POLL_INTERVAL.into(),
                value: MessageRef::new(messages::LABEL_POLL_INTERVAL_VALUE)
                    .with_arg("seconds", status.poll_interval.as_secs())
                    .into(),
                value_is_identifier: true,
            },
        ],
    }
}

fn action_banner(status: &PollStatus) -> Option<DetailSection> {
    if !matches!(
        status.phase,
        PollerPhase::AwaitingToken | PollerPhase::ActionRequired
    ) {
        return None;
    }
    let body = status
        .last_error
        .and_then(PollFailure::action_banner)
        .unwrap_or(messages::LABEL_BANNER_TOKEN_MISSING);
    Some(DetailSection::WarningBanner {
        level: BannerLevel::Warning,
        title: status
            .last_error
            .map_or(PollFailure::MissingToken.message(), PollFailure::message)
            .into(),
        body: body.into(),
    })
}

#[cfg(test)]
mod tests {
    use forge_platform_core::PollerPhase;

    use crate::status::{PollFailure, PollStatus};

    fn status(phase: PollerPhase, failure: Option<PollFailure>) -> PollStatus {
        let mut status = PollStatus::initial(std::time::Duration::ZERO);
        status.phase = phase;
        status.last_error = failure;
        status
    }

    mod detail_codes {
        use forge_platform_core::PollerPhase;
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};
        use forge_types::COMMON_MESSAGES;
        use rstest::rstest;

        use super::status;
        use crate::content::{account_card, action_banner};
        use crate::messages::DONATELLO_MESSAGES;
        use crate::status::PollFailure;

        #[rstest]
        fn are_catalogued(
            #[values(
                PollerPhase::AwaitingToken,
                PollerPhase::ActionRequired,
                PollerPhase::Polling
            )]
            phase: PollerPhase,
            #[values(
                None,
                Some(PollFailure::MissingToken),
                Some(PollFailure::TokenRejected),
                Some(PollFailure::TokenUnreadable),
                Some(PollFailure::ProfileIncomplete)
            )]
            failure: Option<PollFailure>,
        ) {
            let status = status(phase, failure);
            let emitted = emitted_codes(&serde_json::json!((
                action_banner(&status),
                account_card(&status)
            )));

            assert!(!emitted.is_empty());
            assert_eq!(
                uncatalogued(&emitted, &[DONATELLO_MESSAGES, COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }

    mod action_banner {
        use forge_platform_core::{DetailSection, PollerPhase};
        use forge_types::MessageCode;
        use rstest::rstest;

        use super::status;
        use crate::content::action_banner;
        use crate::messages;
        use crate::status::PollFailure;

        #[rstest]
        #[case::token_unreadable(
            PollFailure::TokenUnreadable,
            messages::LABEL_BANNER_TOKEN_UNREADABLE
        )]
        #[case::token_rejected(PollFailure::TokenRejected, messages::LABEL_BANNER_TOKEN_REJECTED)]
        fn shows_failure_specific_body(#[case] failure: PollFailure, #[case] body: MessageCode) {
            let banner = action_banner(&status(PollerPhase::ActionRequired, Some(failure)));

            let Some(DetailSection::WarningBanner { body: shown, .. }) = banner else {
                panic!("{failure:?} must raise a banner");
            };
            assert_eq!(shown, body.into());
        }
    }
}
