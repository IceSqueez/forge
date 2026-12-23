use forge_types::{Variant, datetime_from_text};
use time::OffsetDateTime;

#[derive(Debug, thiserror::Error)]
pub(super) enum DatetimeInputError {
    #[error("unix timestamp out of range: {0}")]
    TimestampOutOfRange(#[from] time::error::ComponentRange),

    #[error("cannot parse '{0}' as a datetime or unix timestamp")]
    Unreadable(String),
}

pub(super) fn resolve_datetime(
    v: &Variant,
    stack_interp: &str,
) -> Result<OffsetDateTime, DatetimeInputError> {
    if let Some(dt) = v.as_datetime() {
        return Ok(*dt);
    }
    if let Some(secs) = v.as_int() {
        return Ok(OffsetDateTime::from_unix_timestamp(secs)?);
    }
    let s = stack_interp.trim();
    datetime_from_text(s)
        .or_else(|| {
            s.parse::<i64>()
                .ok()
                .and_then(|ts| OffsetDateTime::from_unix_timestamp(ts).ok())
        })
        .ok_or_else(|| DatetimeInputError::Unreadable(s.to_owned()))
}
