use std::sync::Arc;

use forge_bus::{EventBus, EventBusConfig, NullEventLogRepo};
use forge_components::{Density, Presentation, ThemeId};
use forge_storage::Language;
use forge_types::COMMON_MESSAGES;
use gpui::{AnyWindowHandle, TestAppContext};

use crate::{REPO_MESSAGES, catalog_language, locale_fragment};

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

#[cfg(test)]
pub(crate) fn settle_until(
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
