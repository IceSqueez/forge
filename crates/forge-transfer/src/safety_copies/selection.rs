use std::collections::{HashMap, HashSet};
use std::ffi::OsString;

use time::{Duration, OffsetDateTime};

use crate::safety_copies::inventory::SafetyCopy;
use crate::safety_copies::kind::SafetyCopyKind;
use crate::safety_copies::settings::SafetyRetention;

#[derive(Debug, Clone, Default)]
pub(crate) struct PruneExemptions {
    pub(crate) names: HashSet<OsString>,
    pub(crate) kinds: HashSet<SafetyCopyKind>,
}

impl PruneExemptions {
    fn covers(&self, copy: &SafetyCopy) -> bool {
        self.kinds.contains(&copy.kind)
            || copy
                .path
                .file_name()
                .is_some_and(|name| self.names.contains(name))
    }
}

pub(crate) fn doomed(
    copies: Vec<SafetyCopy>,
    retention: SafetyRetention,
    now: OffsetDateTime,
    protection: &PruneExemptions,
) -> Vec<SafetyCopy> {
    let mut by_kind: HashMap<SafetyCopyKind, Vec<SafetyCopy>> = HashMap::new();
    for copy in copies {
        by_kind.entry(copy.kind).or_default().push(copy);
    }
    by_kind
        .into_values()
        .flat_map(|group| expired_in_kind(group, retention, now))
        .filter(|copy| !protection.covers(copy))
        .collect()
}

pub(crate) fn everything_unprotected(
    copies: Vec<SafetyCopy>,
    protection: &PruneExemptions,
) -> Vec<SafetyCopy> {
    copies
        .into_iter()
        .filter(|copy| !protection.covers(copy))
        .collect()
}

