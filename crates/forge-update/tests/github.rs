use forge_update::{
    GithubRepo, ManifestSource, PublishedRelease, UpdateError, parse_latest_release,
};
use rstest::rstest;

const PLAIN_WEB_URL: &str = "https://github.com/nova/forge";
const RELEASE_PAGE: &str = "https://example.invalid/r";

mod github_repo {
    use super::*;

    #[rstest]
    #[case::plain(PLAIN_WEB_URL)]
    #[case::dot_git("https://github.com/nova/forge.git")]
    #[case::trailing_slash("https://github.com/nova/forge/")]
    #[case::dot_git_slash("https://github.com/nova/forge.git/")]
    #[case::padded("  https://github.com/nova/forge  ")]
    fn latest_release_api_url(#[case] spelling: &str) {
        let repo = GithubRepo::parse(spelling).expect(spelling);

        assert_eq!(
            repo.latest_release_api_url(),
            "https://api.github.com/repos/nova/forge/releases/latest",
        );
    }

    #[test]
    fn manifest_source_uses_named_release() {
        let expected = ManifestSource::new(
            "https://github.com/nova/forge/releases/download/v0.7.1/forge-update.json".to_owned(),
            "https://github.com/nova/forge/releases/download/v0.7.1/forge-update.json.minisig"
                .to_owned(),
        );

        let from_repo = GithubRepo::parse("https://github.com/nova/forge.git/")
            .map(|repo| repo.release_manifest_source("v0.7.1"));

        assert_eq!(from_repo, Some(expected));
    }

    #[rstest]
    #[case::gitlab("https://gitlab.com/nova/forge")]
    #[case::plain_http("http://github.com/nova/forge")]
    #[case::ssh("git@github.com:nova/forge.git")]
    #[case::no_path("https://github.com/")]
    #[case::empty_path("https://github.com//")]
    #[case::empty("")]
    fn parse_rejects(#[case] url: &str) {
        assert_eq!(GithubRepo::parse(url), None);
    }
}

mod release_page_url {
    use super::*;

    #[rstest]
    #[case::bare_version(PLAIN_WEB_URL, "0.7.1", "v0.7.1")]
    #[case::v_version(PLAIN_WEB_URL, "v0.7.1", "v0.7.1")]
    #[case::padded_version("https://github.com/nova/forge.git", " v0.7.1 ", "v0.7.1")]
    #[case::prerelease("https://github.com/nova/forge.git/", "0.8.0-rc.1", "v0.8.0-rc.1")]
    fn opens_v_tag_page(#[case] web_url: &str, #[case] version: &str, #[case] tag: &str) {
        let repo = GithubRepo::parse(web_url).expect(web_url);

        assert_eq!(
            repo.release_page_url(version),
            Some(format!("https://github.com/nova/forge/releases/tag/{tag}")),
        );
    }

    #[rstest]
    #[case::empty("")]
    #[case::bare_v("v")]
    #[case::blank("   ")]
    #[case::padded_v(" v ")]
    fn none_without_version(#[case] version: &str) {
        let repo = GithubRepo::parse(PLAIN_WEB_URL).expect(PLAIN_WEB_URL);

        assert_eq!(repo.release_page_url(version), None);
    }
}

mod parse_latest_release {
    use super::*;

    #[rstest]
    #[case::padded(
        r#"{"tag_name":" v0.6.0 ","html_url":" https://example.invalid/r ","draft":false}"#
    )]
    #[case::minimal(r#"{"tag_name":"v0.6.0","html_url":"https://example.invalid/r"}"#)]
    #[case::extra_fields(
        r#"{"id":7,"tag_name":"v0.6.0","html_url":"https://example.invalid/r","prerelease":false,"assets":[]}"#
    )]
    fn takes_trimmed_published_release(#[case] body: &str) {
        let release = parse_latest_release(body.as_bytes());

        assert_eq!(
            release.ok().flatten(),
            Some(PublishedRelease {
                tag: "v0.6.0".to_owned(),
                page_url: RELEASE_PAGE.to_owned(),
            }),
        );
    }

    #[rstest]
    #[case::complete(
        r#"{"tag_name":"v0.6.0","html_url":"https://example.invalid/r","draft":true}"#
    )]
    #[case::empty_fields(r#"{"tag_name":"","html_url":"","draft":true}"#)]
    fn skips_draft(#[case] body: &str) {
        let release = parse_latest_release(body.as_bytes());

        assert!(matches!(release, Ok(None)), "{release:?}");
    }

    #[rstest]
    #[case::missing_tag(r#"{"html_url":"https://example.invalid/r"}"#)]
    #[case::missing_page(r#"{"tag_name":"v0.6.0"}"#)]
    #[case::blank_tag(r#"{"tag_name":"   ","html_url":"https://example.invalid/r"}"#)]
    #[case::empty_page(r#"{"tag_name":"v0.6.0","html_url":""}"#)]
    #[case::numeric_tag(r#"{"tag_name":42,"html_url":"https://example.invalid/r"}"#)]
    #[case::text_draft_flag(
        r#"{"tag_name":"v0.6.0","html_url":"https://example.invalid/r","draft":"yes"}"#
    )]
    #[case::array(r#"["v0.6.0"]"#)]
    #[case::string(r#""v0.6.0""#)]
    #[case::null("null")]
    #[case::not_json("{not json")]
    #[case::empty("")]
    fn rejects_malformed(#[case] body: &str) {
        let result = parse_latest_release(body.as_bytes());

        assert!(
            matches!(result, Err(UpdateError::MalformedRelease(_))),
            "{result:?}"
        );
    }
}
