use forge_integration_lifecycle::LifecycleStates;
use forge_platform_core::IntegrationCategory;
use forge_ui_base::test_support::{install_presentation, nav_log};
use forge_ui_base::{NavRequested, Screen};
use gpui::{AppContext as _, Context, Entity, EventEmitter, Render, TestAppContext, Window};

mod fake_collections;

pub use fake_collections::{FakeCollections, REWARDS, foreign_reward, owned_reward, reward};

use crate::hub_crumb::hub_crumb_id;
use crate::integration_lifecycle::IntegrationLifecycle;
use crate::integration_switch::IntegrationSwitch;

const CRUMB_WINDOW_W: f32 = 1000.0;
const CRUMB_WINDOW_H: f32 = 700.0;

pub fn hub_crumb_targets<V>(
    cx: &mut TestAppContext,
    category: Option<IntegrationCategory>,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Vec<Screen>
where
    V: Render + EventEmitter<NavRequested>,
{
    install_presentation(cx);
    let (view, vcx) = cx.add_window_view(build);
    let log = vcx.update(|_, cx| nav_log(&view, cx));
    vcx.simulate_resize(gpui::size(
        gpui::px(CRUMB_WINDOW_W),
        gpui::px(CRUMB_WINDOW_H),
    ));
    vcx.run_until_parked();
    forge_ui_base::test_support::click_selector(vcx, hub_crumb_id(category).leak());
    log.read_with(vcx, |log, _| log.screens())
}

pub fn lifecycle_switch(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    initial: LifecycleStates,
) -> (Entity<IntegrationLifecycle>, IntegrationSwitch) {
    let (settings, _writes) = forge_host::test_support::test_backend();
    let supervisor = forge_host::test_support::idle_supervisor(rt, settings.settings_repo(), &[]);
    cx.update(|cx| {
        let lifecycle = cx.new(|_| IntegrationLifecycle::new(initial));
        let switch = IntegrationSwitch::new(lifecycle.clone(), supervisor);
        (lifecycle, switch)
    })
}

pub fn switch_lifecycle(
    cx: &mut TestAppContext,
    lifecycle: &Entity<IntegrationLifecycle>,
    states: LifecycleStates,
) {
    lifecycle.update(cx, |lifecycle, cx| {
        lifecycle.replace(states);
        cx.notify();
    });
    cx.run_until_parked();
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;
    use forge_types::IntegrationId;

    use crate::locale_fragment;

    pub(crate) use forge_host::test_support::{
        SettingWrite, idle_supervisor, pump, runtime, sandboxed_provider, test_backend,
    };
    pub(crate) use forge_integration_lifecycle::test_support::start_failure;
    pub(crate) use forge_registry::{owned_sub_actions, owned_triggers};
    pub(crate) use forge_storage::test_support::{link, seed_action, seed_trigger};
    pub(crate) use forge_test_support::toggled_step;
    pub(crate) use forge_ui_base::test_support::{click_selector, error_toasts, settle_until};

    pub(crate) fn install_language(lang: Language) {
        let catalog = forge_ui_base::catalog_language(lang);
        forge_components::install_thread_language(
            catalog,
            &[locale_fragment(lang), forge_ui_base::locale_fragment(lang)],
        );
    }

    pub(crate) fn declared(id: &'static str) -> forge_platform_core::IntegrationDeclaration {
        forge_host::integration_catalog::declaration_of(&IntegrationId::from_static(id))
            .expect("the host declares every built-in integration")
    }
}
