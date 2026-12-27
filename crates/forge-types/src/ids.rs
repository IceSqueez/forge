use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use ulid::Ulid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdParseError;

impl fmt::Display for IdParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a valid id")
    }
}

impl std::error::Error for IdParseError {}

macro_rules! define_id {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Ulid);

        impl $name {
            #[expect(clippy::new_without_default, reason = "a fresh random id is no default")]
            pub fn new() -> Self {
                Self(Ulid::generate())
            }
        }

        impl FromStr for $name {
            type Err = IdParseError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                s.parse::<Ulid>().map(Self).map_err(|_| IdParseError)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

define_id!(EventId);
define_id!(ActionId);
define_id!(TriggerInstanceId);
define_id!(QueueId);
define_id!(ScriptId);
define_id!(ClipId);

pub const DEFAULT_QUEUE_ID: QueueId = QueueId(Ulid::nil());

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod event_id {
        use super::*;

        #[test]
        fn new_returns_distinct_ids() {
            assert_ne!(EventId::new(), EventId::new());
        }

        #[test]
        fn displays_as_parseable_ulid() {
            assert!(ulid::Ulid::from_string(&EventId::new().to_string()).is_ok());
        }

        #[test]
        fn deserializes_from_its_display_string() {
            let id = EventId::new();

            let parsed: EventId =
                serde_json::from_value(serde_json::json!(id.to_string())).unwrap();

            assert_eq!(parsed, id);
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank(" ")]
        #[case::not_ulid("not-an-event-id")]
        #[case::one_char_short("01ARZ3NDEKTSV4RRFFQ69G5FA")]
        fn deserialize_rejects_non_canonical_string(#[case] raw: &str) {
            assert!(serde_json::from_value::<EventId>(serde_json::json!(raw)).is_err());
        }
    }
}
