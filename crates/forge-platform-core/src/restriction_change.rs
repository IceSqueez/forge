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
