use crate::common::{ALERT_KIND, CHAT_KIND, text, with_kind};

use forge_overlay::config::{AVATAR, PLATFORM, SHOW_AVATARS, USER_ID};
use forge_overlay::{ChatAvatarSlot, OverlayConfig, page_avatar_url, settle_chat_avatar};
use forge_types::{PlatformId, Variant};
use rstest::rstest;

const TWITCH_IMAGE: &str =
    "https://static-cdn.jtvnw.net/jtv_user_pictures/a1-profile_image-70x70.png";
const YOUTUBE_IMAGE: &str = "https://yt3.ggpht.com/ytc/AIdro_k=s88-c-k-c0x00ffffff-no-rj";
const KICK_IMAGE: &str =
    "https://files.kick.com/images/user/7/profile_image/conversion/a-thumb.webp";

fn shown() -> OverlayConfig {
    OverlayConfig::from([(SHOW_AVATARS.to_owned(), Variant::Bool(true))])
}

fn row(platform: &str, user_id: &str, avatar: &str) -> OverlayConfig {
    OverlayConfig::from([
        (PLATFORM.to_owned(), text(platform)),
        (USER_ID.to_owned(), text(user_id)),
        (AVATAR.to_owned(), text(avatar)),
    ])
}

fn settle(
    kind_id: &str,
    stored: &OverlayConfig,
    content: &mut OverlayConfig,
) -> Option<ChatAvatarSlot> {
    with_kind(kind_id, |descriptor| {
        settle_chat_avatar(descriptor, stored, content)
    })
}

fn avatar_of(content: &OverlayConfig) -> Option<&str> {
    content.get(AVATAR).and_then(Variant::as_str)
}

mod page_avatar_url {
    use super::*;

    #[rstest]
    #[case::twitch(PlatformId::Twitch, TWITCH_IMAGE)]
    #[case::youtube_yt3(PlatformId::YouTube, YOUTUBE_IMAGE)]
    #[case::youtube_ggpht(PlatformId::YouTube, "https://ggpht.com/a.png")]
    #[case::kick_files(PlatformId::Kick, KICK_IMAGE)]
    #[case::uppercase_scheme_host(PlatformId::Twitch, "HTTPS://Static-CDN.jtvnw.net/x.png")]
    #[case::bare_host(PlatformId::Twitch, "https://static-cdn.jtvnw.net")]
    fn accepts_own_platform_host_verbatim(#[case] platform: PlatformId, #[case] url: &str) {
        assert_eq!(page_avatar_url(platform, url).as_deref(), Some(url));
    }

    #[rstest]
    #[case::kick_on_twitch(PlatformId::Twitch, KICK_IMAGE)]
    #[case::twitch_on_youtube(PlatformId::YouTube, TWITCH_IMAGE)]
    #[case::twitch_on_kick(PlatformId::Kick, TWITCH_IMAGE)]
    fn rejects_foreign_host(#[case] platform: PlatformId, #[case] url: &str) {
        assert_eq!(page_avatar_url(platform, url), None);
    }

    #[rstest]
    #[case::http("http://static-cdn.jtvnw.net/x.png")]
    #[case::javascript("javascript:alert(1)//static-cdn.jtvnw.net")]
    #[case::single_slash("https:/static-cdn.jtvnw.net/x.png")]
    #[case::scheme_word_only("https")]
    fn rejects_non_https(#[case] url: &str) {
        assert_eq!(page_avatar_url(PlatformId::Twitch, url), None);
    }

    #[rstest]
    #[case::kick_prefixed(PlatformId::Kick, "https://evilkick.com/x.png")]
    #[case::kick_suffixed(PlatformId::Kick, "https://kick.com.evil.io/x.png")]
    #[case::twitch_apex(PlatformId::Twitch, "https://jtvnw.net/x.png")]
    #[case::host_in_path(PlatformId::Twitch, "https://evil.io/static-cdn.jtvnw.net/x.png")]
    #[case::host_in_query(PlatformId::Twitch, "https://evil.io?static-cdn.jtvnw.net")]
    #[case::host_in_fragment(PlatformId::Twitch, "https://evil.io#static-cdn.jtvnw.net")]
    fn rejects_lookalike_host(#[case] platform: PlatformId, #[case] url: &str) {
        assert_eq!(page_avatar_url(platform, url), None);
    }

