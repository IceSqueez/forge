pub fn canonical_status_reason(status: u16) -> Option<&'static str> {
    reqwest::StatusCode::from_u16(status)
        .ok()
        .and_then(|code| code.canonical_reason())
}

pub fn status_class(status: u16) -> &'static str {
    match reqwest::StatusCode::from_u16(status) {
        Ok(code) if code.is_client_error() => "client error",
        Ok(code) if code.is_server_error() => "server error",
        Ok(code) if code.is_redirection() => "redirect",
        Ok(code) if code.is_success() => "success",
        _ => "unexpected status",
    }
}

#[cfg(test)]
mod tests {
    mod status_class {
        use rstest::rstest;

        use super::super::status_class;

        #[rstest]
        #[case::success(200, "success")]
        #[case::redirect(302, "redirect")]
        #[case::client_error(404, "client error")]
        #[case::server_error(503, "server error")]
        #[case::informational(100, "unexpected status")]
        #[case::below_range(99, "unexpected status")]
        #[case::above_range(1000, "unexpected status")]
        #[case::zero(0, "unexpected status")]
        fn names_range(#[case] status: u16, #[case] class: &str) {
            assert_eq!(status_class(status), class);
        }
    }

    mod canonical_status_reason {
        use rstest::rstest;

        use super::super::canonical_status_reason;

        #[rstest]
        #[case::unassigned(599)]
        #[case::below_range(99)]
        #[case::above_range(1000)]
        #[case::zero(0)]
        fn returns_none_for_unknown_code(#[case] status: u16) {
            assert_eq!(canonical_status_reason(status), None);
        }
    }
}
