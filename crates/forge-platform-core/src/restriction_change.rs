use std::fmt;

use forge_types::Redacted;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestrictionChange {
    pub viewer_id: String,
    pub term: RestrictionTerm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RestrictionTerm {
    Lifted,
    Permanent,
    Until {
        #[serde(with = "time::serde::rfc3339")]
        ends_at: OffsetDateTime,
    },
    Unknown,
}

impl RestrictionChange {
    pub const KEY: &'static str = "_restriction";

    pub fn read(payload: &serde_json::Value) -> Option<Self> {
        let change: Self = serde_json::from_value(payload.get(Self::KEY)?.clone()).ok()?;
        (!change.viewer_id.is_empty()).then_some(change)
    }

    pub fn attach(&self, payload: &mut serde_json::Value) {
        if let (Some(fields), Ok(envelope)) = (payload.as_object_mut(), serde_json::to_value(self))
        {
            fields.insert(Self::KEY.to_owned(), envelope);
        }
    }
}

impl fmt::Debug for RestrictionChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestrictionChange")
            .field("viewer_id", &Redacted)
            .field("term", &self.term)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    const VIEWER_ID: &str = "viewer-4001";

    fn change(term: RestrictionTerm) -> RestrictionChange {
        RestrictionChange {
            viewer_id: VIEWER_ID.to_owned(),
            term,
        }
    }

    fn until() -> RestrictionTerm {
        RestrictionTerm::Until {
            ends_at: OffsetDateTime::from_unix_timestamp(1_793_298_600).unwrap(),
        }
    }

    fn attached_with_empty_viewer_id() -> serde_json::Value {
        let mut payload = json!({});
        RestrictionChange {
            viewer_id: String::new(),
            term: RestrictionTerm::Permanent,
        }
        .attach(&mut payload);
        payload
    }

    mod attach {
        use super::*;

        #[test]
        fn round_trips_every_term_through_read() {
            let terms = [
                RestrictionTerm::Lifted,
                RestrictionTerm::Permanent,
                until(),
                RestrictionTerm::Unknown,
            ];

            let read: Vec<Option<RestrictionChange>> = terms
                .iter()
                .map(|term| {
                    let mut payload = json!({"reason": "spam"});
                    change(*term).attach(&mut payload);
                    RestrictionChange::read(&payload)
                })
                .collect();

            let expected: Vec<Option<RestrictionChange>> =
                terms.iter().map(|term| Some(change(*term))).collect();
            assert_eq!(read, expected);
        }

        #[test]
        fn keeps_existing_event_fields() {
            let mut payload = json!({"reason": "spam"});

            change(RestrictionTerm::Permanent).attach(&mut payload);

            assert_eq!(payload["reason"], json!("spam"));
        }
    }

    mod read {
        use super::*;

        #[rstest]
        #[case::missing_envelope(json!({}))]
        #[case::unknown_term(
            json!({RestrictionChange::KEY: {"viewer_id": VIEWER_ID, "term": {"state": "forever"}}})
        )]
        #[case::empty_viewer_id(attached_with_empty_viewer_id())]
        fn returns_none(#[case] payload: serde_json::Value) {
            assert_eq!(RestrictionChange::read(&payload), None);
        }
    }

    mod debug {
        use super::*;

        #[test]
        fn hides_viewer_id() {
            let rendered = format!("{:?}", change(RestrictionTerm::Permanent));

            assert!(!rendered.contains(VIEWER_ID), "{rendered}");
        }

        #[test]
        fn keeps_term() {
            let rendered = format!("{:?}", change(RestrictionTerm::Permanent));

            assert!(rendered.contains("Permanent"), "{rendered}");
        }
    }
}
