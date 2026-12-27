use super::duration_choice::DurationChoice;
use super::restrictions::{IssuedRestriction, RestrictionLift};
use super::viewer_actions::{ViewerAction, ViewerTarget};
use forge_components::{
    Confirm, ConfirmTone, ForgePalette, PushToast, ToastKind, confirm_modal, fmt_duration, overlay,
    tr,
};
use forge_engine::ActionEngineHandle;
use forge_types::SubActionStep;
use forge_ui_base::RepoFailure;
use gpui::{AnyElement, ClickEvent, Context, EventEmitter, prelude::*};

pub(super) enum ChatModerationEvent {
    Moderated(ViewerTarget, IssuedRestriction),
    Lifted(ViewerTarget),
}

pub(super) struct ChatModeration {
    pub(super) action_engine: ActionEngineHandle,
    rt_handle: tokio::runtime::Handle,
    pub(super) pending_ban: Confirm<ViewerTarget>,
    pub(super) duration: DurationChoice,
}

impl EventEmitter<ChatModerationEvent> for ChatModeration {}

impl ChatModeration {
    pub(super) fn new(
        action_engine: ActionEngineHandle,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            action_engine,
            rt_handle,
            pending_ban: Confirm::default(),
            duration: DurationChoice::new(cx),
        }
    }

    pub(super) fn run_viewer_action(
        &self,
        target: &ViewerTarget,
        action: ViewerAction,
        toast: impl FnOnce(Result<(), RepoFailure>) -> (ToastKind, String) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(step) = target.step(&action) else {
            return;
        };
        let settled = match IssuedRestriction::of(&action) {
            Some(issued) => Some(ChatModerationEvent::Moderated(target.clone(), issued)),
            None => matches!(action, ViewerAction::Unban)
                .then(|| ChatModerationEvent::Lifted(target.clone())),
        };
        self.dispatch(
            step,
            target.builtin_id(),
            target.label(&action),
            toast,
            settled,
            cx,
        );
    }

    pub(super) fn dispatch_quick_action(
        &self,
        step: SubActionStep,
        builtin_id: String,
        label: String,
        toast: impl FnOnce(Result<(), RepoFailure>) -> (ToastKind, String) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(step, builtin_id, label, toast, None, cx);
    }

    fn dispatch(
        &self,
        step: SubActionStep,
        builtin_id: String,
        label: String,
        toast: impl FnOnce(Result<(), RepoFailure>) -> (ToastKind, String) + 'static,
        settled: Option<ChatModerationEvent>,
        cx: &mut Context<Self>,
    ) {
        let engine = self.action_engine.clone();
        let reply = forge_ui_base::on_runtime(&self.rt_handle, async move {
            forge_run_kit::run_quick_step(
                engine,
                step,
                forge_engine::QuickActionOrigin { builtin_id, label },
            )
            .await
        });
        cx.spawn(async move |this, cx| {
            let outcome = reply
                .await
                .unwrap_or_else(|_| Err(RepoFailure::localized(tr!("chat_dispatch_cancelled"))));
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |_, cx| {
                let succeeded = outcome.is_ok();
                let (kind, message) = toast(outcome);
                cx.push_toast(kind, message);
                if let (true, Some(event)) = (succeeded, settled) {
                    cx.emit(event);
                }
            });
        })
        .detach();
    }

    pub(super) fn shoutout_viewer(&self, target: &ViewerTarget, cx: &mut Context<Self>) {
        self.run_viewer_action(
            target,
            ViewerAction::Shoutout,
            |outcome| match outcome {
                Ok(()) => (ToastKind::Success, tr!("chat_drawer_shoutout_sent")),
                Err(e) => (
                    ToastKind::Error,
                    tr!("chat_drawer_shoutout_failed", error = e.text()),
                ),
            },
            cx,
        );
    }

    pub(super) fn timeout_viewer(
        &self,
        target: &ViewerTarget,
        seconds: i64,
        cx: &mut Context<Self>,
    ) {
        let duration = fmt_duration(seconds);
        self.run_viewer_action(
            target,
            ViewerAction::Timeout { seconds },
            move |outcome| match outcome {
                Ok(()) => (
                    ToastKind::Success,
                    tr!("chat_timeout_sent", duration = duration),
                ),
                Err(e) => (
                    ToastKind::Error,
                    tr!("chat_drawer_timeout_failed", error = e.text()),
                ),
            },
            cx,
        );
    }

    pub(super) fn lift_viewer(
        &self,
        target: &ViewerTarget,
        lift: RestrictionLift,
        cx: &mut Context<Self>,
    ) {
        if lift.refusal.is_some() {
            return;
        }
        self.run_viewer_action(
            target,
            ViewerAction::Unban,
            move |outcome| lift.toast(outcome),
            cx,
        );
    }

    pub(super) fn request_ban(&mut self, target: ViewerTarget, cx: &mut Context<Self>) {
        self.pending_ban.request(target);
        cx.notify();
    }

    pub(super) fn cancel_ban(&mut self, cx: &mut Context<Self>) {
        self.pending_ban.cancel();
        cx.notify();
    }

    pub(super) fn confirm_ban(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.pending_ban.take() {
            self.ban_viewer(&target, cx);
        }
        cx.notify();
    }

    pub(super) fn ban_viewer(&self, target: &ViewerTarget, cx: &mut Context<Self>) {
        self.run_viewer_action(
            target,
            ViewerAction::Ban,
            |outcome| match outcome {
                Ok(()) => (ToastKind::Success, tr!("chat_drawer_ban_sent")),
                Err(e) => (
                    ToastKind::Error,
                    tr!("chat_drawer_ban_failed", error = e.text()),
                ),
            },
            cx,
        );
    }

    pub(super) fn render_ban_confirm(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let target = self.pending_ban.get()?;
        let card = confirm_modal(
            tr!("chat_ban_confirm_title"),
            tr!("chat_ban_confirm_message", name = target.name.as_str()),
            ConfirmTone::Destructive,
            palette,
        )
        .esc_hint(tr!("widget_confirm_esc_to_cancel"))
        .on_cancel(
            "chat-ban-cancel",
            tr!("common_cancel"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_ban(cx)),
        )
        .on_confirm(
            "chat-ban-confirm",
            tr!("chat_ctx_ban"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.confirm_ban(cx)),
        );
        let view = cx.entity();
        Some(
            overlay(card, palette)
                .on_dismiss("chat-ban-scrim", move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel_ban(cx));
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use forge_components::{ToastKind, Toasts};
    use forge_platform_core::{BanDuration, UnbanAbility, UnbanRefusal, ViewerRestriction};
    use forge_registry::SubActionRegistry;
    use forge_types::{PlatformId, SubActionConfig, SubActionOutcome, WallClock};
    use gpui::{AppContext as _, Entity, Subscription, TestAppContext};
    use time::OffsetDateTime;

    use super::{ChatModeration, ChatModerationEvent};
    use crate::chat::banned_panel::tests::{ModerationRunner, engine_with, settle};
    use crate::chat::restrictions::{IssuedRestriction, RestrictionLift, ViewerRestrictions};
    use crate::chat::viewer_actions::{ViewerAction, ViewerTarget};
    use crate::chat_feed::ChatFeed;
    use crate::test_support::runtime;

    const UNBAN_KIND: &str = "twitch.moderation.unban_user";
    const TIMEOUT_KIND: &str = "twitch.moderation.timeout_user";

    struct FixedClock;

    impl WallClock for FixedClock {
        fn now(&self) -> OffsetDateTime {
            OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid instant")
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Settled {
        Moderated(ViewerTarget, IssuedRestriction),
        Lifted(ViewerTarget),
    }

    struct Rig {
        moderation: Entity<ChatModeration>,
        unbans: Arc<Mutex<Vec<SubActionConfig>>>,
        settled: Rc<RefCell<Vec<Settled>>>,
        _events: Subscription,
    }

    impl Rig {
        fn mount(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Self {
            let _enter = rt.enter();
            cx.update(|cx| cx.set_global(Toasts::new()));
            let unbans = Arc::new(Mutex::new(Vec::new()));
            let mut registry = SubActionRegistry::new();
            registry
                .register(Box::new(ModerationRunner {
                    kind: UNBAN_KIND,
                    seen: Arc::clone(&unbans),
                    outcome: SubActionOutcome::Success,
                }))
                .expect("one unban runner");
            registry
                .register(Box::new(ModerationRunner {
                    kind: TIMEOUT_KIND,
                    seen: Arc::default(),
                    outcome: SubActionOutcome::Success,
                }))
                .expect("one timeout runner");
            let engine = engine_with(registry);
            let handle = rt.handle().clone();
            let moderation = cx.new(|cx| ChatModeration::new(engine, handle, cx));
            let settled = Rc::new(RefCell::new(Vec::new()));
            let seen = Rc::clone(&settled);
            let events = cx.update(|cx| {
                cx.subscribe(&moderation, move |_, event: &ChatModerationEvent, _| {
                    seen.borrow_mut().push(match event {
                        ChatModerationEvent::Moderated(target, issued) => {
                            Settled::Moderated(target.clone(), *issued)
                        }
                        ChatModerationEvent::Lifted(target) => Settled::Lifted(target.clone()),
                    });
                })
            });
            Self {
                moderation,
                unbans,
                settled,
                _events: events,
            }
        }
    }

    fn viewer() -> ViewerTarget {
        ViewerTarget {
            platform: PlatformId::Twitch,
            name: "viewer".to_owned(),
            viewer_id: Some("42".to_owned()),
        }
    }

    fn banned_lift(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        unban: UnbanAbility,
    ) -> RestrictionLift {
        let feed = cx.new(|_| ChatFeed::default());
        let clock: Arc<dyn WallClock> = Arc::new(FixedClock);
        let handle = rt.handle().clone();
        let restrictions = cx.new(|cx| ViewerRestrictions::new(feed, handle, clock, cx));
        restrictions.update(cx, |restrictions, cx| {
            let ticket = restrictions.listing_ticket(PlatformId::Twitch);
            restrictions.apply_listing(
                PlatformId::Twitch,
                ticket,
                &[ViewerRestriction {
                    viewer_id: "42".to_owned(),
                    duration: BanDuration::Permanent,
                    unban,
                }],
                false,
                cx,
            );
        });
        restrictions
            .read_with(cx, |restrictions, _| restrictions.lift_of(&viewer()))
            .expect("a banned viewer can be lifted")
    }

    mod viewer_action {
        use super::*;

        #[gpui::test]
        fn unban_success_reports_viewer_lifted(cx: &mut TestAppContext) {
            let rt = runtime();
            let rig = Rig::mount(cx, &rt);

            rig.moderation.update(cx, |moderation, cx| {
                moderation.run_viewer_action(
                    &viewer(),
                    ViewerAction::Unban,
                    |_| (ToastKind::Success, String::new()),
                    cx,
                )
            });
            settle(cx, &rt);

            assert_eq!(*rig.settled.borrow(), [Settled::Lifted(viewer())]);
        }

        #[gpui::test]
        fn timeout_success_reports_viewer_moderated_for_its_length(cx: &mut TestAppContext) {
            let rt = runtime();
            let rig = Rig::mount(cx, &rt);

            rig.moderation.update(cx, |moderation, cx| {
                moderation.run_viewer_action(
                    &viewer(),
                    ViewerAction::Timeout { seconds: 600 },
                    |_| (ToastKind::Success, String::new()),
                    cx,
                )
            });
            settle(cx, &rt);

            assert_eq!(
                *rig.settled.borrow(),
                [Settled::Moderated(
                    viewer(),
                    IssuedRestriction::Timeout(std::time::Duration::from_secs(600))
                )]
            );
        }
    }

    mod lift {
        use super::*;

        #[gpui::test]
        fn allowed_ban_sends_unban(cx: &mut TestAppContext) {
            let rt = runtime();
            let rig = Rig::mount(cx, &rt);
            let lift = banned_lift(cx, &rt, UnbanAbility::Allowed);

            rig.moderation.update(cx, |moderation, cx| {
                moderation.lift_viewer(&viewer(), lift, cx)
            });
            settle(cx, &rt);

            assert_eq!(rig.unbans.lock().unwrap().len(), 1);
        }

        #[gpui::test]
        fn refused_ban_sends_nothing(cx: &mut TestAppContext) {
            let rt = runtime();
            let rig = Rig::mount(cx, &rt);
            let lift = banned_lift(
                cx,
                &rt,
                UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge),
            );

            rig.moderation.update(cx, |moderation, cx| {
                moderation.lift_viewer(&viewer(), lift, cx)
            });
            settle(cx, &rt);

            assert_eq!(
                (rig.unbans.lock().unwrap().len(), rig.settled.borrow().len()),
                (0, 0)
            );
        }
    }
}
