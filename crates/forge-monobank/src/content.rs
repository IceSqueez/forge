use forge_platform_core::{
    BannerLevel, BuiltinContent, DetailSection, InfoField, PollerPhase, QuickAction, QuickActions,
    test_donation_quick_action,
};

use forge_types::{MessageCode, UserText, VerbatimText};

use crate::messages;
use crate::provider::MonobankProvider;
use crate::status::{PollFailure, PollStatus};

const NOT_SET: &str = "-";

impl BuiltinContent for MonobankProvider {
    fn sections(&self) -> Vec<DetailSection> {
        let status = self.poll_status();
        let mut sections: Vec<DetailSection> = action_banner(&status).into_iter().collect();
        sections.push(jar_card(&status));
        sections.push(token_scope_notice());
        sections
    }

    fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        None
    }
}

impl QuickActions for MonobankProvider {
    fn actions(&self) -> Vec<QuickAction> {
        vec![test_donation_quick_action(self.poll.id())]
    }
}

fn jar_card(status: &PollStatus) -> DetailSection {
    let jar = status.subject.as_ref();
    let field = |label: MessageCode, value: Option<UserText>| InfoField {
        label: label.into(),
        value: value.unwrap_or_else(|| VerbatimText::new(NOT_SET).into()),
        value_is_identifier: false,
    };
    DetailSection::InfoCard {
        title: messages::LABEL_JAR_TITLE.into(),
        live: status.phase == PollerPhase::Polling,
        fields: vec![
            field(
                messages::LABEL_JAR,
                jar.and_then(|jar| jar.title.clone())
                    .map(|title| VerbatimText::new(title).into()),
            ),
            field(
                messages::LABEL_CURRENCY,
                jar.and_then(|jar| jar.currency.as_ref())
                    .map(|currency| VerbatimText::new(currency.to_string()).into()),
            ),
            field(
                messages::LABEL_GOAL,
                jar.and_then(|jar| jar.goal.as_ref())
                    .map(|goal| VerbatimText::new(goal.to_string()).into()),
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
        ],
    }
}

fn token_scope_notice() -> DetailSection {
    DetailSection::WarningBanner {
        level: BannerLevel::Info,
        title: messages::LABEL_TOKEN_ACCESS_TITLE.into(),
        body: messages::LABEL_TOKEN_ACCESS_BODY.into(),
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
    use super::*;

    fn status(phase: PollerPhase, failure: Option<PollFailure>) -> PollStatus {
        let mut status = PollStatus::initial(std::time::Duration::ZERO);
        status.phase = phase;
        status.last_error = failure;
        status
    }

    mod detail_codes {
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};
        use forge_types::COMMON_MESSAGES;
        use rstest::rstest;

        use super::*;
        use crate::messages::MONOBANK_MESSAGES;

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
                Some(PollFailure::JarNotSelected),
                Some(PollFailure::JarMissing)
            )]
            failure: Option<PollFailure>,
        ) {
            let status = status(phase, failure);
            let emitted = emitted_codes(&serde_json::json!((
                action_banner(&status),
                jar_card(&status)
            )));

            assert_eq!(
                uncatalogued(&emitted, &[MONOBANK_MESSAGES, COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }

    mod action_banner {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::token_unreadable(
            PollFailure::TokenUnreadable,
            messages::LABEL_BANNER_TOKEN_UNREADABLE
        )]
        #[case::token_rejected(PollFailure::TokenRejected, messages::LABEL_BANNER_TOKEN_REJECTED)]
        fn shows_failure_specific_body(#[case] failure: PollFailure, #[case] body: MessageCode) {
            let shown =
                super::super::action_banner(&status(PollerPhase::ActionRequired, Some(failure)));

            assert!(
                matches!(&shown, Some(DetailSection::WarningBanner { body: shown, .. }) if *shown == body.into()),
                "{shown:?}"
            );
        }
    }
}
