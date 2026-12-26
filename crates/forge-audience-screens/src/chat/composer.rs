use forge_integration_presence::{send_target, send_target_id, send_target_platforms};
use std::sync::Arc;

use forge_bus::EventBus;
use forge_components::{ForgePalette, ToastKind, tr};
use forge_platform_core::SenderPreference;
use forge_types::{EventId, PlatformId};
use gpui::{AppContext, Context, Entity, IntoElement, Render, SharedString, Subscription, Window};

use super::platform_gate::{platform_is_running, platform_switched_on};
use super::send_plan::{
    CHAT_SEND_RESPONSE_TIMEOUT, DeliveryResult, PlatformReach, SendPlan, SendRefusal, SendReport,
    collect_delivery, plan_send,
};
use crate::chat_input_bar::{InputBar, InputBarEvent, InputBarSwitch};
use crate::home_stats::HomeStats;
use forge_components::PushToast;
use forge_integration_presence::BotPresence;
use forge_integration_presence::IntegrationLifecycle;
use forge_ui_base::platform_display_name;

const BOT_SWITCH_OPTION: usize = 1;

pub(crate) struct ChatComposer {
    input: Entity<InputBar>,
    rt_handle: tokio::runtime::Handle,
    bus: Option<Arc<EventBus>>,
    home_stats: Entity<HomeStats>,
    lifecycle: Option<Entity<IntegrationLifecycle>>,
    bot_presence: Option<Entity<BotPresence>>,
    reach: PlatformReach,
    in_flight: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl ChatComposer {
    pub(crate) fn new(
        home_stats: Entity<HomeStats>,
        rt_handle: tokio::runtime::Handle,
        palette: ForgePalette,
        cx: &mut Context<Self>,
    ) -> Self {
        let targets = PlatformId::ALL
            .into_iter()
            .map(|platform| (send_target(platform, &palette), true))
            .collect();
        let input = cx.new(|cx| {
            InputBar::new(tr!("chat_send_placeholder_connected"), cx).with_targets(targets)
        });
        let subscriptions = vec![
            cx.subscribe(&input, Self::on_input_event),
            cx.observe(&home_stats, |this, _, cx| this.refresh_reach(cx)),
        ];
        let mut this = Self {
            input,
            rt_handle,
            bus: None,
            home_stats,
            lifecycle: None,
            bot_presence: None,
            reach: PlatformReach::default(),
            in_flight: None,
            _subscriptions: subscriptions,
        };
        this.reach = this.current_reach(cx);
        this.apply_reach(cx);
        this
    }

    pub(crate) fn set_bus(&mut self, bus: Arc<EventBus>, cx: &mut Context<Self>) {
        self.bus = Some(bus);
        cx.notify();
    }

    pub(crate) fn set_lifecycle(
        &mut self,
        lifecycle: Entity<IntegrationLifecycle>,
        cx: &mut Context<Self>,
    ) {
        self._subscriptions
            .push(cx.observe(&lifecycle, |this, _, cx| this.refresh_reach(cx)));
        self.lifecycle = Some(lifecycle);
        self.refresh_reach(cx);
    }

    pub(crate) fn set_bot_presence(
        &mut self,
        presence: Entity<BotPresence>,
        cx: &mut Context<Self>,
    ) {
        self._subscriptions
            .push(cx.observe(&presence, |this, _, cx| this.refresh_sender_switch(cx)));
        self.bot_presence = Some(presence);
        self.refresh_sender_switch(cx);
    }

    fn twitch_sender(&self, cx: &Context<Self>) -> Option<SenderPreference> {
        let presence = self.bot_presence.as_ref()?.read(cx);
        if !presence.is_connected() || !self.reach.selectable().contains(&PlatformId::Twitch) {
            return None;
        }
        Some(if presence.composer_sends_as_bot() {
            SenderPreference::BotOnly
        } else {
            SenderPreference::Streamer
        })
    }

    fn refresh_sender_switch(&mut self, cx: &mut Context<Self>) {
        let switch = self.twitch_sender(cx).map(|sender| InputBarSwitch {
            options: vec![
                tr!("chat_send_as_me").into(),
                tr!("chat_send_as_bot").into(),
            ],
            selected: usize::from(sender == SenderPreference::BotOnly),
        });
        self.input.update(cx, |bar, cx| bar.set_switch(switch, cx));
        cx.notify();
    }

    fn pick_sender(&mut self, option: usize, cx: &mut Context<Self>) {
        let Some(presence) = self.bot_presence.clone() else {
            return;
        };
        presence.update(cx, |presence, cx| {
            if presence.set_composer_sends_as_bot(option == BOT_SWITCH_OPTION) {
                cx.notify();
            }
        });
    }

    fn is_sending(&self) -> bool {
        self.in_flight.is_some()
    }

    fn current_reach(&self, cx: &Context<Self>) -> PlatformReach {
        let stats = self.home_stats.read(cx);
        let lifecycle = self.lifecycle.as_ref().map(|lifecycle| lifecycle.read(cx));
        let enabled: Vec<PlatformId> = PlatformId::ALL
            .into_iter()
            .filter(|platform| platform_switched_on(lifecycle, *platform))
            .collect();
        let connected = enabled
            .iter()
            .copied()
            .filter(|platform| {
                platform_is_running(lifecycle, *platform)
                    && stats.is_connected(&platform.integration_id())
            })
            .collect();
        PlatformReach { enabled, connected }
    }

    fn refresh_reach(&mut self, cx: &mut Context<Self>) {
        let reach = self.current_reach(cx);
        if reach != self.reach {
            self.reach = reach;
            self.apply_reach(cx);
        }
    }

    fn apply_reach(&mut self, cx: &mut Context<Self>) {
        let selectable: Vec<SharedString> = self
            .reach
            .selectable()
            .into_iter()
            .map(send_target_id)
            .collect();
        self.input
            .update(cx, |bar, cx| bar.set_available_targets(&selectable, cx));
        self.refresh_targets(cx);
        self.refresh_sender_switch(cx);
        cx.notify();
    }

    fn refresh_targets(&mut self, cx: &mut Context<Self>) {
        let effective = send_target_platforms(&self.input.read(cx).effective_targets());
        let limit = self.reach.char_limit(&effective);
        let placeholder = match (self.reach.selectable().is_empty(), effective.as_slice()) {
            (true, _) => tr!("chat_send_placeholder_offline"),
            (false, [only]) => tr!(
                "chat_send_placeholder_to",
                platform = platform_display_name(*only)
            ),
            (false, _) => tr!("chat_send_placeholder_connected"),
        };
        self.input.update(cx, |bar, cx| {
            bar.set_max_chars(limit, cx);
            bar.set_placeholder(placeholder, cx);
        });
    }

    fn on_input_event(
        &mut self,
        _input: Entity<InputBar>,
        event: &InputBarEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputBarEvent::Send { text, targets } => {
                self.send(text, &send_target_platforms(targets), cx)
            }
            InputBarEvent::TargetsChanged => {
                self.refresh_targets(cx);
                cx.notify();
            }
            InputBarEvent::SwitchChanged(option) => self.pick_sender(*option, cx),
            InputBarEvent::EmojiToggled => {}
        }
    }

