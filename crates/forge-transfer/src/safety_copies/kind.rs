use std::ffi::OsStr;

use time::OffsetDateTime;

use crate::bundle::naming::{
    FILE_PREFIX, LEGACY_ARCHIVE_EXTENSION, PRE_PACK_PREFIX, PRE_RESTORE_PREFIX, PRE_SETUP_PREFIX,
    PRE_UPDATE_SNAPSHOT_EXTENSION, stamp_of,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum SafetyCopyKind {
    Restore,
    Pack,
    Setup,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Classified {
    pub(crate) kind: SafetyCopyKind,
    pub(crate) created_at: OffsetDateTime,
}

pub(crate) fn classify(name: &OsStr, is_dir: bool) -> Option<Classified> {
    let name = name.to_str()?;
    let archive_suffix = format!(".{LEGACY_ARCHIVE_EXTENSION}");
    let update_suffix = format!(".{PRE_UPDATE_SNAPSHOT_EXTENSION}");
    let (kind, rest) = if is_dir {
        (
            SafetyCopyKind::Restore,
            name.strip_prefix(PRE_RESTORE_PREFIX)?,
        )
    } else if let Some(rest) = name.strip_prefix(PRE_PACK_PREFIX) {
        (SafetyCopyKind::Pack, rest.strip_suffix(&archive_suffix)?)
    } else if let Some(rest) = name.strip_prefix(PRE_SETUP_PREFIX) {
        (SafetyCopyKind::Setup, rest.strip_suffix(&archive_suffix)?)
    } else {
        (
            SafetyCopyKind::Update,
            name.strip_prefix(FILE_PREFIX)?
                .strip_suffix(&update_suffix)?,
        )
    };
    let created_at = stamp_of(rest.strip_prefix('-')?)?;
    Some(Classified { kind, created_at })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use time::{Date, Month, PrimitiveDateTime, Time};

    use super::{SafetyCopyKind, classify};

    fn stamped_at() -> time::OffsetDateTime {
        PrimitiveDateTime::new(
            Date::from_calendar_date(2026, Month::October, 22).unwrap(),
            Time::from_hms(9, 5, 7).unwrap(),
        )
        .assume_utc()
    }

    mod classify {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::restore(
            "forge-pre-restore-20261022-090507Z-a1b2c3",
            true,
            SafetyCopyKind::Restore
        )]
        #[case::pack(
            "forge-pre-pack-20261022-090507Z-a1b2c3.tar.gz",
            false,
            SafetyCopyKind::Pack
        )]
        #[case::setup(
            "forge-pre-setup-20261022-090507Z-a1b2c3.tar.gz",
            false,
            SafetyCopyKind::Setup
        )]
        #[case::update(
            "forge-backup-20261022-090507Z-a1b2c3.pre-update.db",
            false,
            SafetyCopyKind::Update
        )]
        fn returns_kind_and_stamp(
            #[case] name: &str,
            #[case] is_dir: bool,
            #[case] kind: SafetyCopyKind,
        ) {
            let classified = classify(OsStr::new(name), is_dir).unwrap();

            assert_eq!(
                (classified.kind, classified.created_at),
                (kind, stamped_at())
            );
        }

        #[rstest]
        #[case::full_bundle("forge-backup-20261022-090507Z-a1b2c3.forgebundle", false)]
        #[case::pack_partial("forge-pre-pack-20261022-090507Z-a1b2c3.tar.gz.partial", false)]
        #[case::setup_partial("forge-pre-setup-20261022-090507Z-a1b2c3.tar.gz.partial", false)]
        #[case::restore_as_file("forge-pre-restore-20261022-090507Z-a1b2c3", false)]
        #[case::pack_as_dir("forge-pre-pack-20261022-090507Z-a1b2c3.tar.gz", true)]
        fn returns_none_for_non_safety_copy(#[case] name: &str, #[case] is_dir: bool) {
            assert!(classify(OsStr::new(name), is_dir).is_none());
        }

        #[rstest]
        #[case::missing_zone("forge-pre-restore-20261022-090507-a1b2c3", true)]
        #[case::missing_separator("forge-pre-restore20261022-090507Z-a1b2c3", true)]
        #[case::month_13("forge-pre-pack-20261340-090507Z-a1b2c3.tar.gz", false)]
        fn returns_none_when_stamp_unparseable(#[case] name: &str, #[case] is_dir: bool) {
            assert!(classify(OsStr::new(name), is_dir).is_none());
        }
    }
}
