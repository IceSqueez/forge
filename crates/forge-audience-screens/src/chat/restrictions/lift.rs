use forge_components::{Icon, ToastKind, tr};
use forge_platform_core::{BanDuration, UnbanAbility, UnbanRefusal};
use time::OffsetDateTime;

use super::book::Restriction;
use crate::chat::ban_labels::refusal_label;
use forge_ui_base::RepoFailure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiftKind {
    RemoveTimeout,
    Unban,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RestrictionLift {
    kind: LiftKind,
    pub(crate) refusal: Option<UnbanRefusal>,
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
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::{LiftKind, RestrictionLift};
    use crate::chat::restrictions::book::Restriction;

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid instant")
    }

    fn restricted(duration: BanDuration, unban: UnbanAbility) -> Restriction {
        Restriction::Restricted { duration, unban }
    }

    fn refused() -> UnbanAbility {
        UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge)
    }

    #[rstest]
    #[case::running_timeout(
        restricted(BanDuration::Until(now() + Duration::from_secs(60)), UnbanAbility::Allowed),
        LiftKind::RemoveTimeout
    )]
    #[case::permanent_ban(
        restricted(BanDuration::Permanent, UnbanAbility::Allowed),
        LiftKind::Unban
    )]
    #[case::refused_permanent_ban(restricted(BanDuration::Permanent, refused()), LiftKind::Unban)]
    fn offers_lift_kind(#[case] restriction: Restriction, #[case] expected: LiftKind) {
        let lift = RestrictionLift::of(restriction, now()).expect("lift is offered");

        assert_eq!(lift.kind, expected);
    }

    #[rstest]
    #[case::clear(Restriction::Clear)]
    #[case::timeout_ending_now(restricted(BanDuration::Until(now()), UnbanAbility::Allowed))]
    #[case::timeout_ended(restricted(
        BanDuration::Until(now() - Duration::from_secs(1)),
        UnbanAbility::Allowed
    ))]
    fn offers_nothing_without_running_restriction(#[case] restriction: Restriction) {
        assert_eq!(RestrictionLift::of(restriction, now()), None);
    }

    #[rstest]
    #[case::allowed(UnbanAbility::Allowed, None)]
    #[case::refused(refused(), Some(UnbanRefusal::BannedOutsideForge))]
    fn carries_refusal_of_ban(#[case] unban: UnbanAbility, #[case] expected: Option<UnbanRefusal>) {
        let lift = RestrictionLift::of(restricted(BanDuration::Permanent, unban), now())
            .expect("lift is offered");

        assert_eq!(lift.refusal, expected);
    }

    #[rstest]
    #[case::allowed(UnbanAbility::Allowed, false)]
    #[case::refused(refused(), true)]
    fn refusal_note_shown_only_when_refused(#[case] unban: UnbanAbility, #[case] noted: bool) {
        let lift = RestrictionLift::of(restricted(BanDuration::Permanent, unban), now())
            .expect("lift is offered");

        assert_eq!(lift.refusal_note().is_some(), noted);
    }
}
