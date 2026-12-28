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
    use super::*;

    #[test]
    fn every_severity_reads_back_from_its_serialized_label() {
        let all = [
            EventSeverity::Neutral,
            EventSeverity::Positive,
            EventSeverity::Warning,
            EventSeverity::Failure,
        ];

        let back: Vec<EventSeverity> = all
            .iter()
            .map(|severity| {
                serde_json::from_value(serde_json::to_value(severity).unwrap()).unwrap()
            })
            .collect();

        assert_eq!(back, all);
    }
}
