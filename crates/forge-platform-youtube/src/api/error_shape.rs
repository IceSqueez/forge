use forge_platform_core::PlatformError;

pub(crate) fn redact_platform_error(e: &PlatformError) -> String {
    match e {
        PlatformError::Http { status, .. } => format!("HTTP {status}"),
        PlatformError::Network { reason } => reason.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    const BODY_SENTINEL: &str = "ya29.a0-yt-body-sentinel";

    mod redact {
        use super::*;

        #[rstest]
        #[case::forbidden_json(
            403,
            format!(r#"{{"error":{{"message":"insufficientPermissions","token":"{BODY_SENTINEL}"}}}}"#)
        )]
        #[case::server_error_text(500, BODY_SENTINEL.to_owned())]
        #[case::not_found_empty(404, String::new())]
        fn keeps_status_for_http(#[case] status: u16, #[case] body: String) {
            let rendered = redact_platform_error(&PlatformError::Http { status, body });

            assert!(rendered.contains(&status.to_string()), "{rendered:?}");
        }

        #[rstest]
        #[case::forbidden_json(
            403,
            format!(r#"{{"error":{{"message":"insufficientPermissions","token":"{BODY_SENTINEL}"}}}}"#)
        )]
        #[case::server_error_text(500, BODY_SENTINEL.to_owned())]
        fn drops_body_for_http(#[case] status: u16, #[case] body: String) {
            let rendered = redact_platform_error(&PlatformError::Http { status, body });

            assert!(!rendered.contains(BODY_SENTINEL), "{rendered:?}");
        }

        #[test]
        fn keeps_network_reason() {
            let rendered = redact_platform_error(&PlatformError::Network {
                reason: "error sending request".to_owned(),
            });

            assert_eq!(rendered, "error sending request");
        }
    }
}