    #[rstest]
    #[case::userinfo_hiding_host("https://static-cdn.jtvnw.net@evil.io/x.png")]
    #[case::other_port("https://static-cdn.jtvnw.net:8443/x.png")]
    #[case::empty_authority("https://")]
    fn rejects_malformed_authority(#[case] url: &str) {
        assert_eq!(page_avatar_url(PlatformId::Twitch, url), None);
    }

    #[test]
    fn rejects_markup_breaking_character() {
        let cases: [&str; 8] = ["\"", "'", "<", ">", "\\", "`", " ", "\u{0}"];
        for injected in cases {
            let url = format!("https://static-cdn.jtvnw.net/a{injected}b.png");

            assert_eq!(page_avatar_url(PlatformId::Twitch, &url), None);
        }
    }

    #[test]
    fn trims_surrounding_whitespace() {
        assert_eq!(
            page_avatar_url(PlatformId::Twitch, &format!("  {TWITCH_IMAGE}\n")).as_deref(),
            Some(TWITCH_IMAGE)
        );
    }

    fn url_of_length(length: usize) -> String {
        let base = "https://static-cdn.jtvnw.net/";
        format!("{base}{}", "a".repeat(length - base.len()))
    }

    #[test]
    fn accepts_url_at_length_cap() {
        let at_cap = url_of_length(2048);

        assert_eq!(
            page_avatar_url(PlatformId::Twitch, &at_cap),
            Some(at_cap.clone())
        );
    }

    #[test]
    fn rejects_url_past_length_cap() {
        assert_eq!(
            page_avatar_url(PlatformId::Twitch, &url_of_length(2049)),
            None
        );
    }
}

mod settle {
    use super::*;

    #[test]
    fn leaves_non_chat_overlay_untouched() {
        let mut content = row("twitch", "42", "javascript:alert(1)");
        let before = content.clone();

        settle(ALERT_KIND, &shown(), &mut content);

        assert_eq!(content, before);
    }

    #[test]
    fn skips_lookup_for_non_chat_overlay() {
        let mut content = row("twitch", "42", "");

        assert_eq!(settle(ALERT_KIND, &shown(), &mut content), None);
    }

    #[rstest]
    #[case::off_host("twitch", KICK_IMAGE)]
    #[case::unknown_platform("trovo", TWITCH_IMAGE)]
    fn blanks_unvouched_avatar(#[case] platform: &str, #[case] avatar: &str) {
        let mut content = row(platform, "42", avatar);

        settle(CHAT_KIND, &OverlayConfig::new(), &mut content);

        assert_eq!(avatar_of(&content), Some(""));
    }

    #[test]
    fn keeps_valid_avatar_trimmed() {
        let mut content = row("twitch", "42", &format!(" {TWITCH_IMAGE} "));

        settle(CHAT_KIND, &shown(), &mut content);

        assert_eq!(avatar_of(&content), Some(TWITCH_IMAGE));
    }

    #[test]
    fn skips_lookup_when_avatar_given() {
        let mut content = row("twitch", "42", TWITCH_IMAGE);

        assert_eq!(settle(CHAT_KIND, &shown(), &mut content), None);
    }

    #[rstest]
    #[case::absent(OverlayConfig::new())]
    #[case::switched_off(OverlayConfig::from([(SHOW_AVATARS.to_owned(), Variant::Bool(false))]))]
    fn skips_lookup_when_avatars_off(#[case] stored: OverlayConfig) {
        let mut content = row("twitch", "42", "");

        assert_eq!(settle(CHAT_KIND, &stored, &mut content), None);
    }

    #[rstest]
    #[case::unknown_platform("trovo", "42")]
    #[case::blank_user("twitch", "   ")]
    fn skips_lookup_without_platform_or_user(#[case] platform: &str, #[case] user_id: &str) {
        let mut content = row(platform, user_id, "");

        assert_eq!(settle(CHAT_KIND, &shown(), &mut content), None);
    }

    #[test]
    fn requests_lookup_for_shown_row() {
        let mut content = row("YouTube", " UCviewer ", "");

        assert_eq!(
            settle(CHAT_KIND, &shown(), &mut content),
            Some(ChatAvatarSlot {
                platform: PlatformId::YouTube,
                user_id: "UCviewer".to_owned(),
            })
        );
    }

    #[test]
    fn requests_lookup_after_blanking_avatar() {
        let mut content = row("kick", "7", "https://evilkick.com/x.png");

        assert_eq!(
            settle(CHAT_KIND, &shown(), &mut content),
            Some(ChatAvatarSlot {
                platform: PlatformId::Kick,
                user_id: "7".to_owned(),
            })
        );
    }
}
