use super::moderation::ChatModeration;
use super::viewer_actions::{ViewerAction, ViewerTarget};
use crate::integrations::integration_catalog::platform_display_name;
use forge_components::{
    DurationPick, ForgePalette, anchored_popover, duration_picker, fmt_duration, tr,
};
use forge_host::integration_catalog::timeout_range;
use forge_types::PlatformId;
use gpui::{AnyElement, App, Context, FocusHandle, Pixels, Point, Window, prelude::*};

pub(super) struct DurationRequest {
    pub(super) target: ViewerTarget,
    pub(super) position: Point<Pixels>,
}

pub(super) struct DurationChoice {
    pub(super) request: Option<DurationRequest>,
    focus: FocusHandle,
    focus_restore: Option<FocusHandle>,
}

impl DurationChoice {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            request: None,
            focus: cx.focus_handle(),
            focus_restore: None,
        }
    }

    fn drive_focus(&mut self, window: &mut Window, cx: &mut App) {
        if self.request.is_some() {
            if !self.focus.contains_focused(window, cx) {
                if self.focus_restore.is_none() {
                    self.focus_restore = window.focused(cx);
                }
                window.focus(&self.focus, cx);
            }
        } else if let Some(prev) = self.focus_restore.take()
            && (self.focus.contains_focused(window, cx) || window.focused(cx).is_none())
        {
            window.focus(&prev, cx);
        }
    }
}

pub(super) fn offers_duration_choice(target: &ViewerTarget) -> bool {
    timeout_ceiling(target).is_some() || target.supports(&ViewerAction::Ban)
}

fn timeout_ceiling(target: &ViewerTarget) -> Option<i64> {
    let max_seconds = timeout_range(target.platform).max_seconds();
    target
        .supports(&ViewerAction::Timeout {
            seconds: max_seconds,
        })
        .then_some(max_seconds)
}

pub(super) fn timeout_limit_hint(platform: PlatformId) -> String {
    let limit = fmt_duration(timeout_range(platform).max_seconds());
    match platform {
        PlatformId::YouTube => tr!("chat_timeout_limit_forge", limit = limit),
        PlatformId::Twitch | PlatformId::Kick => tr!(
            "chat_timeout_limit_platform",
            platform = platform_display_name(platform),
            limit = limit
        ),
    }
}

impl ChatModeration {
    pub(super) fn request_duration(
        &mut self,
        target: ViewerTarget,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.duration.request = Some(DurationRequest { target, position });
        cx.notify();
    }

