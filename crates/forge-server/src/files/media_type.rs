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

        #[rstest]
        #[case::html("html", "text/html")]
        #[case::htm("htm", "text/html")]
        #[case::js("js", "application/javascript")]
        #[case::mjs("mjs", "application/javascript")]
        #[case::css("css", "text/css")]
        #[case::json("json", "application/json")]
        #[case::jpg("jpg", "image/jpeg")]
        #[case::woff2("woff2", "font/woff2")]
        fn types_web_asset_extension(#[case] ext: &str, #[case] expected: &str) {
            assert_eq!(mime_for_extension(ext), Some(expected));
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
        #[case::json5("json5")]
        #[case::htmlx("htmlx")]
        #[case::webp2("webp2")]
        #[case::leading_space(" json")]
        fn leaves_unmapped_extension_untyped(#[case] ext: &str) {
            assert!(mime_for_extension(ext).is_none());
        }
    }
}
