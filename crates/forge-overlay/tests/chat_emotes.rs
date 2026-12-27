use crate::common::{ALERT_KIND, CHAT_KIND, text, with_kind};

use std::collections::{BTreeMap, BTreeSet};

use forge_overlay::config::{MESSAGE, MESSAGE_PARTS, PLATFORM, THIRD_PARTY_EMOTES};
use forge_overlay::{OverlayConfig, settle_message_parts};
use forge_types::{ArgStack, Variant};
use rstest::rstest;

const NATIVE_IDS_VARIABLE: &str = "message_emote_ids";
const LUL_ID: &str = "425618";
const LUL_IMAGE: &str = "https://static-cdn.jtvnw.net/emoticons/v2/425618/static/dark/2.0";
const KEKW_IMAGE: &str = "https://cdn.7tv.app/emote/01GB4CK01800090V9B3D8CGEEX/2x.webp";
const LUL_LOOKALIKE_IMAGE: &str = "https://cdn.betterttv.net/emote/5e4e7a1f08b4447d56a92967/2x";

#[derive(Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Emote(String, String),
}

fn text_part(value: &str) -> Part {
    Part::Text(value.to_owned())
}

fn emote_part(code: &str, url: &str) -> Part {
    Part::Emote(code.to_owned(), url.to_owned())
}

fn row(platform: &str, message: &str) -> OverlayConfig {
    OverlayConfig::from([
        (PLATFORM.to_owned(), text(platform)),
        (MESSAGE.to_owned(), text(message)),
    ])
}

fn native(ids: &[(&str, &str)]) -> ArgStack {
    let ids = ids
        .iter()
        .map(|(code, id)| ((*code).to_owned(), text(id)))
        .collect::<BTreeMap<_, _>>();
    ArgStack::new().set(NATIVE_IDS_VARIABLE.to_owned(), Variant::Object(ids))
}

fn third_party_off() -> OverlayConfig {
    OverlayConfig::from([(THIRD_PARTY_EMOTES.to_owned(), Variant::Bool(false))])
}

fn catalog(code: &str) -> Option<String> {
    match code {
        "KEKW" => Some(KEKW_IMAGE.to_owned()),
        "LUL" => Some(LUL_LOOKALIKE_IMAGE.to_owned()),
        _ => None,
    }
}

fn settle_with(
    kind_id: &str,
    stored: &OverlayConfig,
    content: &mut OverlayConfig,
    args: &ArgStack,
    third_party: &dyn Fn(&str) -> Option<String>,
) {
    with_kind(kind_id, |descriptor| {
        settle_message_parts(descriptor, stored, content, args, third_party);
    });
}

fn parts_of(
    platform: &str,
    message: &str,
    args: &ArgStack,
    stored: &OverlayConfig,
) -> Option<Vec<Part>> {
    let mut content = row(platform, message);
    settle_with(CHAT_KIND, stored, &mut content, args, &catalog);
    decoded_parts(&content)
}

fn twitch_parts(message: &str, args: &ArgStack) -> Option<Vec<Part>> {
    parts_of("twitch", message, args, &OverlayConfig::new())
}

fn field<'a>(fields: &'a BTreeMap<String, Variant>, key: &str) -> Option<&'a str> {
    fields.get(key).and_then(Variant::as_str)
}

fn decoded_parts(content: &OverlayConfig) -> Option<Vec<Part>> {
    let parts = content.get(MESSAGE_PARTS)?.as_array()?;
    Some(
        parts
            .iter()
            .map(|part| {
                let fields = part.as_object().cloned().unwrap_or_default();
                match (field(&fields, "emote"), field(&fields, "url")) {
                    (Some(code), Some(url)) => emote_part(code, url),
                    _ => text_part(field(&fields, "text").unwrap_or("<no text field>")),
                }
            })
            .collect(),
    )
}

fn parts_with_third_party_image(url: &str) -> Option<Vec<Part>> {
    let mut content = row("twitch", "KEKW");
    let image = |_: &str| Some(url.to_owned());
    settle_with(
        CHAT_KIND,
        &OverlayConfig::new(),
        &mut content,
        &ArgStack::new(),
        &image,
    );
    decoded_parts(&content)
}

#[test]
fn splits_native_emote_from_surrounding_text() {
    let parts = twitch_parts("so funny LUL right", &native(&[("LUL", LUL_ID)]));

    assert_eq!(
        parts,
        Some(vec![
            text_part("so funny "),
            emote_part("LUL", LUL_IMAGE),
            text_part(" right"),
        ])
    );
}

#[test]
fn native_emote_wins_over_third_party() {
    let parts = twitch_parts("LUL", &native(&[("LUL", LUL_ID)]));

    assert_eq!(parts, Some(vec![emote_part("LUL", LUL_IMAGE)]));
}

#[test]
fn third_party_emote_fills_unmarked_word() {
    let parts = twitch_parts("KEKW", &ArgStack::new());

    assert_eq!(parts, Some(vec![emote_part("KEKW", KEKW_IMAGE)]));
}

#[test]
fn emote_matches_only_whole_word() {
    let parts = twitch_parts("KEKW, (KEKW) KEKWait xKEKW KEKW!? KEKW", &ArgStack::new());

    assert_eq!(
        parts,
        Some(vec![
            text_part("KEKW, (KEKW) KEKWait xKEKW KEKW!? "),
            emote_part("KEKW", KEKW_IMAGE),
        ])
    );
}

