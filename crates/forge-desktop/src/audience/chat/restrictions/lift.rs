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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_platform_core::{BanDuration, UnbanAbility, UnbanRefusal};
    use time::OffsetDateTime;

    use super::{LiftKind, RestrictionLift};
    use crate::audience::chat::restrictions::book::Restriction;

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid instant")
    }

    fn restricted(duration: BanDuration, unban: UnbanAbility) -> Restriction {
        Restriction::Restricted { duration, unban }
    }

    #[test]
    fn a_running_timeout_lifts_by_removing_it_and_a_permanent_ban_by_unbanning() {
        let refused = UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge);
        let later = BanDuration::Until(now() + Duration::from_secs(60));
        for (restriction, expected) in [
            (
                restricted(later, UnbanAbility::Allowed),
                (LiftKind::RemoveTimeout, None),
            ),
            (
                restricted(BanDuration::Permanent, UnbanAbility::Allowed),
                (LiftKind::Unban, None),
            ),
            (
                restricted(BanDuration::Permanent, refused),
                (LiftKind::Unban, Some(UnbanRefusal::BannedOutsideForge)),
            ),
        ] {
            let lift = RestrictionLift::of(restriction, now()).expect("a lift is offered");

            assert_eq!((lift.kind, lift.refusal), expected, "{restriction:?}");
        }
    }

    #[test]
    fn nothing_is_offered_to_lift_for_a_clear_viewer_or_a_timeout_that_has_ended() {
        for restriction in [
            Restriction::Clear,
            restricted(BanDuration::Until(now()), UnbanAbility::Allowed),
            restricted(
                BanDuration::Until(now() - Duration::from_secs(1)),
                UnbanAbility::Allowed,
            ),
        ] {
            assert_eq!(
                RestrictionLift::of(restriction, now()),
                None,
                "{restriction:?}"
            );
        }
    }

    #[test]
    fn only_a_refused_lift_carries_a_note_saying_why() {
        let notes = [
            UnbanAbility::Allowed,
            UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge),
        ]
        .map(|unban| {
            RestrictionLift::of(restricted(BanDuration::Permanent, unban), now())
                .expect("a lift is offered")
                .refusal_note()
                .is_some()
        });

        assert_eq!(notes, [false, true]);
    }
}
