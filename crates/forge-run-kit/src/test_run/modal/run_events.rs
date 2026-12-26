use super::{RowStatus, TestRunEvent, TestRunModal, TestRunPhase};
use forge_components::tr;
use forge_events::{
    ActionDone, ActionSkipped, ActionStarted, Event, RunOutcome, SubActionDone, SubActionRun,
    TypedEvent,
};
use forge_ui_base::resolve_user_text;
use gpui::{Context, SharedString};

impl TestRunModal {
    pub(super) fn on_test_event(&mut self, event: &Event, cx: &mut Context<Self>) -> bool {
        match event.kind.as_str() {
            ActionStarted::KIND => ActionStarted::from_event(event)
                .is_some_and(|started| self.on_action_started(event, started, cx)),
            ActionSkipped::KIND => ActionSkipped::from_event(event)
                .is_some_and(|skipped| self.on_action_skipped(event, skipped, cx)),
            SubActionRun::KIND => SubActionRun::from_event(event)
                .is_some_and(|run| self.on_step_started(event, run, cx)),
            SubActionDone::KIND => SubActionDone::from_event(event)
                .is_some_and(|done| self.on_step_done(event, done, cx)),
            ActionDone::KIND => ActionDone::from_event(event)
                .is_some_and(|done| self.on_action_done(event, done, cx)),
            _ => false,
        }
    }

    fn on_action_started(
        &mut self,
        event: &Event,
        started: ActionStarted,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.root.is_some()
            || started.action_id != self.action_id
            || event.caused_by != Some(self.dispatched)
        {
            return false;
        }
        self.root = Some(event.id);
        if !self.phase.is_terminal() || matches!(self.phase, TestRunPhase::NotStarted) {
            self.phase = TestRunPhase::Running;
        }
        cx.notify();
        false
    }

    fn on_action_skipped(
        &mut self,
        event: &Event,
        skipped: ActionSkipped,
        cx: &mut Context<Self>,
    ) -> bool {
        if skipped.action_id == self.action_id
            && event.caused_by == Some(self.dispatched)
            && matches!(self.phase, TestRunPhase::Awaiting)
        {
            self.phase = TestRunPhase::NotStarted;
            cx.notify();
            return true;
        }
        false
    }

    fn on_step_started(
        &mut self,
        event: &Event,
        run: SubActionRun,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(root) = self.root else {
            return false;
        };
        if event.caused_by != Some(root) {
            return false;
        }
        if let Some(index) = step_row_index(run.step_index) {
            self.top_run_ids.insert(event.id, index);
            if let Some(row) = self.rows.get_mut(index) {
                row.status = RowStatus::Running;
            }
            cx.notify();
        }
        false
    }

    fn on_step_done(&mut self, event: &Event, done: SubActionDone, cx: &mut Context<Self>) -> bool {
        let Some(root) = self.root else {
            return false;
        };
        let is_disabled_top = event.caused_by == Some(root);
        let is_executed_top = event
            .caused_by
            .is_some_and(|c| self.top_run_ids.contains_key(&c));
        if !is_disabled_top && !is_executed_top {
            return false;
        }
        if let Some(index) = step_row_index(done.step_index)
            && let Some(row) = self.rows.get_mut(index)
        {
            row.status = row_status_from_done(&done);
            cx.notify();
        }
        false
    }

    fn on_action_done(&mut self, event: &Event, done: ActionDone, cx: &mut Context<Self>) -> bool {
        if event.caused_by != self.root {
            return false;
        }
        if done.outcome == RunOutcome::Failed {
            let step = self
                .rows
                .iter()
                .rposition(|r| matches!(r.status, RowStatus::Failed { .. }))
                .unwrap_or(self.rows.len().saturating_sub(1));
            self.phase = TestRunPhase::Halted { step };
        } else {
            self.phase = TestRunPhase::Done {
                errors: self.errors(),
            };
        }
        cx.emit(TestRunEvent::DetailChanged(self.action_id));
        cx.notify();
        true
    }
}

fn step_row_index(step_index: usize) -> Option<usize> {
    (step_index != usize::MAX).then_some(step_index)
}

fn row_status_from_done(done: &SubActionDone) -> RowStatus {
    match done.outcome {
        RunOutcome::Failed => RowStatus::Failed {
            message: done
                .message_text
                .as_ref()
                .map(|text| SharedString::from(resolve_user_text(text).inline()))
                .unwrap_or_else(|| tr!("action_editor_test_run_default_error").into()),
        },
        RunOutcome::Skipped => RowStatus::Skipped,
        RunOutcome::Success => RowStatus::Ok {
            ms: done.duration_ms,
        },
    }
}