#[test]
fn keeps_repeated_emotes_and_spacing() {
    let message = "  KEKW KEKW\tпривіт  KEKW  ";

    let parts = twitch_parts(message, &ArgStack::new());

    assert_eq!(
        parts,
        Some(vec![
            text_part("  "),
            emote_part("KEKW", KEKW_IMAGE),
            text_part(" "),
            emote_part("KEKW", KEKW_IMAGE),
            text_part("\tпривіт  "),
            emote_part("KEKW", KEKW_IMAGE),
            text_part("  "),
        ])
    );
}

#[rstest]
#[case::words("just words here")]
#[case::empty("")]
#[case::whitespace("   ")]
fn none_without_emote(#[case] message: &str) {
    assert_eq!(twitch_parts(message, &native(&[("LUL", LUL_ID)])), None);
}

#[rstest]
#[case::kick("kick")]
#[case::youtube("youtube")]
#[case::empty("")]
#[case::unknown("trovo")]
fn none_for_non_twitch_row(#[case] platform: &str) {
    assert_eq!(
        parts_of(
            platform,
            "KEKW LUL",
            &native(&[("LUL", LUL_ID)]),
            &OverlayConfig::new()
        ),
        None
    );
}

#[test]
fn leaves_non_chat_overlay_untouched() {
    let mut content = row("twitch", "KEKW LUL");
    let before = content.clone();

    settle_with(
        ALERT_KIND,
        &OverlayConfig::new(),
        &mut content,
        &native(&[("LUL", LUL_ID)]),
        &catalog,
    );

    assert_eq!(content, before);
}

#[test]
fn third_party_off_keeps_native_only() {
    let parts = parts_of(
        "twitch",
        "LUL KEKW",
        &native(&[("LUL", LUL_ID)]),
        &third_party_off(),
    );

    assert_eq!(
        parts,
        Some(vec![emote_part("LUL", LUL_IMAGE), text_part(" KEKW")])
    );
}

#[test]
fn third_party_off_skips_catalog() {
    let mut content = row("twitch", "KEKW");
    let consulted = std::cell::Cell::new(false);
    let spy = |_: &str| {
        consulted.set(true);
        Some(KEKW_IMAGE.to_owned())
    };

    settle_with(
        CHAT_KIND,
        &third_party_off(),
        &mut content,
        &ArgStack::new(),
        &spy,
    );

    assert!(!consulted.get());
}

#[rstest]
#[case::seven_tv("https://cdn.7tv.app/emote/01GB4CK01800090V9B3D8CGEEX/2x.webp")]
#[case::bttv("https://cdn.betterttv.net/emote/5e4e7a1f08b4447d56a92967/2x")]
#[case::ffz("https://cdn.frankerfacez.com/emote/381875/2")]
fn accepts_emote_cdn_image(#[case] url: &str) {
    assert_eq!(
        parts_with_third_party_image(url),
        Some(vec![emote_part("KEKW", url)])
    );
}

#[rstest]
#[case::lookalike_suffix("https://cdn.7tv.app.evil.com/emote/a/2x.webp")]
#[case::lookalike_prefix("https://evilcdn.7tv.app.com/a.webp")]
#[case::apex("https://7tv.app/emote/a/2x.webp")]
#[case::twitch_cdn("https://static-cdn.jtvnw.net/emoticons/v2/1/static/dark/2.0")]
fn rejects_image_off_emote_cdn(#[case] url: &str) {
    assert_eq!(parts_with_third_party_image(url), None);
}

#[rstest]
#[case::empty("")]
#[case::parent_traversal("../1")]
#[case::nested_traversal("1/../2")]
#[case::space("a b")]
#[case::hyphen("emotesv2-abc")]
#[case::query("1?x=2")]
#[case::fragment("1#x")]
#[case::nul("\u{0}")]
#[case::non_ascii("ü")]
#[case::past_length_cap(&"9".repeat(65))]
fn rejects_unsafe_native_id(#[case] id: &str) {
    assert_eq!(twitch_parts("Kappa", &native(&[("Kappa", id)])), None);
}

#[rstest]
#[case::emotesv2("emotesv2_dcd06b30a5c24f6eb871e8f5edbd44f7")]
#[case::at_length_cap(&"9".repeat(64))]
fn accepts_native_id_up_to_cap(#[case] id: &str) {
    let url = format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/static/dark/2.0");

    assert_eq!(
        twitch_parts("Kappa", &native(&[("Kappa", id)])),
        Some(vec![emote_part("Kappa", &url)])
    );
}

#[test]
fn unsafe_native_id_falls_back_to_third_party() {
    let parts = twitch_parts("LUL", &native(&[("LUL", "../1")]));

    assert_eq!(parts, Some(vec![emote_part("LUL", LUL_LOOKALIKE_IMAGE)]));
}

#[test]
fn chat_page_reads_written_part_keys() {
    let mut content = row("twitch", "so funny LUL");
    settle_with(
        CHAT_KIND,
        &OverlayConfig::new(),
        &mut content,
        &native(&[("LUL", LUL_ID)]),
        &catalog,
    );
    let part_keys: BTreeSet<String> = content
        .get(MESSAGE_PARTS)
        .and_then(Variant::as_array)
        .into_iter()
        .flatten()
        .filter_map(Variant::as_object)
        .flat_map(|fields| fields.keys().cloned())
        .collect();
    let page = with_kind(CHAT_KIND, |chat| chat.page_assets().behavior.to_owned());

    assert!(!part_keys.is_empty());
    for key in part_keys {
        assert!(page.contains(&format!("part.{key}")), "{key}");
    }
}

#[test]
fn chat_page_reads_parts_key() {
    let page = with_kind(CHAT_KIND, |chat| chat.page_assets().behavior.to_owned());

    assert!(page.contains(&format!("values.{MESSAGE_PARTS}")));
}
