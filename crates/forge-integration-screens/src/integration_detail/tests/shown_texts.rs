use std::borrow::Cow;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};

use forge_storage::Language;
use forge_types::RecoverMutex;
use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, KeyUpEvent, Keystroke,
    LineLayout, NoopTextSystem, Pixels, PlatformTextSystem, RenderGlyphParams, Size,
    TestAppContext, TextRenderingMode,
};

use super::quick_action_bridge::{LiveControl, ShiftingActions, open_detail_with};
use crate::test_support::{install_language, open_under_root, runtime, test_backend};

const KICK_HYBRID_TITLE: &str = "Hybrid chat transport";
const KICK_HYBRID_NOTE: &str = "Chat receive uses the unofficial Pusher WebSocket - Kick exposes no official chat:read scope. Chat send uses the official OAuth API. Not affiliated with Kick.com.";
const YOUTUBE_CONSENT: &str =
    "By connecting YouTube you agree to the YouTube Terms of Service and the forge Privacy Policy.";

struct LaidOutText {
    noop: NoopTextSystem,
    lines: Mutex<Vec<String>>,
}

impl LaidOutText {
    fn new() -> Self {
        Self {
            noop: NoopTextSystem,
            lines: Mutex::new(Vec::new()),
        }
    }

    fn shows(&self, text: &str) -> bool {
        self.lines.lock_recover().iter().any(|line| line == text)
    }
}

impl PlatformTextSystem for LaidOutText {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        self.noop.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.noop.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> gpui::Result<FontId> {
        self.noop.font_id(descriptor)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.noop.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.noop.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Size<f32>> {
        self.noop.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.noop.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        self.noop.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.noop.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.lines.lock_recover().push(text.to_owned());
        self.noop.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.noop.recommended_rendering_mode(font_id, font_size)
    }
}

fn shown_texts(screen: impl FnOnce(&mut TestAppContext) + 'static) -> Arc<LaidOutText> {
    let texts = Arc::new(LaidOutText::new());
    let platform_texts: Arc<dyn PlatformTextSystem> = Arc::clone(&texts) as _;
    let captured = AssertUnwindSafe((screen, platform_texts));
    gpui::test::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let captured = captured;
            let AssertUnwindSafe((screen, platform_texts)) = captured;
            let mut cx = TestAppContext::build_with_text_system(dispatcher, None, platform_texts);
            install_language(Language::En);
            screen(&mut cx);
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
        }),
    );
    texts
}

fn press_the_last_tab_stop(vcx: &mut gpui::VisualTestContext) {
    vcx.update(|window, cx| window.focus_prev(cx));
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").expect("a valid keystroke"),
    });
}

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
