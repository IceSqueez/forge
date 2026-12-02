use forge_components::{Icon, ToastKind, tr};
use forge_platform_core::{BanDuration, UnbanAbility, UnbanRefusal};
use time::OffsetDateTime;

use super::book::Restriction;
use crate::audience::chat::ban_labels::refusal_label;
use crate::shared::repo_failure::RepoFailure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiftKind {
    RemoveTimeout,
    Unban,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RestrictionLift {
    pub kind: LiftKind,
    pub refusal: Option<UnbanRefusal>,
}

impl RestrictionLift {
    pub(crate) fn of(restriction: Restriction, now: OffsetDateTime) -> Option<Self> {
        let Restriction::Restricted { duration, unban } = restriction else {
            return None;
        };
        let kind = match duration {
            BanDuration::Until(end) if end <= now => return None,
            BanDuration::Until(_) => LiftKind::RemoveTimeout,
            BanDuration::Permanent => LiftKind::Unban,
        };
        let refusal = match unban {
            UnbanAbility::Allowed => None,
            UnbanAbility::Refused(refusal) => Some(refusal),
        };
        Some(Self { kind, refusal })
    }

    pub(crate) fn label(self) -> String {
        match self.kind {
            LiftKind::RemoveTimeout => tr!("chat_lift_timeout"),
            LiftKind::Unban => tr!("chat_banned_unban"),
        }
    }

    pub(crate) fn icon(self) -> Icon {
        match self.kind {
            LiftKind::RemoveTimeout => Icon::ClockCheck,
            LiftKind::Unban => Icon::UserCheck,
        }
    }

    pub(crate) fn refusal_note(self) -> Option<String> {
        self.refusal.map(refusal_label)
    }

    pub(crate) fn toast(self, outcome: Result<(), RepoFailure>) -> (ToastKind, String) {
        match (self.kind, outcome) {
            (LiftKind::RemoveTimeout, Ok(())) => (ToastKind::Success, tr!("chat_timeout_removed")),
            (LiftKind::Unban, Ok(())) => (ToastKind::Success, tr!("chat_viewer_unbanned")),
            (LiftKind::RemoveTimeout, Err(error)) => (
                ToastKind::Error,
                tr!("chat_lift_timeout_failed", error = error.text()),
            ),
            (LiftKind::Unban, Err(error)) => (
                ToastKind::Error,
                tr!("chat_banned_unban_failed", error = error.text()),
            ),
        }
    }
}
