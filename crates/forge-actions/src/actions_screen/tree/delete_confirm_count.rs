use super::*;

impl ActionTree {
    pub(super) fn load_delete_scheduled_count(&mut self, id: ActionId, cx: &mut Context<Self>) {
        self.delete_scheduled_count = None;
        let Some(repo) = self.scheduled_runs.as_ref().map(Arc::clone) else {
            return;
        };
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            async move { repo.count_pending_for_action(id).await },
            move |this, result, cx| {
                if let Ok(count) = result {
                    this.delete_scheduled_count = Some((id, count));
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(super) fn delete_scheduled_note(&self, id: ActionId) -> Option<String> {
        match self.delete_scheduled_count {
            Some((counted, count)) if counted == id && count > 0 => Some(tr!(
                "actions_delete_scheduled_runs",
                count = i64::try_from(count).unwrap_or(i64::MAX)
            )),
            Some((counted, _)) if counted == id => None,
            _ if self.scheduled_runs.is_some() => {
                Some(tr!("actions_delete_scheduled_runs_unknown"))
            }
            _ => None,
        }
    }
}
