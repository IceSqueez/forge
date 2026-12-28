use forge_storage::MediaFormat;

pub(crate) fn mime_for_extension(ext: &str) -> Option<&'static str> {
    let lowered = ext.to_ascii_lowercase();
    if let Some(format) = MediaFormat::parse(&lowered) {
        return Some(format.media_type());
    }
    match lowered.as_str() {
        "html" | "htm" => Some("text/html"),
        "js" | "mjs" => Some("application/javascript"),
        "css" => Some("text/css"),
        "json" => Some("application/json"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "woff2" => Some("font/woff2"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{MediaFormat, mime_for_extension};

    mod mime_for_extension {
        use super::*;

        #[test]
        fn types_each_accepted_media_format_as_its_own_media_type() {
            for format in MediaFormat::ACCEPTED {
                assert_eq!(
                    mime_for_extension(format.as_str()),
                    Some(format.media_type()),
                    ".{}",
                    format.as_str()
                );
            }
        }

        #[test]
        fn types_each_web_asset_extension() {
            let extensions = ["html", "htm", "js", "mjs", "css", "json", "jpg", "woff2"];

            let typed: Vec<Option<&str>> = extensions.into_iter().map(mime_for_extension).collect();

            assert_eq!(
                typed,
                [
                    Some("text/html"),
                    Some("text/html"),
                    Some("application/javascript"),
                    Some("application/javascript"),
                    Some("text/css"),
                    Some("application/json"),
                    Some("image/jpeg"),
                    Some("font/woff2"),
                ]
            );
        }

        #[rstest]
        #[case::web_asset("HTML", "text/html")]
        #[case::media_format("PNG", "image/png")]
        fn ignores_letter_case(#[case] ext: &str, #[case] expected: &str) {
            assert_eq!(mime_for_extension(ext), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::bin("bin")]
        #[case::woff("woff")]
        #[case::htmlx("htmlx")]
        fn leaves_unmapped_extension_untyped(#[case] ext: &str) {
            assert!(mime_for_extension(ext).is_none());
        }
    }
}
