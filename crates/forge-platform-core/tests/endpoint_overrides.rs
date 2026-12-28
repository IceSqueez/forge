#![expect(clippy::panic, reason = "test fixtures assert directly")]
use std::collections::BTreeMap;
use std::ffi::OsString;

use forge_platform_core::{EndpointRefusal, EndpointSurface, PlatformEndpoints, PlatformError};
use forge_test_support::log_capture::{CapturedLine, capture};
use rstest::rstest;
use tracing::Level;

const HTTP_API: EndpointSurface = EndpointSurface::http("FORGE_TEST_API", "https://api.example");
const SOCKET: EndpointSurface =
    EndpointSurface::web_socket("FORGE_TEST_WS", "wss://socket.example/ws");
const OTHER_HTTP: EndpointSurface =
    EndpointSurface::http("FORGE_TEST_OTHER", "https://other.example");
const LATER_SOCKET: EndpointSurface =
    EndpointSurface::web_socket("FORGE_TEST_LATER_WS", "wss://later.example/app");
const LATER_HTTP: EndpointSurface =
    EndpointSurface::http("FORGE_TEST_LATER", "https://later.example/v3");
const ROSTER: &[EndpointSurface] = &[HTTP_API, SOCKET, OTHER_HTTP, LATER_SOCKET, LATER_HTTP];

fn lookup_from(
    pairs: &[(EndpointSurface, OsString)],
) -> impl Fn(&'static str) -> Option<OsString> + use<> {
    let by_variable: BTreeMap<&'static str, OsString> = pairs
        .iter()
        .map(|(surface, value)| (surface.env_var(), value.clone()))
        .collect();
    move |variable| by_variable.get(variable).cloned()
}

fn resolve_one(surface: EndpointSurface, raw: &str) -> Result<PlatformEndpoints, PlatformError> {
    PlatformEndpoints::resolve(ROSTER, lookup_from(&[(surface, raw.into())]))
}

fn refusal(result: Result<PlatformEndpoints, PlatformError>) -> (&'static str, EndpointRefusal) {
    match result {
        Err(PlatformError::EndpointOverrideRefused { variable, reason }) => (variable, reason),
        Err(other) => panic!("expected EndpointOverrideRefused, got {other:?}"),
        Ok(endpoints) => panic!("expected a refusal, resolved {endpoints:?}"),
    }
}

#[cfg(unix)]
fn non_unicode_value() -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(b"http://127.0.0.1/\xff".to_vec())
}

#[cfg(windows)]
fn non_unicode_value() -> OsString {
    use std::os::windows::ffi::OsStringExt;
    let mut wide: Vec<u16> = "http://127.0.0.1/".encode_utf16().collect();
    wide.push(0xD800);
    OsString::from_wide(&wide)
}

mod defaults {
    use super::*;

    #[rstest]
    #[case::http(HTTP_API, "https://api.example")]
    #[case::web_socket(SOCKET, "wss://socket.example/ws")]
    fn default_answers_surface_declared_default(
        #[case] surface: EndpointSurface,
        #[case] expected: &str,
    ) {
        assert_eq!(PlatformEndpoints::default().base_url(surface), expected);
    }

    #[test]
    fn default_reports_no_override() {
        assert_eq!(PlatformEndpoints::default().overridden().count(), 0);
    }

    #[test]
    fn resolve_without_variables_equals_default() {
        let resolved = PlatformEndpoints::resolve(ROSTER, |_| None).unwrap();
        assert_eq!(resolved, PlatformEndpoints::default());
    }

    #[test]
    fn variable_of_surface_outside_roster_is_ignored() {
        let lookup = lookup_from(&[(HTTP_API, "http://10.0.0.1".into())]);
        let endpoints = PlatformEndpoints::resolve(&[SOCKET], lookup).unwrap();
        assert_eq!(endpoints, PlatformEndpoints::default());
    }

    #[test]
    fn empty_value_counts_as_unset() {
        let endpoints = PlatformEndpoints::resolve(ROSTER, |_| Some(OsString::new())).unwrap();
        assert_eq!(endpoints, PlatformEndpoints::default());
    }
}

mod loopback_override {
    use super::*;

    #[rstest]
    #[case::trailing_slash_dropped(HTTP_API, "http://127.0.0.1:8080/", "http://127.0.0.1:8080")]
    #[case::whole_loopback_block(
        LATER_HTTP,
        "http://127.255.255.254:9/youtube/v3/",
        "http://127.255.255.254:9/youtube/v3"
    )]
    #[case::ipv6_loopback(HTTP_API, "https://[::1]:8443", "https://[::1]:8443")]
    #[case::fullwidth_localhost(
        HTTP_API,
        "http://\u{FF4C}\u{FF4F}\u{FF43}\u{FF41}\u{FF4C}\u{FF48}\u{FF4F}\u{FF53}\u{FF54}:7",
        "http://localhost:7"
    )]
    #[case::web_socket(SOCKET, "ws://127.0.0.1:4000/ws", "ws://127.0.0.1:4000/ws")]
    fn resolves_to_parsers_serialization(
        #[case] surface: EndpointSurface,
        #[case] raw: &str,
        #[case] expected: &str,
    ) {
        let endpoints = resolve_one(surface, raw).unwrap();
        assert_eq!(endpoints.base_url(surface), expected);
    }

    #[test]
    fn lists_only_named_surface_as_overridden() {
        let endpoints = resolve_one(OTHER_HTTP, "http://127.0.0.1:5000").unwrap();

        let overridden: Vec<(EndpointSurface, &str)> = endpoints.overridden().collect();

        assert_eq!(overridden, [(OTHER_HTTP, "http://127.0.0.1:5000")]);
    }

    #[test]
    fn leaves_other_surfaces_at_default() {
        let endpoints = resolve_one(OTHER_HTTP, "http://127.0.0.1:5000").unwrap();
        let untouched = PlatformEndpoints::default();

        for surface in ROSTER
            .iter()
            .copied()
            .filter(|surface| *surface != OTHER_HTTP)
        {
            assert_eq!(endpoints.base_url(surface), untouched.base_url(surface));
        }
    }
}