    fn send(&mut self, text: &str, targets: &[PlatformId], cx: &mut Context<Self>) {
        if self.is_sending() {
            return;
        }
        match plan_send(text, targets, &self.reach) {
            Ok(plan) => self.dispatch(plan, cx),
            Err(refusal) => {
                if let Some(message) = refusal_message(&refusal) {
                    cx.push_toast(ToastKind::Error, message);
                }
            }
        }
        cx.notify();
    }

    fn dispatch(&mut self, plan: SendPlan, cx: &mut Context<Self>) {
        let Some(bus) = self.bus.clone() else {
            cx.push_toast(ToastKind::Error, tr!("chat_send_unavailable"));
            return;
        };
        let requests = plan.request_events(self.twitch_sender(cx));
        let request_ids: Vec<EventId> = requests.iter().map(|event| event.id).collect();
        let pending = SendReport::unanswered(plan.message.clone(), &plan.recipients);
        let fallback = pending.clone();
        self.in_flight = Some(plan.message);

        let reply = forge_ui_base::on_runtime(&self.rt_handle, async move {
            let subscription = bus.subscribe();
            for request in requests {
                bus.publish(request);
            }

            collect_delivery(
                subscription,
                request_ids,
                pending,
                CHAT_SEND_RESPONSE_TIMEOUT,
            )
            .await
        });
        cx.spawn(async move |this, cx| {
            let report = reply.await.unwrap_or(fallback);
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| this.apply_report(report, cx));
        })
        .detach();
    }

    fn apply_report(&mut self, report: SendReport, cx: &mut Context<Self>) {
        self.in_flight = None;
        if report.any_delivered() {
            let unchanged = self.input.read(cx).content(cx).trim() == report.message;
            if unchanged {
                self.input.update(cx, |bar, cx| bar.clear(cx));
            }
        }
        for (platform, result) in report.problems() {
            let name = platform_display_name(*platform);
            let message = match result {
                DeliveryResult::Failed(error) => {
                    tr!("chat_send_failed", platform = name, error = error.clone())
                }
                DeliveryResult::NoResponse => tr!("chat_send_no_response", platform = name),
                DeliveryResult::Delivered => continue,
            };
            cx.push_toast(ToastKind::Error, message);
        }
        cx.notify();
    }
}

fn refusal_message(refusal: &SendRefusal) -> Option<String> {
    match refusal {
        SendRefusal::Blank => None,
        SendRefusal::NoPlatformEnabled => Some(tr!("chat_send_no_platform_enabled")),
        SendRefusal::NoPlatformConnected => Some(tr!("chat_send_no_platform_connected")),
        SendRefusal::TooLong { count, limit } => {
            Some(tr!("chat_send_too_long", count = *count, limit = *limit))
        }
    }
}

impl Render for ChatComposer {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.input.clone()
    }
}
