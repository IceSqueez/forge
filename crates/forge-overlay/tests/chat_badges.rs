use crate::common::{ALERT_KIND, CHAT_KIND, text, with_kind};

use std::collections::BTreeMap;

use forge_overlay::config::{BADGE_IMAGES, BADGES, PLATFORM};
use forge_overlay::{OverlayConfig, settle_badge_images};
use forge_registry::USER_BADGE_IMAGES_VARIABLE;
use forge_types::{ArgStack, BadgeImage, Variant};
use rstest::rstest;

const BROADCASTER_IMAGE: &str = "https://static-cdn.jtvnw.net/badges/v1/5527c58c/2";
const SUBSCRIBER_IMAGE: &str = "https://static-cdn.jtvnw.net/badges/v1/5d9f2208/2";

fn picture(title: &str, url: &str) -> BadgeImage {
    BadgeImage {
        title: title.to_owned(),
        url: url.to_owned(),
    }
}

fn args_with(pictures: &[BadgeImage]) -> ArgStack {
    ArgStack::new().set(
        USER_BADGE_IMAGES_VARIABLE.to_owned(),
        Variant::String(serde_json::to_string(pictures).unwrap_or_default()),
    )
}

fn row(platform: &str, badges: &str) -> OverlayConfig {
    OverlayConfig::from([
        (PLATFORM.to_owned(), text(platform)),
        (BADGES.to_owned(), text(badges)),
    ])
}

fn settled(kind_id: &str, mut content: OverlayConfig, args: &ArgStack) -> OverlayConfig {
    with_kind(kind_id, |descriptor| {
        settle_badge_images(descriptor, &mut content, args)
    });
    content
}

fn shown(title: &str, url: &str) -> Variant {
    Variant::Object(BTreeMap::from([
        ("title".to_owned(), text(title)),
        ("url".to_owned(), text(url)),
    ]))
}

fn subscriber_picture() -> ArgStack {
    args_with(&[picture("Subscriber", SUBSCRIBER_IMAGE)])
}

#[test]
fn keeps_twitch_order() {
    let args = args_with(&[
        picture("Broadcaster", BROADCASTER_IMAGE),
        picture("Subscriber", SUBSCRIBER_IMAGE),
    ]);

    let content = settled(CHAT_KIND, row("twitch", "BROADCASTER SUB"), &args);

    assert_eq!(
        content.get(BADGE_IMAGES),
        Some(&Variant::Array(vec![
            shown("Broadcaster", BROADCASTER_IMAGE),
            shown("Subscriber", SUBSCRIBER_IMAGE),
        ]))
    );
}

#[test]
fn drops_off_host_pictures() {
    let args = args_with(&[
        picture("Evil", "https://evil.example/badge.png"),
        picture("Subscriber", SUBSCRIBER_IMAGE),
    ]);

    let content = settled(CHAT_KIND, row("twitch", "SUB"), &args);

    assert_eq!(
        content.get(BADGE_IMAGES),
        Some(&Variant::Array(vec![shown("Subscriber", SUBSCRIBER_IMAGE)]))
    );
}

#[rstest]
#[case::every_picture_refused(
    CHAT_KIND,
    row("twitch", "SUB"),
    args_with(&[picture("Evil", "https://evil.example/badge.png")])
)]
#[case::no_pictures_sent(CHAT_KIND, row("twitch", "SUB"), ArgStack::new())]
#[case::no_badges(CHAT_KIND, row("twitch", "  "), subscriber_picture())]
#[case::youtube_row(CHAT_KIND, row("youtube", "MEMBER"), subscriber_picture())]
#[case::kick_row(CHAT_KIND, row("kick", "SUB"), subscriber_picture())]
#[case::unknown_platform(CHAT_KIND, row("", "SUB"), subscriber_picture())]
#[case::non_chat_overlay(ALERT_KIND, row("twitch", "SUB"), subscriber_picture())]
fn writes_nothing(#[case] kind: &str, #[case] content: OverlayConfig, #[case] args: ArgStack) {
    let before = content.clone();

    assert_eq!(settled(kind, content, &args), before);
}
