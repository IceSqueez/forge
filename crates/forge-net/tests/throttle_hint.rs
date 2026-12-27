use std::time::{Duration, SystemTime, UNIX_EPOCH};

use forge_net::{
    MAX_REMOTE_COOLDOWN, ThrottleHint, ThrottleHintFamily, ThrottleScope, parse_retry_after,
    parse_throttle_hint,
};
use rstest::rstest;

const HTTP_DATE_NOW_EPOCH_SECS: u64 = 784_111_777;
const TWITCH_NOW_EPOCH_SECS: u64 = 1_700_000_000;
const CEILING_SECS: u64 = MAX_REMOTE_COOLDOWN.as_secs();

fn at_epoch(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn millis(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn hint(headers: &[(&str, &str)], family: ThrottleHintFamily) -> ThrottleHint {
    parse_throttle_hint(headers, family, at_epoch(TWITCH_NOW_EPOCH_SECS))
}

fn bucket(wait: Option<Duration>) -> ThrottleHint {
    ThrottleHint {
        wait,
        scope: ThrottleScope::Bucket,
    }
}

mod parse_retry_after {
    use super::*;

    fn parsed(value: &str) -> Option<Duration> {
        parse_retry_after(value, at_epoch(HTTP_DATE_NOW_EPOCH_SECS))
    }

    #[rstest]
    #[case::zero("0", Duration::ZERO)]
    #[case::integer("5", secs(5))]
    #[case::padded("  5  ", secs(5))]
    #[case::tab_crlf("\t7\r\n", secs(7))]
    #[case::fraction("1.5", millis(1500))]
    #[case::leading_zero_fraction("0.25", millis(250))]
    #[case::trailing_dot("2.", secs(2))]
    #[case::leading_dot(".5", millis(500))]
    fn accepts_delay_seconds(#[case] value: &str, #[case] expected: Duration) {
        assert_eq!(parsed(value), Some(expected));
    }

    #[rstest]
    #[case::empty("")]
    #[case::blank("   ")]
    #[case::plus_sign("+5")]
    #[case::minus_sign("-5")]
    #[case::nan("nan")]
    #[case::nan_mixed_case("NaN")]
    #[case::inf("inf")]
    #[case::infinity("infinity")]
    #[case::exponent("1e3")]
    #[case::exponent_upper("1E3")]
    #[case::double_dot("1..5")]
    #[case::two_dots("1.2.3")]
    #[case::lone_dot(".")]
    #[case::unit_suffix("5s")]
    #[case::inner_space("5 5")]
    #[case::fullwidth_digit("\u{ff15}")]
    #[case::word("soon")]
    fn rejects_invalid_delay_seconds(#[case] value: &str) {
        assert_eq!(parsed(value), None);
    }

    #[rstest]
    #[case::below((CEILING_SECS - 1).to_string(), secs(CEILING_SECS - 1))]
    #[case::at(CEILING_SECS.to_string(), MAX_REMOTE_COOLDOWN)]
    #[case::above((CEILING_SECS + 1).to_string(), MAX_REMOTE_COOLDOWN)]
    #[case::u64_max(u64::MAX.to_string(), MAX_REMOTE_COOLDOWN)]
    #[case::u64_overflow("18446744073709551616".to_owned(), MAX_REMOTE_COOLDOWN)]
    #[case::huge("99999999999999999999999999999999".to_owned(), MAX_REMOTE_COOLDOWN)]
    #[case::huge_fraction("99999999999999999999999999999999.5".to_owned(), MAX_REMOTE_COOLDOWN)]
    fn clamps_delay_seconds_to_ceiling(#[case] value: String, #[case] expected: Duration) {
        assert_eq!(parsed(&value), Some(expected));
    }

    #[rstest]
    #[case::imf_fixdate("Sun, 06 Nov 1994 08:49:47 GMT")]
    #[case::rfc850("Sunday, 06-Nov-94 08:49:47 GMT")]
    #[case::asctime("Sun Nov  6 08:49:47 1994")]
    #[case::padded("  Sun, 06 Nov 1994 08:49:47 GMT  ")]
    fn http_date_yields_remaining_time(#[case] value: &str) {
        assert_eq!(parsed(value), Some(secs(10)));
    }

    #[rstest]
    #[case::now("Sun, 06 Nov 1994 08:49:37 GMT")]
    #[case::past("Sun, 06 Nov 1994 08:49:36 GMT")]
    #[case::epoch("Thu, 01 Jan 1970 00:00:00 GMT")]
    fn returns_zero_when_http_date_not_in_future(#[case] value: &str) {
        assert_eq!(parsed(value), Some(Duration::ZERO));
    }

    #[test]
    fn clamps_http_date_beyond_ceiling() {
        assert_eq!(
            parsed("Sun, 06 Nov 1994 10:49:37 GMT"),
            Some(MAX_REMOTE_COOLDOWN)
        );
    }

    #[rstest]
    #[case::missing_zone("Sun, 06 Nov 1994 08:49:47")]
    #[case::invalid_day("Sun, 32 Nov 1994 08:49:47 GMT")]
    #[case::iso8601("1994-11-06T08:49:47Z")]
    #[case::word("tomorrow")]
    fn rejects_malformed_http_date(#[case] value: &str) {
        assert_eq!(parsed(value), None);
    }
}

mod retry_after_family {
    use super::*;

    #[test]
    fn reads_retry_after_with_bucket_scope() {
        assert_eq!(
            hint(&[("Retry-After", "12")], ThrottleHintFamily::RetryAfter),
            bucket(Some(secs(12)))
        );
    }

    #[rstest]
    #[case::reset_epoch(vec![("ratelimit-reset", "1700000030")])]
    #[case::reset_after(vec![("x-ratelimit-reset-after", "3")])]
    #[case::bogus_value(vec![("retry-after", "bogus")])]
    #[case::none(vec![])]
    fn reports_no_wait_without_retry_after(#[case] headers: Vec<(&str, &str)>) {
        assert_eq!(hint(&headers, ThrottleHintFamily::RetryAfter), bucket(None));
    }

    #[test]
    fn ignores_global_marker() {
        let headers = [("retry-after", "4"), ("x-ratelimit-global", "true")];
        assert_eq!(
            hint(&headers, ThrottleHintFamily::RetryAfter).scope,
            ThrottleScope::Bucket
        );
    }
}

mod reset_epoch_family {
    use super::*;

    fn reset_hint(reset: &str) -> ThrottleHint {
        hint(
            &[("Ratelimit-Reset", reset)],
            ThrottleHintFamily::ResetEpochSeconds,
        )
    }

    #[rstest]
    #[case::in_30s("1700000030", secs(30))]
    #[case::padded(" 1700000001 ", secs(1))]
    #[case::fractional("1700000030.5", millis(30_500))]
    #[case::below_ceiling("1700003599", secs(3599))]
    fn resolves_future_reset_against_now(#[case] reset: &str, #[case] expected: Duration) {
        assert_eq!(reset_hint(reset), bucket(Some(expected)));
    }

    #[rstest]
    #[case::now("1700000000")]
    #[case::past("1699999990")]
    #[case::zero("0")]
    fn returns_zero_for_past_reset(#[case] reset: &str) {
        assert_eq!(reset_hint(reset), bucket(Some(Duration::ZERO)));
    }

    #[rstest]
    #[case::at_ceiling("1700003600")]
    #[case::over_ceiling("1700003601")]
    #[case::far("17000000000000")]
    #[case::u64_max("18446744073709551615")]
    #[case::overflow("99999999999999999999")]
    fn clamps_far_reset_to_ceiling(#[case] reset: &str) {
        assert_eq!(reset_hint(reset), bucket(Some(MAX_REMOTE_COOLDOWN)));
    }

    #[test]
    fn prefers_reset_over_retry_after() {
        let headers = [("retry-after", "7"), ("ratelimit-reset", "1700000030")];
        assert_eq!(
            hint(&headers, ThrottleHintFamily::ResetEpochSeconds).wait,
            Some(secs(30))
        );
    }

    #[rstest]
    #[case::absent(vec![("retry-after", "7")])]
    #[case::empty(vec![("ratelimit-reset", ""), ("retry-after", "7")])]
    #[case::negative(vec![("ratelimit-reset", "-1700000030"), ("retry-after", "7")])]
    #[case::exponent(vec![("ratelimit-reset", "1e9"), ("retry-after", "7")])]
    #[case::http_date(vec![("ratelimit-reset", "Sun, 06 Nov 1994 08:49:47 GMT"), ("retry-after", "7")])]
    fn falls_back_to_retry_after(#[case] headers: Vec<(&str, &str)>) {
        assert_eq!(
            hint(&headers, ThrottleHintFamily::ResetEpochSeconds).wait,
            Some(secs(7))
        );
    }

    #[rstest]
    #[case::none(vec![])]
    #[case::bad_reset(vec![("ratelimit-reset", "soon")])]
    #[case::both_bad(vec![("ratelimit-reset", "soon"), ("retry-after", "later")])]
    fn reports_no_wait_without_usable_hint(#[case] headers: Vec<(&str, &str)>) {
        assert_eq!(
            hint(&headers, ThrottleHintFamily::ResetEpochSeconds),
            bucket(None)
        );
    }
}

mod reset_after_family {
    use super::*;

    fn scope(headers: &[(&str, &str)]) -> ThrottleScope {
        hint(headers, ThrottleHintFamily::ResetAfterSeconds).scope
    }

    fn wait(headers: &[(&str, &str)]) -> Option<Duration> {
        hint(headers, ThrottleHintFamily::ResetAfterSeconds).wait
    }

    #[rstest]
    #[case::scope_header(vec![("X-RateLimit-Scope", "global")])]
    #[case::padded_upper_scope(vec![("x-ratelimit-scope", " GLOBAL ")])]
    #[case::capitalised_scope(vec![("x-ratelimit-scope", "Global")])]
    #[case::global_flag(vec![("X-RateLimit-Global", "true")])]
    #[case::padded_flag(vec![("x-ratelimit-global", "\tTRUE\r\n")])]
    #[case::flag_overrides_user_scope(vec![("x-ratelimit-scope", "user"), ("x-ratelimit-global", "true")])]
    #[case::scope_overrides_false_flag(vec![("x-ratelimit-scope", "global"), ("x-ratelimit-global", "false")])]
    fn detects_global_scope(#[case] headers: Vec<(&str, &str)>) {
        assert_eq!(scope(&headers), ThrottleScope::Global);
    }

    #[rstest]
    #[case::none(vec![])]
    #[case::user(vec![("x-ratelimit-scope", "user")])]
    #[case::shared(vec![("x-ratelimit-scope", "shared")])]
    #[case::globally(vec![("x-ratelimit-scope", "globally")])]
    #[case::flag_false(vec![("x-ratelimit-global", "false")])]
    #[case::flag_one(vec![("x-ratelimit-global", "1")])]
    fn keeps_bucket_scope(#[case] headers: Vec<(&str, &str)>) {
        assert_eq!(scope(&headers), ThrottleScope::Bucket);
    }

    #[rstest]
    #[case::unscoped(vec![("x-ratelimit-reset-after", "1.5"), ("retry-after", "9")], millis(1500))]
    #[case::user(
        vec![("x-ratelimit-scope", "user"), ("x-ratelimit-reset-after", "2"), ("retry-after", "9")],
        secs(2)
    )]
    #[case::shared(
        vec![("x-ratelimit-scope", "shared"), ("x-ratelimit-reset-after", "2"), ("retry-after", "9")],
        secs(2)
    )]
    fn bucket_scope_prefers_reset_after(
        #[case] headers: Vec<(&str, &str)>,
        #[case] expected: Duration,
    ) {
        assert_eq!(wait(&headers), Some(expected));
    }

    #[rstest]
    #[case::reset_after_missing(vec![("retry-after", "9")])]
    #[case::reset_after_negative(vec![("x-ratelimit-reset-after", "-2"), ("retry-after", "9")])]
    fn bucket_scope_falls_back_to_retry_after(#[case] headers: Vec<(&str, &str)>) {
        assert_eq!(wait(&headers), Some(secs(9)));
    }

    #[rstest]
    #[case::scope_header(
        vec![("x-ratelimit-scope", "global"), ("x-ratelimit-reset-after", "2"), ("retry-after", "9")]
    )]
    #[case::global_flag(
        vec![("x-ratelimit-global", "true"), ("x-ratelimit-reset-after", "2"), ("retry-after", "9")]
    )]
    fn global_scope_prefers_retry_after(#[case] headers: Vec<(&str, &str)>) {
        assert_eq!(wait(&headers), Some(secs(9)));
    }

    #[rstest]
    #[case::retry_after_absent(vec![("x-ratelimit-scope", "global"), ("x-ratelimit-reset-after", "2")])]
    #[case::retry_after_nan(
        vec![("x-ratelimit-scope", "global"), ("x-ratelimit-reset-after", "2"), ("retry-after", "nan")]
    )]
    fn global_scope_uses_reset_after_without_usable_retry_after(
        #[case] headers: Vec<(&str, &str)>,
    ) {
        assert_eq!(wait(&headers), Some(secs(2)));
    }

    #[test]
    fn clamps_reset_after_to_ceiling() {
        assert_eq!(
            wait(&[("x-ratelimit-reset-after", "7200.5")]),
            Some(MAX_REMOTE_COOLDOWN)
        );
    }

    #[rstest]
    #[case::global_scope(vec![("x-ratelimit-scope", "global")], ThrottleScope::Global)]
    #[case::global_flag(
        vec![("x-ratelimit-global", "true"), ("x-ratelimit-reset-after", "x")],
        ThrottleScope::Global
    )]
    #[case::user_scope(vec![("x-ratelimit-scope", "user")], ThrottleScope::Bucket)]
    fn reports_scope_without_wait(
        #[case] headers: Vec<(&str, &str)>,
        #[case] scope: ThrottleScope,
    ) {
        assert_eq!(
            hint(&headers, ThrottleHintFamily::ResetAfterSeconds),
            ThrottleHint { wait: None, scope }
        );
    }
}

mod wait_or {
    use super::*;

    #[rstest]
    #[case::some(secs(3))]
    #[case::zero(Duration::ZERO)]
    fn prefers_hint_over_default(#[case] wait: Duration) {
        assert_eq!(bucket(Some(wait)).wait_or(secs(5)), wait);
    }

    #[rstest]
    #[case::default(secs(5), secs(5))]
    #[case::zero(Duration::ZERO, Duration::ZERO)]
    #[case::below_ceiling(secs(CEILING_SECS - 1), secs(CEILING_SECS - 1))]
    #[case::above_ceiling(secs(CEILING_SECS + 1), MAX_REMOTE_COOLDOWN)]
    #[case::duration_max(Duration::MAX, MAX_REMOTE_COOLDOWN)]
    fn clamps_default_without_hint(#[case] default: Duration, #[case] expected: Duration) {
        assert_eq!(bucket(None).wait_or(default), expected);
    }
}
