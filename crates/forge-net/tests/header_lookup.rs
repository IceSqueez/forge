use forge_net::HeaderLookup;
use rstest::rstest;

const HEADERS: [(&str, &str); 2] = [("Retry-After", "5"), ("X-RateLimit-Scope", "global")];

#[rstest]
#[case::lower("retry-after", "5")]
#[case::upper("RETRY-AFTER", "5")]
#[case::canonical("Retry-After", "5")]
#[case::other_header("x-ratelimit-scope", "global")]
fn matches_name_ignoring_ascii_case(#[case] query: &str, #[case] expected: &str) {
    assert_eq!(HEADERS.header_value(query), Some(expected));
}

#[rstest]
#[case::different_name("x-ratelimit-global")]
#[case::prefix_only("retry-afte")]
fn returns_none_for_unknown_name(#[case] query: &str) {
    assert_eq!(HEADERS.header_value(query), None);
}

#[test]
fn returns_first_value_for_duplicate_names() {
    let headers = [
        ("retry-after", "1"),
        ("Retry-After", "2"),
        ("RETRY-AFTER", "3"),
    ];
    assert_eq!(headers.header_value("retry-after"), Some("1"));
}
