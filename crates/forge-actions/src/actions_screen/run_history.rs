use super::*;
use forge_run_kit::{RunHistoryDismissed, RunHistoryModal, RunHistoryOpenIntegration};
use forge_ui_base::RepoFailure;

const RUN_HISTORY_PAGE: u32 = 50;

impl ScreenActionsView {
    pub(super) fn open_history_modal(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.tree.read(cx).selected() else {
            return;
        };
        let action_name = self
            .editor
            .read(cx)
            .open_action_name()
            .unwrap_or_else(|| tr!("action_editor_this_action"));

        let registry = Arc::clone(&self.deps.trigger_registry);
        let names = self.tree.read(cx).action_names();
        let view = cx.new(|_| RunHistoryModal::new(action_name, registry).with_action_names(names));
        let subs = [
            cx.subscribe(&view, Self::on_history_event),
            cx.subscribe(&view, Self::on_history_open_integration),
        ];
        self.modals.history = Some(HistoryModalHost {
            view: view.clone(),
            _subs: subs,
        });
        self.sync_step_drag_lock(cx);

        let service = Arc::clone(&self.deps.actions_service);
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            async move {
                service
                    .recent_runs(id, RUN_HISTORY_PAGE)
                    .await
                    .map_err(RepoFailure::from)
            },
            move |_this, result, cx| match result {
                Ok(runs) => view.update(cx, |modal, cx| modal.set_runs(runs, cx)),
                Err(failure) => {
                    on_repo_error(&failure, cx);
                    view.update(cx, |modal, cx| modal.set_error(failure, cx));
                }
            },
            cx,
        );
        cx.notify();
    }

    fn on_history_event(
        &mut self,
        _view: Entity<RunHistoryModal>,
        _event: &RunHistoryDismissed,
        cx: &mut Context<Self>,
    ) {
        self.modals.history = None;
        self.sync_step_drag_lock(cx);
        cx.notify();
    }

    fn on_history_open_integration(
        &mut self,
        _view: Entity<RunHistoryModal>,
        event: &RunHistoryOpenIntegration,
        cx: &mut Context<Self>,
    ) {
        self.modals.history = None;
        self.sync_step_drag_lock(cx);
        cx.emit(NavRequested(Screen::BuiltinDetail(event.0.clone())));
        cx.notify();
    }
}
