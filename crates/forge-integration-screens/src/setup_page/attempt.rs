use std::sync::Arc;

use forge_components::{PushToast, ToastKind, tr};
use forge_platform_core::{SetupFailure, SetupStep, SetupSuccess, SetupTarget};
use forge_ui_base::user_text_string;
use gpui::{AsyncApp, Context, WeakEntity};
use tokio::sync::mpsc;

use super::form::AttemptStatus;
use super::targets::TargetSource;
use super::{SetupCommitted, SetupPage, Work};
use crate::setup_progress::{settled_step, steps_on_runtime};

const LINE_JOINER: &str = " · ";

fn joined_lines(success: &SetupSuccess) -> Option<String> {
    (!success.lines.is_empty()).then(|| {
        success
            .lines
            .iter()
            .map(user_text_string)
            .collect::<Vec<_>>()
            .join(LINE_JOINER)
    })
}

impl SetupPage {
    pub(super) fn is_committing(&self) -> bool {
        matches!(self.work, Work::Committing { .. })
    }

    pub(super) fn is_testing(&self) -> bool {
        matches!(self.work, Work::Testing)
    }

    pub(super) fn testing_text(&self) -> String {
        self.target_texts().map_or_else(
            || tr!("integration_setup_testing"),
            |texts| user_text_string(&texts.load.busy),
        )
    }

    pub(super) fn on_test(&mut self, cx: &mut Context<Self>) {
        if !self.can_test(cx) {
            return;
        }
        let source = if self.typed_secret(cx).is_empty() {
            TargetSource::Stored
        } else {
            TargetSource::Pasted
        };
        let progress = Arc::clone(&self.launch.setup).probe(self.draft(false, None, cx));
        self.work = Work::Testing;
        self.mark_rejected_field(None, cx);
        self.status = Some(AttemptStatus::Busy(self.testing_text()));
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            settled_step(progress),
            move |this, step, cx| this.apply_probe(source, step, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_probe(
        &mut self,
        source: TargetSource,
        step: Option<SetupStep>,
        cx: &mut Context<Self>,
    ) {
        self.work = Work::Idle;
        self.mark_rejected_field(None, cx);
        self.status = match step {
            Some(SetupStep::ChooseTarget { targets }) => self.offer_targets(source, targets),
            Some(SetupStep::Succeeded(success)) => Some(AttemptStatus::Success {
                title: tr!("integration_setup_test_successful"),
                detail: joined_lines(&success),
            }),
            Some(SetupStep::Failed(failure)) => {
                Some(self.failure_status(&failure, tr!("integration_setup_test_failed"), cx))
            }
            Some(SetupStep::Busy | SetupStep::AwaitingOutside { .. }) | None => None,
        };
        cx.notify();
    }

    fn offer_targets(
        &mut self,
        source: TargetSource,
        targets: Vec<SetupTarget>,
    ) -> Option<AttemptStatus> {
        let none_available = targets.is_empty();
        self.targets.offer(source, targets);
        let choice = self.declaration.target_choice.as_ref()?;
        none_available.then(|| AttemptStatus::Failure {
            title: tr!("integration_setup_test_failed"),
            detail: user_text_string(&choice.none_available),
        })
    }

    pub(super) fn on_pick_target(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.is_idle() {
            return;
        }
        self.targets.pick(id);
        self.status = None;
        cx.notify();
    }

    pub(super) fn on_submit(&mut self, cx: &mut Context<Self>) {
        if self.is_committing() {
            self.cancel_attempt(cx);
        } else {
            self.on_commit(cx);
        }
    }

    fn cancel_attempt(&mut self, cx: &mut Context<Self>) {
        self.work = Work::Idle;
        self.status = None;
        cx.notify();
    }

    fn on_commit(&mut self, cx: &mut Context<Self>) {
        if !self.can_commit(cx) {
            return;
        }
        let picks_target = self.declaration.target_choice.is_some();
        let target = picks_target.then(|| self.targets.picked.clone()).flatten();
        let reuse_stored = picks_target && self.targets.reuses_stored_secret();
        let progress = Arc::clone(&self.launch.setup).commit(self.draft(reuse_stored, target, cx));
        self.mark_rejected_field(None, cx);
        self.status = Some(AttemptStatus::Busy(tr!("integration_setup_connecting")));
        let steps = steps_on_runtime(&self.launch.rt_handle, progress);
        self.work = Work::Committing {
            _attempt: cx.spawn(async move |this, cx| follow_commit(steps, this, cx).await),
        };
        cx.notify();
    }

    fn apply_commit_step(&mut self, step: SetupStep, cx: &mut Context<Self>) {
        match step {
            SetupStep::Busy => {}
            SetupStep::AwaitingOutside { prompt } => {
                self.status = Some(AttemptStatus::AwaitingOutside {
                    title: tr!(
                        "integration_setup_awaiting_title",
                        service = self.service_name.clone()
                    ),
                    prompt: user_text_string(&prompt),
                });
            }
            SetupStep::Succeeded(success) => {
                self.work = Work::Idle;
                self.status = None;
                if let Some(lines) = joined_lines(&success) {
                    cx.push_toast(ToastKind::Success, lines);
                }
                cx.emit(SetupCommitted);
            }
            SetupStep::Failed(failure) => {
                self.work = Work::Idle;
                self.status =
                    Some(self.failure_status(&failure, tr!("integration_setup_failed"), cx));
            }
            SetupStep::ChooseTarget { .. } => self.cancel_attempt(cx),
        }
        cx.notify();
    }

    fn mark_rejected_field(&mut self, failure: Option<&SetupFailure>, cx: &mut Context<Self>) {
        let rejected = failure.and_then(|failure| failure.field.as_deref());
        for field in &self.inputs {
            let invalid = rejected == Some(field.key.as_str());
            field
                .input
                .update(cx, |input, cx| input.set_invalid(invalid, cx));
        }
    }

    fn failure_status(
        &mut self,
        failure: &SetupFailure,
        title: String,
        cx: &mut Context<Self>,
    ) -> AttemptStatus {
        self.mark_rejected_field(Some(failure), cx);
        AttemptStatus::Failure {
            title: if failure.field.is_some() {
                tr!("integration_setup_error_title")
            } else {
                title
            },
            detail: user_text_string(&failure.message),
        }
    }
}

async fn follow_commit(
    mut steps: mpsc::UnboundedReceiver<SetupStep>,
    this: WeakEntity<SetupPage>,
    cx: &mut AsyncApp,
) -> gpui::Result<()> {
    while let Some(step) = steps.recv().await {
        let settled = step.is_settled();
        this.update(cx, |page, cx| page.apply_commit_step(step, cx))?;
        if settled {
            return Ok(());
        }
    }
    this.update(cx, |page, cx| page.cancel_attempt(cx))
}
