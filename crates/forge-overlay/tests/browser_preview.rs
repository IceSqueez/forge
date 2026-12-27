use forge_overlay::preview_page_url;
use rstest::rstest;

const PAGE: &str = "http://127.0.0.1:4455/overlays/sub-alert-1/index.html";

#[rstest]
#[case::index(
    PAGE,
    "http://127.0.0.1:4455/overlays/sub-alert-1/index.html?preview=1"
)]
#[case::index_with_query(
    "http://127.0.0.1:4455/overlays/sub-alert-1/index.html?scale=2",
    "http://127.0.0.1:4455/overlays/sub-alert-1/index.html?scale=2&preview=1"
)]
#[case::directory(
    "http://127.0.0.1:4455/overlays/sub-alert-1/",
    "http://127.0.0.1:4455/overlays/sub-alert-1/?preview=1"
)]
#[case::directory_with_query(
    "http://127.0.0.1:4455/overlays/sub-alert-1/?scale=2",
    "http://127.0.0.1:4455/overlays/sub-alert-1/?scale=2&preview=1"
)]
#[case::fragment(
    "http://127.0.0.1:4455/overlays/sub-alert-1/index.html#stage",
    "http://127.0.0.1:4455/overlays/sub-alert-1/index.html?preview=1#stage"
)]
fn appends_preview_flag_to_query(#[case] page_url: &str, #[case] expected: &str) {
    assert_eq!(preview_page_url(page_url), expected);
}

#[test]
fn second_pass_leaves_one_flag() {
    let once = preview_page_url(PAGE);

    assert_eq!(preview_page_url(&once), once);
}
