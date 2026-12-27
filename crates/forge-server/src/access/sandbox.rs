use std::path::{Component, Path, PathBuf};

const FORBIDDEN_REQUEST_CHARS: [char; 3] = ['\\', ':', '\0'];
const PARENT_MARKER: &str = "..";
const HIDDEN_PREFIX: char = '.';

pub(crate) fn request_relative_path(url_path: &str) -> Option<PathBuf> {
    if url_path.contains(FORBIDDEN_REQUEST_CHARS) || url_path.contains(PARENT_MARKER) {
        return None;
    }
    let mut relative = PathBuf::new();
    for segment in url_path.split('/').filter(|segment| !segment.is_empty()) {
        if segment.starts_with(HIDDEN_PREFIX) {
            return None;
        }
        relative.push(segment);
    }
    relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
        .then_some(relative)
}

pub(crate) async fn confine_within(canon_root: &Path, requested: &Path) -> Option<PathBuf> {
    let joined = canon_root.join(requested);
    let canon_target = tokio::fs::canonicalize(&joined).await.ok()?;
    canon_target.starts_with(canon_root).then_some(canon_target)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rstest::rstest;

    use super::request_relative_path;

    mod request_relative_path {
        use super::*;

        #[rstest]
        #[case::unc("\\\\host\\s\\x")]
        #[case::rooted_unc("/\\\\host\\s\\x")]
        #[case::backslash_parent("alerts\\..\\secret")]
        #[case::nested_unc("alerts/\\\\host\\s")]
        #[case::drive_root("C:/x")]
        #[case::drive_relative("c:x")]
        #[case::colon("a:b")]
        #[case::ads_stream("alerts/index.html:stream")]
        #[case::parent("a/../b")]
        #[case::dotdot("..")]
        #[case::trailing_parent("alerts/..")]
        #[case::hidden(".hidden")]
        #[case::hidden_dir("alerts/.git/config")]
        #[case::current_dir("alerts/./index.html")]
        #[case::nul("a\0b")]
        fn refuses(#[case] requested: &str) {
            assert_eq!(request_relative_path(requested), None);
        }

        #[rstest]
        #[case::plain("alerts/index.html", &["alerts", "index.html"])]
        #[case::doubled_slashes("//alerts/", &["alerts"])]
        #[case::nested("/alerts//media/clip.wav", &["alerts", "media", "clip.wav"])]
        #[case::empty("", &[])]
        #[case::root("/", &[])]
        #[case::unicode("alerts/файл.js", &["alerts", "файл.js"])]
        fn maps_to_normal_segments(#[case] requested: &str, #[case] segments: &[&str]) {
            let expected: PathBuf = segments.iter().collect();

            assert_eq!(request_relative_path(requested), Some(expected));
        }
    }
}
