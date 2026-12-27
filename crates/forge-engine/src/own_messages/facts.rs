use forge_events::{SendOrigin, SenderRole};
use forge_types::{AuthorAccount, EventId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineVerdict {
    ForgeLine,
    UnverifiedOwnLine,
    Genuine,
}

impl LineVerdict {
    pub(crate) fn is_forge_line(self) -> bool {
        self == Self::ForgeLine
    }

    pub(crate) fn is_genuine(self) -> bool {
        self == Self::Genuine
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DispatchFact {
    pub(crate) send: EventId,
    pub(crate) origin: SendOrigin,
    pub(crate) acting: Option<SenderRole>,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OutcomeFact {
    Delivered {
        message_id: Option<String>,
        acting: Option<SenderRole>,
        text: String,
    },
    Unknown,
    NotDelivered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ObservedLine<'a> {
    pub(crate) message_id: &'a str,
    pub(crate) account: AuthorAccount,
    pub(crate) mirrored: bool,
    pub(crate) text: &'a str,
}
