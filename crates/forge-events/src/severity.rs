use serde::{Deserialize, Deserializer, Serialize, Serializer};

const NEUTRAL_LABEL: &str = "neutral";
const POSITIVE_LABEL: &str = "positive";
const WARNING_LABEL: &str = "warning";
const FAILURE_LABEL: &str = "failure";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EventSeverity {
    #[default]
    Neutral,
    Positive,
    Warning,
    Failure,
}

impl EventSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Neutral => NEUTRAL_LABEL,
            Self::Positive => POSITIVE_LABEL,
            Self::Warning => WARNING_LABEL,
            Self::Failure => FAILURE_LABEL,
        }
    }

    pub fn from_label(raw: &str) -> Self {
        match raw {
            POSITIVE_LABEL => Self::Positive,
            WARNING_LABEL => Self::Warning,
            FAILURE_LABEL => Self::Failure,
            _ => Self::Neutral,
        }
    }
}

impl Serialize for EventSeverity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for EventSeverity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_label(&raw))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::neutral(EventSeverity::Neutral)]
    #[case::positive(EventSeverity::Positive)]
    #[case::warning(EventSeverity::Warning)]
    #[case::failure(EventSeverity::Failure)]
    fn reads_back_from_its_serialized_label(#[case] severity: EventSeverity) {
        let wire = serde_json::to_value(severity).unwrap();

        let back: EventSeverity = serde_json::from_value(wire).unwrap();

        assert_eq!(back, severity);
    }
}
