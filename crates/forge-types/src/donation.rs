use std::fmt;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::integration::IntegrationId;
use crate::money::MoneyAmount;
use crate::redaction::RedactedText;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "visibility", content = "name", rename_all = "snake_case")]
pub enum Donor {
    Named(String),
    Anonymous,
    Hidden,
}

impl Donor {
    pub fn named(name: &str) -> Self {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            Self::Anonymous
        } else {
            Self::Named(trimmed.to_owned())
        }
    }

    pub fn shown_name(&self) -> Option<&str> {
        match self {
            Self::Named(name) => Some(name),
            Self::Anonymous | Self::Hidden => None,
        }
    }

    pub const fn visibility(&self) -> DonorVisibility {
        match self {
            Self::Named(_) => DonorVisibility::Named,
            Self::Anonymous => DonorVisibility::Anonymous,
            Self::Hidden => DonorVisibility::Hidden,
        }
    }
}

impl fmt::Debug for Donor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(name) => f
                .debug_tuple("Named")
                .field(&RedactedText::new(name))
                .finish(),
            Self::Anonymous => f.write_str("Anonymous"),
            Self::Hidden => f.write_str("Hidden"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DonorVisibility {
    Named,
    Anonymous,
    Hidden,
}

impl DonorVisibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Named => "named",
            Self::Anonymous => "anonymous",
            Self::Hidden => "hidden",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DonationOrigin {
    Live,
    History,
    Test,
}

impl DonationOrigin {
    pub const fn announces(self) -> bool {
        matches!(self, Self::Live | Self::Test)
    }

    pub const fn is_test(self) -> bool {
        matches!(self, Self::Test)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Donation {
    pub provider: IntegrationId,
    pub donation_id: String,
    pub donor: Donor,
    pub message: Option<String>,
    pub amount: MoneyAmount,
    #[serde(with = "time::serde::rfc3339")]
    pub occurred_at: OffsetDateTime,
    pub origin: DonationOrigin,
}

impl fmt::Debug for Donation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Donation")
            .field("provider", &self.provider)
            .field("donation_id", &self.donation_id)
            .field("donor", &self.donor)
            .field("message", &self.message.as_deref().map(RedactedText::new))
            .field("amount", &self.amount)
            .field("occurred_at", &self.occurred_at)
            .field("origin", &self.origin)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use crate::money::CurrencyCode;

    use super::*;

    const DONOR_NAME: &str = "SecretDonorName";
    const MESSAGE: &str = "private message body";

    fn donation(donor: Donor) -> Donation {
        Donation {
            provider: IntegrationId::from_static("donatello"),
            donation_id: "d-1".to_owned(),
            donor,
            message: Some(MESSAGE.to_owned()),
            amount: MoneyAmount::from_micros(100_000_000, CurrencyCode::parse("UAH").unwrap()),
            occurred_at: OffsetDateTime::UNIX_EPOCH,
            origin: DonationOrigin::Live,
        }
    }

    mod donor_named {
        use super::*;

        #[test]
        fn trims_surrounding_whitespace() {
            assert_eq!(Donor::named("  Alice "), Donor::Named("Alice".to_owned()));
        }

        #[test]
        fn returns_anonymous_when_name_is_blank() {
            assert_eq!(Donor::named(" \t "), Donor::Anonymous);
        }
    }

    #[rstest::rstest]
    #[case::named(Donor::Named("Alice".to_owned()), Some("Alice"))]
    #[case::anonymous(Donor::Anonymous, None)]
    #[case::hidden(Donor::Hidden, None)]
    fn shown_name_reveals_name_of_named_donor_only(
        #[case] donor: Donor,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(donor.shown_name(), expected);
    }

    #[test]
    fn visibility_name_matches_its_serde_name() {
        let visibilities = [
            DonorVisibility::Named,
            DonorVisibility::Anonymous,
            DonorVisibility::Hidden,
        ];
        let serde_names: Vec<_> = visibilities
            .iter()
            .map(|visibility| serde_json::to_value(visibility).unwrap())
            .collect();
        let labels: Vec<_> = visibilities
            .iter()
            .map(|visibility| serde_json::json!(visibility.as_str()))
            .collect();
        assert_eq!(serde_names, labels);
    }

    mod donation_origin {
        use super::*;

        #[rstest::rstest]
        #[case::live(DonationOrigin::Live, true)]
        #[case::history(DonationOrigin::History, false)]
        #[case::test_donation(DonationOrigin::Test, true)]
        fn announces_every_origin_but_history(
            #[case] origin: DonationOrigin,
            #[case] expected: bool,
        ) {
            assert_eq!(origin.announces(), expected);
        }

        #[rstest::rstest]
        #[case::live(DonationOrigin::Live, false)]
        #[case::test_donation(DonationOrigin::Test, true)]
        fn is_test_only_for_test_origin(#[case] origin: DonationOrigin, #[case] expected: bool) {
            assert_eq!(origin.is_test(), expected);
        }
    }

    #[test]
    fn debug_of_donation_never_prints_donor_name_or_message() {
        let rendered = format!("{:?}", donation(Donor::Named(DONOR_NAME.to_owned())));
        assert!(
            !rendered.contains(DONOR_NAME) && !rendered.contains(MESSAGE),
            "{rendered}"
        );
    }
}
