use crate::error::SqliteStorageError;

pub(crate) fn decode_u32(column: &str, stored: i64) -> Result<u32, SqliteStorageError> {
    u32::try_from(stored)
        .map_err(|_| SqliteStorageError::Decode(format!("{column} is out of range: {stored}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod decode_u32 {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::zero(0)]
        #[case::u32_max(i64::from(u32::MAX))]
        fn accepts_range_bound(#[case] stored: i64) {
            assert_eq!(
                decode_u32("count", stored).map(i64::from).ok(),
                Some(stored)
            );
        }

        #[rstest]
        #[case::negative(-1)]
        #[case::above_u32_max(i64::from(u32::MAX) + 1)]
        fn rejects_out_of_range_value_naming_column(#[case] stored: i64) {
            let error = decode_u32("step_count", stored).unwrap_err();
            let SqliteStorageError::Decode(detail) = error else {
                panic!("{stored} did not fail as a decode error: {error}");
            };
            assert!(
                detail.contains("step_count") && detail.contains(&stored.to_string()),
                "{detail}"
            );
        }
    }
}
