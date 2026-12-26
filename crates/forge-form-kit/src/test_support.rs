use forge_components::TextInput;
use gpui::Entity;

use crate::{AmountScale, ConfigField, TriggerFillForm};

pub fn unit_picker_key(scale: &AmountScale, key: &str) -> String {
    scale.unit_picker_key(key)
}

pub fn fill_name_field(form: &TriggerFillForm) -> Entity<TextInput> {
    form.name_field.clone()
}

pub fn fill_fields(form: &TriggerFillForm) -> &[ConfigField] {
    &form.fields
}

pub fn fill_saving(form: &TriggerFillForm) -> bool {
    form.saving
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;

    pub(crate) use forge_host::test_support::{
        ReadFault, SettingWrite, TestBackend, alive_tasks, every_registry_entry, runtime,
        test_backend, within_hang_guard, writes_to,
    };
    pub(crate) use forge_integration_presence::test_support::{
        FakeCollections, foreign_reward, owned_reward,
    };
    pub(crate) use forge_registry::{Declares, StubTrigger, trigger_registry};
    pub(crate) use forge_ui_base::test_support::{FORMAT_ISOLATES, install_presentation};

    use crate::locale_fragment;

    const PUMP_HANG_GUARD: std::time::Duration = forge_test_support::HANG_GUARD;

    const PRODUCER_CATALOGS: [forge_types::MessageCatalog; 3] = [
        forge_registry::CONDITION_MESSAGES,
        forge_registry::CONFIG_MESSAGES,
        forge_engine::ENGINE_MESSAGES,
    ];

    fn own_catalogs(lang: Language) -> Vec<&'static str> {
        [locale_fragment(lang), forge_ui_base::locale_fragment(lang)]
            .into_iter()
            .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
                Language::En => catalog.en_ftl,
                Language::Uk => catalog.uk_ftl,
            }))
            .collect()
    }

    pub(crate) fn install_language(lang: Language) {
        forge_components::install_thread_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
        );
    }

    pub(crate) fn message_in(lang: Language, key: &str) -> String {
        forge_components::resolve_in_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
            key,
        )
    }

    pub(crate) fn error_toasts(cx: &gpui::App) -> usize {
        cx.global::<forge_components::Toasts>()
            .items()
            .iter()
            .filter(|toast| toast.kind == forge_components::ToastKind::Error)
            .count()
    }

    const QUIET_ROUNDS_TO_SETTLE: usize = 2;
    const UNDRIVEN_FENCE_WAIT: std::time::Duration = std::time::Duration::from_millis(20);

    pub(crate) fn settle_runtime_work(cx: &mut gpui::TestAppContext, rt: &tokio::runtime::Runtime) {
        settle_until_runtime_quiet(cx, rt, forge_host::test_support::run_until_tasks_park);
    }

    fn settle_until_runtime_quiet(
        cx: &mut gpui::TestAppContext,
        rt: &tokio::runtime::Runtime,
        run_tasks: fn(&tokio::runtime::Runtime),
    ) {
        let deadline = std::time::Instant::now() + PUMP_HANG_GUARD;
        let mut quiet_rounds = 0;
        let mut last_alive = usize::MAX;
        while quiet_rounds < QUIET_ROUNDS_TO_SETTLE {
            let stayed_idle = settle_one_runtime_round(cx, rt, run_tasks);
            let alive = alive_tasks(rt);
            quiet_rounds = if stayed_idle && alive == last_alive {
                quiet_rounds + 1
            } else {
                0
            };
            last_alive = alive;
            assert!(
                std::time::Instant::now() < deadline,
                "the runtime never went quiet"
            );
        }
    }

    fn settle_one_runtime_round(
        cx: &mut gpui::TestAppContext,
        rt: &tokio::runtime::Runtime,
        run_tasks: fn(&tokio::runtime::Runtime),
    ) -> bool {
        let gpui_was_idle = gpui_drained_without_work(cx);
        run_tasks(rt);
        let blocking_pool_was_idle = blocking_pool_drained_without_wakes(rt);
        run_tasks(rt);
        let gpui_stayed_idle = gpui_drained_without_work(cx);
        gpui_was_idle && blocking_pool_was_idle && gpui_stayed_idle
    }

    fn gpui_drained_without_work(cx: &mut gpui::TestAppContext) -> bool {
        let worked = cx.executor().tick();
        cx.run_until_parked();
        !worked
    }

    fn blocking_pool_drained_without_wakes(rt: &tokio::runtime::Runtime) -> bool {
        let (reached, fenced) = std::sync::mpsc::channel();
        let fence = rt.spawn_blocking(move || reached.send(()));
        if fenced.recv_timeout(UNDRIVEN_FENCE_WAIT).is_ok() {
            return rt.metrics().global_queue_depth() == 0;
        }
        let reached_fence = rt.block_on(within_hang_guard(fence)).expect("fence");
        assert!(reached_fence.is_ok(), "the fence lost its waiter");
        false
    }
}
