use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaidDirection {
    Received,
    Sent,
}

impl RaidDirection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Received => "received",
            Self::Sent => "sent",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RaidDirection;
    use rstest::rstest;

    #[rstest]
    #[case::received(RaidDirection::Received, "received")]
    #[case::sent(RaidDirection::Sent, "sent")]
    fn raid_direction_name_matches_wire_both_ways(
        #[case] direction: RaidDirection,
        #[case] wire: &str,
    ) {
        assert_eq!(
            (
                serde_json::to_value(direction).unwrap(),
                direction.as_str(),
                serde_json::from_value::<RaidDirection>(serde_json::json!(wire)).unwrap(),
            ),
            (serde_json::json!(wire), wire, direction)
        );
    }
}
