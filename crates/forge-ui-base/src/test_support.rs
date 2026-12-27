mod runtime_settle;
mod screen_under_root;

use std::sync::Arc;

use forge_bus::{EventBus, EventBusConfig, NullEventLogRepo};
use forge_components::{Density, Presentation, ThemeId, ToastKind, Toasts};
use forge_storage::Language;
use forge_types::COMMON_MESSAGES;
use gpui::{
    AnyWindowHandle, AppContext as _, Entity, EventEmitter, TestAppContext, VisualTestContext,
};

use crate::{NavRequested, REPO_MESSAGES, RepoFailure, Screen, catalog_language, locale_fragment};

pub use runtime_settle::{
    settle_paused_runtime_work, settle_runtime_work, settle_until_tasks_drain_to,
};
pub use screen_under_root::{click_outside_the_list, open_under_root, settle_focus};

pub const FORMAT_ISOLATES: [char; 2] = ['\u{2068}', '\u{2069}'];

struct BlankWindow;

impl gpui::Render for BlankWindow {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::Empty
    }
}

pub fn blank_window(cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.add_window(|_, _| BlankWindow).into()
}

pub fn install_presentation(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy)));
}

pub fn quiet_bus(rt: &tokio::runtime::Runtime) -> Arc<EventBus> {
    rt.block_on(async { EventBus::new(Arc::new(NullEventLogRepo), EventBusConfig::default()) })
}

pub(crate) fn own_catalogs(lang: Language) -> Vec<&'static str> {
    let (repo, common) = match lang {
        Language::En => (REPO_MESSAGES.en_ftl, COMMON_MESSAGES.en_ftl),
        Language::Uk => (REPO_MESSAGES.uk_ftl, COMMON_MESSAGES.uk_ftl),
    };
    vec![locale_fragment(lang), repo, common]
}

pub fn install_language(lang: Language) {
    forge_components::install_thread_language(catalog_language(lang), &own_catalogs(lang));
}

pub fn message_in(lang: Language, key: &str) -> String {
    forge_components::resolve_in_language(catalog_language(lang), &own_catalogs(lang), key)
}

pub fn settle_until(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    mut reached: impl FnMut(&mut TestAppContext) -> bool,
) {
    let deadline = std::time::Instant::now() + forge_test_support::HANG_GUARD;
    loop {
        cx.run_until_parked();
        if reached(cx) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the awaited state never arrived"
        );
        forge_host::test_support::pump(rt);
    }
}

pub fn shown_in_english<F>(install_language: fn(Language), failure: F) -> String
where
    F: Into<RepoFailure> + std::fmt::Display,
{
    install_language(Language::En);
    let diagnostic = failure.to_string();
    let shown = failure.into().text();
    assert!(
        !shown.contains(&diagnostic),
        "the diagnostic reached the user: {shown}"
    );
    shown
}

#[expect(
    clippy::expect_used,
    reason = "a missing undo toast fails the test loudly"
)]
pub fn press_undo(cx: &mut TestAppContext) {
    let action = cx.update(|cx| {
        let toasts = cx.global_mut::<Toasts>();
        let id = toasts
            .items()
            .iter()
            .find(|toast| toast.kind == ToastKind::Undo)
            .map(|toast| toast.id)
            .expect("an undo toast");
        toasts
            .take(id)
            .and_then(|toast| toast.action)
            .expect("an undo action")
    });
    let window = blank_window(cx);
    cx.update(|cx| {
        cx.update_window(window, |_, window, cx| (action.on_action)(window, cx))
            .expect("the blank window is open");
    });
}

pub fn error_toasts(cx: &gpui::App) -> usize {
    cx.global::<Toasts>()
        .items()
        .iter()
        .filter(|toast| toast.kind == ToastKind::Error)
        .count()
}

#[expect(clippy::panic, reason = "a missing selector fails the test loudly")]
pub fn click_selector(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing painted the selector {selector}"));
    vcx.simulate_click(bounds.center(), gpui::Modifiers::none());
}

pub struct ClickArea {
    pub x: std::ops::Range<f32>,
    pub y: std::ops::Range<f32>,
    pub step_x: f32,
    pub step_y: f32,
}

pub fn click_grid(vcx: &mut gpui::VisualTestContext, area: ClickArea) {
    let mut y = area.y.start + area.step_y / 2.0;
    while y < area.y.end {
        let mut x = area.x.start + area.step_x / 2.0;
        while x < area.x.end {
            vcx.simulate_click(
                gpui::point(gpui::px(x), gpui::px(y)),
                gpui::Modifiers::none(),
            );
            x += area.step_x;
        }
        y += area.step_y;
    }
}

pub fn click_until(
    vcx: &mut gpui::VisualTestContext,
    area: &ClickArea,
    mut done: impl FnMut(&mut gpui::VisualTestContext) -> bool,
) -> bool {
    let mut y = area.y.start + area.step_y / 2.0;
    while y < area.y.end {
        let mut x = area.x.start + area.step_x / 2.0;
        while x < area.x.end {
            vcx.simulate_click(
                gpui::point(gpui::px(x), gpui::px(y)),
                gpui::Modifiers::none(),
            );
            settle_focus(vcx);
            if done(vcx) {
                return true;
            }
            x += area.step_x;
        }
        y += area.step_y;
    }
    false
}

pub struct NavLog {
    screens: Vec<Screen>,
    _sub: gpui::Subscription,
}

impl NavLog {
    pub fn screens(&self) -> Vec<Screen> {
        self.screens.clone()
    }
}

pub fn nav_log<V: EventEmitter<NavRequested>>(
    view: &Entity<V>,
    cx: &mut gpui::App,
) -> Entity<NavLog> {
    cx.new(|cx| NavLog {
        screens: Vec::new(),
        _sub: cx.subscribe(view, |log: &mut NavLog, _, event: &NavRequested, _| {
            log.screens.push(event.0.clone());
        }),
    })
}

pub fn in_test_app(test: impl FnOnce(&mut TestAppContext) + 'static) {
    let test = std::panic::AssertUnwindSafe(test);
    gpui::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let wrapped = test;
            let std::panic::AssertUnwindSafe(test) = wrapped;
            let mut cx = TestAppContext::build(dispatcher, None);
            let _entity_refcounts = cx.app.borrow().ref_counts_drop_handle();
            test(&mut cx);
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
        }),
    );
}
