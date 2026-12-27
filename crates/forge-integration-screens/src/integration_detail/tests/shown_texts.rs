use std::sync::Arc;

use super::quick_action_bridge::{LiveControl, ShiftingActions, open_detail_with};
use crate::test_support::{
    LaidOutText, open_under_root, press_the_last_tab_stop, runtime, shown_texts, test_backend,
};

const KICK_HYBRID_TITLE: &str = "Hybrid chat transport";
const KICK_HYBRID_NOTE: &str = "Chat receive uses the unofficial Pusher WebSocket - Kick exposes no official chat:read scope. Chat send uses the official OAuth API. Not affiliated with Kick.com.";
const YOUTUBE_CONSENT: &str =
    "By connecting YouTube you agree to the YouTube Terms of Service and the forge Privacy Policy.";

fn shown_detail(integration: &'static str, signed_in: bool) -> Arc<LaidOutText> {
    shown_detail_then(integration, signed_in, |_| {})
}

fn shown_detail_then(
    integration: &'static str,
    signed_in: bool,
    interact: impl FnOnce(&mut gpui::VisualTestContext) + 'static,
) -> Arc<LaidOutText> {
    shown_texts(move |cx| {
        let rt = runtime();
        let _enter = rt.enter();
        let mut object = ShiftingActions::for_integration(integration, "x").object();
        if signed_in {
            object.control = Some(Arc::new(LiveControl));
        }
        let (backend, _writes) = test_backend();
        let view = open_detail_with(cx, &rt, object, backend.credentials_repo());
        let (_, vcx) = open_under_root(cx, |_| view.clone());
        interact(vcx);
        vcx.run_until_parked();
    })
}

#[test]
fn signed_out_sign_in_describes_each_chat_platform() {
    for (integration, description) in [
        (
            "twitch",
            "Chat, subs, bits, raids, channel points, and EventSub.",
        ),
        (
            "youtube",
            "Live chat, super chats, channel memberships, subscribers.",
        ),
        (
            "kick",
            "Chat, subs, hosts - hybrid: official OAuth API for send, community Pusher WS for receive. Not affiliated with Kick.com.",
        ),
    ] {
        assert!(
            shown_detail(integration, false).shows(description),
            "{integration}"
        );
    }
}

#[test]
fn twitch_sign_in_without_a_registered_client_explains_the_missing_configuration() {
    assert!(shown_detail("twitch", false).shows(
        "Twitch integration is not configured. Set FORGE_TWITCH_CLIENT_ID with your own registered application's client_id and restart the app."
    ));
}

#[test]
fn browser_sign_in_without_a_registered_client_explains_each_platforms_missing_configuration() {
    for (integration, missing) in [
        (
            "youtube",
            "YouTube OAuth client credentials are not configured",
        ),
        (
            "kick",
            "Kick integration is not configured. Set FORGE_KICK_CLIENT_ID and FORGE_KICK_CLIENT_SECRET with your own registered application's credentials and restart the app.",
        ),
    ] {
        let shown = shown_detail_then(integration, false, press_the_last_tab_stop);
        assert!(shown.shows(missing), "{integration}");
    }
}

#[test]
fn kick_sign_in_discloses_the_unofficial_chat_transport() {
    let shown = shown_detail("kick", false);
    assert!(shown.shows(KICK_HYBRID_TITLE) && shown.shows(KICK_HYBRID_NOTE));
}

#[test]
fn youtube_sign_in_and_detail_both_show_the_terms_and_privacy_consent() {
    for signed_in in [false, true] {
        assert!(
            shown_detail("youtube", signed_in).shows(YOUTUBE_CONSENT),
            "signed in: {signed_in}"
        );
    }
}

#[test]
fn legal_lines_stay_on_the_platform_they_belong_to() {
    for (integration, signed_in) in [
        ("twitch", false),
        ("kick", false),
        ("youtube", false),
        ("twitch", true),
        ("kick", true),
        ("obs", true),
        ("vtube", true),
        ("discord", true),
    ] {
        let shown = shown_detail(integration, signed_in);
        let foreign_consent = integration != "youtube" && shown.shows(YOUTUBE_CONSENT);
        let foreign_kick_note = integration != "kick" && shown.shows(KICK_HYBRID_NOTE);
        assert!(
            !foreign_consent && !foreign_kick_note,
            "{integration} signed in: {signed_in}"
        );
    }
}
