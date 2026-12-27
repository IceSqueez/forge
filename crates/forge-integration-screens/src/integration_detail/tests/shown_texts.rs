use std::sync::Arc;

use rstest::rstest;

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

mod sign_in {
    use super::*;

    #[rstest]
    #[case::twitch("twitch", "Chat, subs, bits, raids, channel points, and EventSub.")]
    #[case::youtube("youtube", "Live chat, super chats, channel memberships, subscribers.")]
    #[case::kick(
        "kick",
        "Chat, subs, hosts - hybrid: official OAuth API for send, community Pusher WS for receive. Not affiliated with Kick.com."
    )]
    fn describes_chat_platform(#[case] integration: &'static str, #[case] description: &str) {
        assert!(shown_detail(integration, false).shows(description));
    }

    #[test]
    fn twitch_explains_missing_client_configuration() {
        assert!(shown_detail("twitch", false).shows(
            "Twitch integration is not configured. Set FORGE_TWITCH_CLIENT_ID with your own registered application's client_id and restart the app."
        ));
    }

    #[rstest]
    #[case::youtube("youtube", "YouTube OAuth client credentials are not configured")]
    #[case::kick(
        "kick",
        "Kick integration is not configured. Set FORGE_KICK_CLIENT_ID and FORGE_KICK_CLIENT_SECRET with your own registered application's credentials and restart the app."
    )]
    fn browser_flow_explains_missing_client_configuration(
        #[case] integration: &'static str,
        #[case] missing: &str,
    ) {
        let shown = shown_detail_then(integration, false, press_the_last_tab_stop);

        assert!(shown.shows(missing));
    }

    #[test]
    fn kick_shows_unofficial_transport_title() {
        assert!(shown_detail("kick", false).shows(KICK_HYBRID_TITLE));
    }

    #[test]
    fn kick_shows_unofficial_transport_note() {
        assert!(shown_detail("kick", false).shows(KICK_HYBRID_NOTE));
    }
}

mod legal_lines {
    use super::*;

    #[rstest]
    #[case::sign_in(false)]
    #[case::detail(true)]
    fn youtube_shows_terms_and_privacy_consent(#[case] signed_in: bool) {
        assert!(shown_detail("youtube", signed_in).shows(YOUTUBE_CONSENT));
    }

    #[rstest]
    #[case::twitch_sign_in("twitch", false)]
    #[case::kick_sign_in("kick", false)]
    #[case::twitch_detail("twitch", true)]
    #[case::kick_detail("kick", true)]
    #[case::obs_detail("obs", true)]
    #[case::vtube_detail("vtube", true)]
    #[case::discord_detail("discord", true)]
    fn youtube_consent_stays_off_other_integrations(
        #[case] integration: &'static str,
        #[case] signed_in: bool,
    ) {
        assert!(!shown_detail(integration, signed_in).shows(YOUTUBE_CONSENT));
    }

    #[rstest]
    #[case::twitch_sign_in("twitch", false)]
    #[case::youtube_sign_in("youtube", false)]
    #[case::twitch_detail("twitch", true)]
    #[case::obs_detail("obs", true)]
    #[case::vtube_detail("vtube", true)]
    #[case::discord_detail("discord", true)]
    fn kick_note_stays_off_other_integrations(
        #[case] integration: &'static str,
        #[case] signed_in: bool,
    ) {
        assert!(!shown_detail(integration, signed_in).shows(KICK_HYBRID_NOTE));
    }
}