mod refusal {
    use super::*;

    fn refused_for(surface: EndpointSurface, raw: &str) -> EndpointRefusal {
        let (variable, reason) = refusal(resolve_one(surface, raw));
        assert_eq!(variable, surface.env_var());
        reason
    }

    #[rstest]
    #[case::public_host(OTHER_HTTP, "https://discord.com/api")]
    #[case::just_below_loopback_block(HTTP_API, "http://126.255.255.255")]
    #[case::just_above_loopback_block(HTTP_API, "http://128.0.0.0")]
    #[case::ipv4_mapped_loopback(HTTP_API, "http://[::ffff:127.0.0.1]")]
    #[case::localhost_trailing_dot(HTTP_API, "http://localhost.")]
    #[case::loopback_lookalike_host(HTTP_API, "http://127.0.0.1.nip.io")]
    fn refuses_non_loopback_host(#[case] surface: EndpointSurface, #[case] raw: &str) {
        assert_eq!(refused_for(surface, raw), EndpointRefusal::NotLoopback);
    }

    #[rstest]
    #[case::user_before_foreign_host("http://127.0.0.1@evil.com")]
    #[case::password_only("http://:p@127.0.0.1")]
    fn refuses_embedded_credentials(#[case] raw: &str) {
        assert_eq!(
            refused_for(HTTP_API, raw),
            EndpointRefusal::EmbeddedCredentials
        );
    }

    #[rstest]
    #[case::web_socket_on_http(OTHER_HTTP, "wss://127.0.0.1/api")]
    #[case::http_on_web_socket(SOCKET, "http://127.0.0.1")]
    #[case::host_read_as_scheme(HTTP_API, "localhost:8080")]
    fn refuses_scheme_mismatch(#[case] surface: EndpointSurface, #[case] raw: &str) {
        assert_eq!(refused_for(surface, raw), EndpointRefusal::SchemeMismatch);
    }

    #[rstest]
    #[case::query(HTTP_API, "http://127.0.0.1/?x=1")]
    #[case::empty_query(HTTP_API, "http://127.0.0.1/?")]
    #[case::fragment(SOCKET, "ws://127.0.0.1/ws#frag")]
    fn refuses_query_or_fragment(#[case] surface: EndpointSurface, #[case] raw: &str) {
        assert_eq!(refused_for(surface, raw), EndpointRefusal::QueryOrFragment);
    }

    #[test]
    fn refuses_value_without_scheme() {
        assert_eq!(
            refused_for(HTTP_API, "127.0.0.1:8080"),
            EndpointRefusal::Malformed
        );
    }

    #[test]
    fn refuses_non_unicode_value() {
        let lookup = lookup_from(&[(LATER_HTTP, non_unicode_value())]);

        let (variable, reason) = refusal(PlatformEndpoints::resolve(ROSTER, lookup));

        assert_eq!(
            (variable, reason),
            (LATER_HTTP.env_var(), EndpointRefusal::NotUnicode)
        );
    }

    #[test]
    fn names_first_invalid_surface_in_roster_order() {
        let lookup = lookup_from(&[
            (LATER_SOCKET, "http://127.0.0.1".into()),
            (HTTP_API, "http://127.0.0.1:1".into()),
            (LATER_HTTP, "http://10.0.0.1".into()),
            (SOCKET, "ws://10.0.0.1".into()),
        ]);

        let (variable, reason) = refusal(PlatformEndpoints::resolve(ROSTER, lookup));

        assert_eq!(
            (variable, reason),
            (SOCKET.env_var(), EndpointRefusal::NotLoopback)
        );
    }

    #[test]
    fn text_names_variable_without_echoing_value() {
        let text = resolve_one(
            HTTP_API,
            "http://sentinel-user:sentinel-secret-7f3a@127.0.0.1",
        )
        .unwrap_err()
        .to_string();

        assert!(text.contains(HTTP_API.env_var()), "{text:?}");
        assert!(!text.contains("sentinel"), "{text:?}");
    }
}

mod logging {
    use super::*;

    #[test]
    fn override_emits_one_warn_naming_every_overridden_variable() {
        let lookup = lookup_from(&[
            (HTTP_API, "http://127.0.0.1:1".into()),
            (LATER_SOCKET, "ws://localhost:2/app".into()),
        ]);

        let (result, lines) = capture(Level::TRACE, || PlatformEndpoints::resolve(ROSTER, lookup));

        result.unwrap();
        let warns: Vec<&CapturedLine> = lines.iter().filter(|l| l.level == Level::WARN).collect();
        assert_eq!(warns.len(), 1, "expected exactly one WARN");
        let surfaces = warns[0].field("surfaces");
        for surface in [HTTP_API, LATER_SOCKET] {
            assert!(
                surfaces.is_some_and(|s| s.contains(surface.env_var())),
                "{surfaces:?} misses {}",
                surface.env_var()
            );
        }
    }

    #[test]
    fn resolve_without_override_emits_no_log_line() {
        let (result, lines) = capture(Level::TRACE, || {
            PlatformEndpoints::resolve(ROSTER, |_| None)
        });

        result.unwrap();
        assert!(lines.is_empty(), "captured {} lines", lines.len());
    }
}
