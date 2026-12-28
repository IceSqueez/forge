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

    const BODY_SENTINEL: &str = "ya29.a0-yt-body-sentinel";

    mod redact {
        use super::*;

        #[test]
        fn keeps_status_for_http() {
            let rendered = redact_platform_error(&PlatformError::Http {
                status: 403,
                body: format!(
                    r#"{{"error":{{"message":"insufficientPermissions","token":"{BODY_SENTINEL}"}}}}"#
                ),
            });

            assert!(rendered.contains("403"), "{rendered:?}");
        }

        #[test]
        fn drops_body_for_http() {
            let rendered = redact_platform_error(&PlatformError::Http {
                status: 500,
                body: BODY_SENTINEL.to_owned(),
            });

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