fn expired_in_kind(
    mut group: Vec<SafetyCopy>,
    retention: SafetyRetention,
    now: OffsetDateTime,
) -> Vec<SafetyCopy> {
    group.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.path.cmp(&b.path))
    });
    match retention {
        SafetyRetention::Never => Vec::new(),
        SafetyRetention::KeepNewest(keep) => group.into_iter().skip(keep as usize).collect(),
        SafetyRetention::DeleteAfterDays(days) => {
            let cutoff = now - Duration::days(i64::from(days));
            group
                .into_iter()
                .enumerate()
                .filter(|(rank, copy)| *rank > 0 && copy.created_at < cutoff)
                .map(|(_, copy)| copy)
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::path::PathBuf;

    use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time};

    use super::{PruneExemptions, doomed, everything_unprotected};
    use crate::safety_copies::inventory::SafetyCopy;
    use crate::safety_copies::kind::SafetyCopyKind;
    use crate::safety_copies::settings::SafetyRetention;

    const KEEP: u32 = 2;
    const DAYS: u32 = 30;

    fn now() -> OffsetDateTime {
        PrimitiveDateTime::new(
            Date::from_calendar_date(2026, Month::October, 22).unwrap(),
            Time::from_hms(12, 0, 0).unwrap(),
        )
        .assume_utc()
    }

    fn copy(name: &str, kind: SafetyCopyKind, age: Duration) -> SafetyCopy {
        SafetyCopy {
            path: PathBuf::from("backups").join(name),
            kind,
            created_at: now() - age,
            bytes: 1,
        }
    }

    fn names(copies: Vec<SafetyCopy>) -> BTreeSet<String> {
        copies
            .into_iter()
            .map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn cutoff_age() -> Duration {
        Duration::days(i64::from(DAYS))
    }

    mod keep_newest {
        use super::*;

        #[test]
        fn condemns_copies_beyond_newest_n_per_kind() {
            let copies = vec![
                copy("pack-a", SafetyCopyKind::Pack, Duration::hours(1)),
                copy("pack-b", SafetyCopyKind::Pack, Duration::hours(2)),
                copy("pack-c", SafetyCopyKind::Pack, Duration::hours(3)),
                copy("pack-d", SafetyCopyKind::Pack, Duration::hours(4)),
                copy("setup-a", SafetyCopyKind::Setup, Duration::days(400)),
                copy("setup-b", SafetyCopyKind::Setup, Duration::days(500)),
            ];

            let condemned = doomed(
                copies,
                SafetyRetention::KeepNewest(KEEP),
                now(),
                &PruneExemptions::default(),
            );

            assert_eq!(names(condemned), set(&["pack-c", "pack-d"]));
        }

        #[test]
        fn ranks_by_stamp_not_listing_order() {
            let copies = vec![
                copy("oldest", SafetyCopyKind::Update, Duration::hours(9)),
                copy("newest", SafetyCopyKind::Update, Duration::hours(1)),
                copy("middle", SafetyCopyKind::Update, Duration::hours(5)),
            ];

            let condemned = doomed(
                copies,
                SafetyRetention::KeepNewest(KEEP),
                now(),
                &PruneExemptions::default(),
            );

            assert_eq!(names(condemned), set(&["oldest"]));
        }

        #[test]
        fn condemns_nothing_at_exactly_n_copies() {
            let copies = vec![
                copy("a", SafetyCopyKind::Pack, Duration::hours(1)),
                copy("b", SafetyCopyKind::Pack, Duration::hours(2)),
            ];

            let condemned = doomed(
                copies,
                SafetyRetention::KeepNewest(KEEP),
                now(),
                &PruneExemptions::default(),
            );

            assert!(condemned.is_empty());
        }
    }

    mod delete_after_days {
        use super::*;

        #[test]
        fn condemns_one_second_past_cutoff_keeps_cutoff() {
            let one_second = Duration::seconds(1);
            let copies = vec![
                copy("fresh", SafetyCopyKind::Pack, Duration::hours(1)),
                copy("at-cutoff", SafetyCopyKind::Pack, cutoff_age()),
                copy(
                    "just-inside",
                    SafetyCopyKind::Pack,
                    cutoff_age() - one_second,
                ),
                copy("just-past", SafetyCopyKind::Pack, cutoff_age() + one_second),
            ];

            let condemned = doomed(
                copies,
                SafetyRetention::DeleteAfterDays(DAYS),
                now(),
                &PruneExemptions::default(),
            );

            assert_eq!(names(condemned), set(&["just-past"]));
        }

        #[test]
        fn keeps_newest_copy_per_kind_when_expired() {
            let copies = vec![
                copy("restore-new", SafetyCopyKind::Restore, Duration::days(90)),
                copy("restore-old", SafetyCopyKind::Restore, Duration::days(91)),
                copy("update-only", SafetyCopyKind::Update, Duration::days(365)),
            ];

            let condemned = doomed(
                copies,
                SafetyRetention::DeleteAfterDays(DAYS),
                now(),
                &PruneExemptions::default(),
            );

            assert_eq!(names(condemned), set(&["restore-old"]));
        }
    }

    mod never_policy {
        use super::*;

        #[test]
        fn condemns_nothing_however_old_or_numerous() {
            let copies = (0..10)
                .map(|day| {
                    copy(
                        &format!("pack-{day}"),
                        SafetyCopyKind::Pack,
                        Duration::days(1000 + day),
                    )
                })
                .collect();

            let condemned = doomed(
                copies,
                SafetyRetention::Never,
                now(),
                &PruneExemptions::default(),
            );

            assert!(condemned.is_empty());
        }
    }

    fn protected_name() -> PruneExemptions {
        PruneExemptions {
            names: [OsString::from("referenced")].into_iter().collect(),
            kinds: Default::default(),
        }
    }

    fn protected_kind() -> PruneExemptions {
        PruneExemptions {
            names: Default::default(),
            kinds: [SafetyCopyKind::Restore].into_iter().collect(),
        }
    }

    mod exemptions {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::protected_name(protected_name(), &["restore-old"])]
        #[case::protected_kind(protected_kind(), &[])]
        fn spare_condemned_copy(#[case] protection: PruneExemptions, #[case] expected: &[&str]) {
            let copies = vec![
                copy("restore-new", SafetyCopyKind::Restore, Duration::hours(1)),
                copy("referenced", SafetyCopyKind::Restore, Duration::hours(2)),
                copy("restore-old", SafetyCopyKind::Restore, Duration::hours(3)),
            ];

            let condemned = doomed(copies, SafetyRetention::KeepNewest(1), now(), &protection);

            assert_eq!(names(condemned), set(expected));
        }
    }

    mod everything_unprotected {
        use rstest::rstest;

        use super::*;

        #[test]
        fn includes_newest_copy_per_kind() {
            let copies = vec![
                copy("pack-only", SafetyCopyKind::Pack, Duration::seconds(1)),
                copy("setup-only", SafetyCopyKind::Setup, Duration::seconds(1)),
            ];

            let condemned = everything_unprotected(copies, &PruneExemptions::default());

            assert_eq!(names(condemned), set(&["pack-only", "setup-only"]));
        }

        #[rstest]
        #[case::by_name(protected_name(), &["restore-new"])]
        #[case::by_kind(protected_kind(), &[])]
        fn spares_protected_copy(#[case] protection: PruneExemptions, #[case] expected: &[&str]) {
            let copies = vec![
                copy("restore-new", SafetyCopyKind::Restore, Duration::hours(1)),
                copy("referenced", SafetyCopyKind::Restore, Duration::hours(2)),
            ];

            let condemned = everything_unprotected(copies, &protection);

            assert_eq!(names(condemned), set(expected));
        }
    }
}
