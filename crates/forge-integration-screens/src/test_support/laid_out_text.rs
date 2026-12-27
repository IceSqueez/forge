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

use super::install_language;

pub(crate) struct LaidOutText {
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

    pub(crate) fn shows(&self, text: &str) -> bool {
        self.lines.lock_recover().iter().any(|line| line == text)
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        self.lines.lock_recover().clone()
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

pub(crate) fn shown_texts(screen: impl FnOnce(&mut TestAppContext) + 'static) -> Arc<LaidOutText> {
    shown_texts_watching(|cx, _| screen(cx))
}

pub(crate) fn shown_texts_watching(
    screen: impl FnOnce(&mut TestAppContext, &LaidOutText) + 'static,
) -> Arc<LaidOutText> {
    let texts = Arc::new(LaidOutText::new());
    let platform_texts: Arc<dyn PlatformTextSystem> = Arc::clone(&texts) as _;
    let watched = Arc::clone(&texts);
    let captured = AssertUnwindSafe((screen, platform_texts, watched));
    gpui::test::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let captured = captured;
            let AssertUnwindSafe((screen, platform_texts, watched)) = captured;
            let mut cx = TestAppContext::build_with_text_system(dispatcher, None, platform_texts);
            install_language(Language::En);
            screen(&mut cx, &watched);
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

pub(crate) fn press_the_tab_stop_from_the_end(vcx: &mut gpui::VisualTestContext, from_end: usize) {
    for _ in 0..from_end {
        vcx.update(|window, cx| window.focus_prev(cx));
        vcx.run_until_parked();
    }
    vcx.simulate_keystrokes("enter");
    vcx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").expect("a valid keystroke"),
    });
}

pub(crate) fn press_the_last_tab_stop(vcx: &mut gpui::VisualTestContext) {
    press_the_tab_stop_from_the_end(vcx, 1);
}