    pub(super) fn close_duration(&mut self, cx: &mut Context<Self>) {
        if self.duration.request.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn pick_duration(&mut self, pick: DurationPick, cx: &mut Context<Self>) {
        let Some(request) = self.duration.request.take() else {
            return;
        };
        match pick {
            DurationPick::Seconds(seconds) => {
                let seconds = timeout_range(request.target.platform).clamp(seconds);
                self.timeout_viewer(&request.target, seconds, cx);
            }
            DurationPick::Permanent => self.request_ban(request.target, cx),
        }
        cx.notify();
    }

    pub(super) fn render_duration_picker(
        &mut self,
        palette: &ForgePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.duration.drive_focus(window, cx);
        let request = self.duration.request.as_ref()?;
        let target = &request.target;
        let view = cx.entity();
        let pick_view = view.clone();
        let picker = duration_picker("chat-duration-picker", palette)
            .title(target.name.clone())
            .timeouts_up_to(timeout_ceiling(target), timeout_limit_hint(target.platform))
            .permanent(target.supports(&ViewerAction::Ban))
            .on_pick(move |pick, _window, cx| {
                pick_view.update(cx, |this, cx| this.pick_duration(pick, cx));
            });
        Some(
            anchored_popover(request.position, picker)
                .dismiss_on_escape(&self.duration.focus)
                .on_dismiss(move |_window, cx| {
                    view.update(cx, |this, cx| this.close_duration(cx));
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use forge_components::{DurationPick, Toasts, offered_presets};
    use forge_registry::SubActionRegistry;
    use forge_types::{PlatformId, SubActionConfig, SubActionOutcome, Variant};
    use gpui::{AppContext as _, Entity, Point, TestAppContext};

    use super::{offers_duration_choice, timeout_ceiling};
    use crate::audience::chat::banned_panel::tests::{ModerationRunner, engine_with, settle};
    use crate::audience::chat::moderation::ChatModeration;
    use crate::audience::chat::viewer_actions::ViewerTarget;
    use crate::test_support::runtime;

    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;

    const STEP_KINDS: [&str; 4] = [
        "twitch.moderation.timeout_user",
        "twitch.moderation.ban_user",
        "kick.moderation.timeout",
        "kick.moderation.ban",
    ];

    fn viewer(platform: PlatformId, viewer_id: Option<&str>) -> ViewerTarget {
        ViewerTarget {
            platform,
            name: "viewer".to_owned(),
            viewer_id: viewer_id.map(str::to_owned),
        }
    }

    struct Rig {
        moderation: Entity<ChatModeration>,
        seen: Vec<(&'static str, Arc<Mutex<Vec<SubActionConfig>>>)>,
    }

    impl Rig {
        fn mount(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Self {
            let _enter = rt.enter();
            cx.update(|cx| cx.set_global(Toasts::new()));
            let mut registry = SubActionRegistry::new();
            let mut seen = Vec::new();
            for kind in STEP_KINDS {
                let configs = Arc::new(Mutex::new(Vec::new()));
                registry
                    .register(Box::new(ModerationRunner {
                        kind,
                        seen: Arc::clone(&configs),
                        outcome: SubActionOutcome::Success,
                    }))
                    .expect("distinct kinds");
                seen.push((kind, configs));
            }
            let engine = engine_with(registry);
            let handle = rt.handle().clone();
            let moderation = cx.new(|cx| ChatModeration::new(engine, handle, cx));
            Self { moderation, seen }
        }

        fn choose(&self, cx: &mut TestAppContext, target: ViewerTarget) {
            self.moderation.update(cx, |moderation, cx| {
                moderation.request_duration(target, Point::default(), cx)
            });
        }

        fn pick(&self, cx: &mut TestAppContext, pick: DurationPick) {
            self.moderation
                .update(cx, |moderation, cx| moderation.pick_duration(pick, cx));
        }

        fn dispatched(&self) -> Vec<(&'static str, SubActionConfig)> {
            self.seen
                .iter()
                .flat_map(|(kind, configs)| {
                    configs
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|config| (*kind, config.clone()))
                        .collect::<Vec<_>>()
                })
                .collect()
        }

        fn asks_to_ban(&self, cx: &mut TestAppContext) -> bool {
            self.moderation
                .read_with(cx, |moderation, _| moderation.pending_ban.get().is_some())
        }
    }

    #[gpui::test]
    fn a_picked_timeout_is_snapped_to_what_the_platform_accepts(cx: &mut TestAppContext) {
        let rt = runtime();
        for (platform, seconds, kind, key, expected) in [
            (
                PlatformId::Kick,
                61,
                "kick.moderation.timeout",
                "duration_minutes",
                2,
            ),
            (
                PlatformId::Kick,
                i64::MAX,
                "kick.moderation.timeout",
                "duration_minutes",
                WEEK / MINUTE,
            ),
            (
                PlatformId::Twitch,
                2 * WEEK + 1,
                "twitch.moderation.timeout_user",
                "duration_seconds",
                2 * WEEK,
            ),
        ] {
            let rig = Rig::mount(cx, &rt);
            rig.choose(cx, viewer(platform, Some("42")));

            rig.pick(cx, DurationPick::Seconds(seconds));
            settle(cx, &rt);

            let dispatched = rig.dispatched();
            assert_eq!(dispatched.len(), 1, "{platform:?} {seconds}");
            assert_eq!(
                (dispatched[0].0, dispatched[0].1.get(key)),
                (kind, Some(&Variant::Int(expected))),
                "{platform:?} {seconds}"
            );
            assert!(!rig.asks_to_ban(cx), "{platform:?} {seconds}");
        }
    }

    #[gpui::test]
    fn picking_permanent_asks_to_confirm_the_ban_and_sends_nothing_yet(cx: &mut TestAppContext) {
        let rt = runtime();
        let rig = Rig::mount(cx, &rt);
        rig.choose(cx, viewer(PlatformId::Kick, Some("42")));

        rig.pick(cx, DurationPick::Permanent);
        settle(cx, &rt);

        assert_eq!((rig.asks_to_ban(cx), rig.dispatched()), (true, Vec::new()));
    }

    #[gpui::test]
    fn a_pick_with_no_open_choice_does_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        for closed_first in [false, true] {
            let rig = Rig::mount(cx, &rt);
            if closed_first {
                rig.choose(cx, viewer(PlatformId::Kick, Some("42")));
                rig.moderation
                    .update(cx, |moderation, cx| moderation.close_duration(cx));
            }

            rig.pick(cx, DurationPick::Seconds(600));
            rig.pick(cx, DurationPick::Permanent);
            settle(cx, &rt);

            assert_eq!(
                (rig.asks_to_ban(cx), rig.dispatched()),
                (false, Vec::new()),
                "closed_first={closed_first}"
            );
        }
    }

    #[gpui::test]
    fn a_choice_is_used_once(cx: &mut TestAppContext) {
        let rt = runtime();
        let rig = Rig::mount(cx, &rt);
        rig.choose(cx, viewer(PlatformId::Kick, Some("42")));

        rig.pick(cx, DurationPick::Seconds(600));
        rig.pick(cx, DurationPick::Seconds(600));
        settle(cx, &rt);

        assert_eq!(rig.dispatched().len(), 1);
    }

    #[test]
    fn the_duration_choice_is_offered_only_for_a_viewer_that_can_be_timed_out_or_banned() {
        for (target, offered) in [
            (viewer(PlatformId::Twitch, Some("42")), true),
            (viewer(PlatformId::Kick, Some("42")), true),
            (viewer(PlatformId::YouTube, Some("UC42")), true),
            (viewer(PlatformId::Twitch, None), false),
            (viewer(PlatformId::Kick, Some("not-a-number")), false),
            (viewer(PlatformId::YouTube, Some("")), false),
        ] {
            assert_eq!(offers_duration_choice(&target), offered, "{target:?}");
        }
    }

    #[test]
    fn each_platform_offers_only_the_presets_within_its_longest_timeout() {
        for (platform, expected) in [
            (
                PlatformId::Twitch,
                vec![10 * MINUTE, HOUR, DAY, WEEK, 2 * WEEK],
            ),
            (PlatformId::Kick, vec![10 * MINUTE, HOUR, DAY, WEEK]),
            (PlatformId::YouTube, vec![10 * MINUTE, HOUR, DAY]),
        ] {
            let ceiling = timeout_ceiling(&viewer(platform, Some("42")))
                .expect("a viewer with an id can be timed out");

            assert_eq!(
                offered_presets(ceiling).collect::<Vec<_>>(),
                expected,
                "{platform:?}"
            );
        }
    }
}
