use forge_integration_presence::{send_target, send_target_id, send_target_platforms};
use std::sync::Arc;

use forge_bus::EventBus;
use forge_components::{ForgePalette, ToastKind, tr};
use forge_platform_core::SenderPreference;
use forge_types::{EventId, PlatformId};
use gpui::{
    App, AppContext, Context, Entity, IntoElement, Render, SharedString, Subscription, Window,
};

use super::bot_sender_choice::BotSenderChoice;
use super::platform_gate::{platform_is_running, platform_switched_on};
use super::send_plan::{
    CHAT_SEND_RESPONSE_TIMEOUT, DeliveryResult, PlatformReach, PlatformSender, SendPlan,
    SendRefusal, SendReport, collect_delivery, plan_send,
};
use crate::chat_input_bar::{InputBar, InputBarEvent, InputBarSwitch};
use crate::home_stats::HomeStats;
use forge_components::PushToast;
use forge_integration_presence::IntegrationLifecycle;
use forge_ui_base::platform_display_name;

const BOT_SWITCH_OPTION: usize = 1;

pub(crate) struct ChatComposer {
    input: Entity<InputBar>,
    rt_handle: tokio::runtime::Handle,
    bus: Option<Arc<EventBus>>,
    home_stats: Entity<HomeStats>,
    lifecycle: Option<Entity<IntegrationLifecycle>>,
    bot_sender: Option<Entity<BotSenderChoice>>,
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
            bot_sender: None,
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

    pub(crate) fn set_bot_sender(
        &mut self,
        choice: Entity<BotSenderChoice>,
        cx: &mut Context<Self>,
    ) {
        self._subscriptions
            .push(cx.observe(&choice, |this, _, cx| this.refresh_sender_switch(cx)));
        self.bot_sender = Some(choice);
        self.refresh_sender_switch(cx);
    }

    fn chosen_sender(&self, cx: &App) -> Option<PlatformSender> {
        let sender = self.bot_sender.as_ref()?.read(cx).current()?;
        self.reach
            .selectable()
            .contains(&sender.platform)
            .then_some(sender)
    }

    fn refresh_sender_switch(&mut self, cx: &mut Context<Self>) {
        let switch = self.chosen_sender(cx).map(|sender| InputBarSwitch {
            options: vec![
                tr!("chat_send_as_me").into(),
                tr!("chat_send_as_bot").into(),
            ],
            selected: usize::from(sender.preference == SenderPreference::BotOnly),
        });
        self.input.update(cx, |bar, cx| bar.set_switch(switch, cx));
        cx.notify();
    }

    fn pick_sender(&mut self, option: usize, cx: &mut Context<Self>) {
        if let Some(choice) = self.bot_sender.clone() {
            choice.update(cx, |choice, cx| {
                choice.choose(option == BOT_SWITCH_OPTION, cx)
            });
        }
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
        let requests = plan.request_events(self.chosen_sender(cx));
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
            if let Some((kind, message)) = delivery_notice(*platform, result) {
                cx.push_toast(kind, message);
            }
        }
        cx.notify();
    }
}

fn delivery_notice(platform: PlatformId, result: &DeliveryResult) -> Option<(ToastKind, String)> {
    let name = platform_display_name(platform);
    match result {
        DeliveryResult::Delivered => None,
        DeliveryResult::NotDelivered(error) => Some((
            ToastKind::Error,
            tr!(
                "chat_send_not_delivered",
                platform = name,
                error = error.clone()
            ),
        )),
        DeliveryResult::Unconfirmed | DeliveryResult::NoResponse => Some((
            ToastKind::Warn,
            tr!("chat_send_unconfirmed", platform = name),
        )),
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_components::{FORGE_DEFAULT, ToastKind, tr};
    use forge_events::{Event, EventSource};
    use forge_types::{IntegrationId, PlatformId};
    use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};

    use super::super::send_plan::PlatformReach;
    use super::{BotSenderChoice, ChatComposer};
    use crate::chat::send_plan::{DeliveryResult, SendReport};
    use crate::chat_input_bar::InputBarEvent;
    use crate::home_stats::HomeStats;
    use crate::test_support::{ClickArea, click_until, install_presentation, pump, runtime};
    use forge_components::Toasts;
    use forge_events::SenderRole;
    use forge_events::{ChatSendFailed, ChatSendRequest, ChatSent, FailedDelivery, TypedEvent};
    use forge_integration_lifecycle::{LifecycleState, LifecycleStates};
    use forge_integration_presence::IntegrationLifecycle;
    use forge_platform_core::test_support::{
        ScriptedAccountRoles, connected_as, role_status, scripted_role,
    };
    use forge_platform_core::{
        AccountRoleId, AccountRoleState, AccountRolesSnapshot, SENDER_FIELD, SenderPreference,
    };
    use forge_ui_base::platform_display_name;

    fn mount<'a>(
        cx: &'a mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        connected: &[IntegrationId],
    ) -> (Entity<ChatComposer>, &'a mut VisualTestContext) {
        install_presentation(cx);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let connections: Vec<(IntegrationId, bool)> = [
            PlatformId::Twitch.integration_id(),
            PlatformId::YouTube.integration_id(),
            PlatformId::Kick.integration_id(),
        ]
        .into_iter()
        .map(|integration| {
            let online = connected.contains(&integration);
            (integration, online)
        })
        .collect();
        let home_stats = cx.new(|_| {
            let mut stats = HomeStats::default();
            stats.set_connections(&connections);
            stats
        });
        let handle = rt.handle().clone();
        cx.add_window_view(|_window, cx| ChatComposer::new(home_stats, handle, FORGE_DEFAULT, cx))
    }

    fn type_text(composer: &Entity<ChatComposer>, vcx: &mut VisualTestContext, text: &str) {
        vcx.update(|window, cx| {
            let field = composer.read(cx).input.read(cx).field();
            field.update(cx, |field, cx| field.focus(window, cx));
        });
        vcx.simulate_input(text);
        vcx.run_until_parked();
    }

    fn field(composer: &Entity<ChatComposer>, vcx: &mut VisualTestContext) -> String {
        vcx.update(|_window, cx| composer.read(cx).input.read(cx).content(cx))
    }

    fn error_toasts(vcx: &mut VisualTestContext) -> Vec<String> {
        vcx.update(|_window, cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == ToastKind::Error)
                .map(|toast| toast.message.to_string())
                .collect()
        })
    }

    fn send(composer: &Entity<ChatComposer>, vcx: &mut VisualTestContext, text: &str) {
        vcx.update(|_window, cx| {
            composer.update(cx, |composer, cx| {
                composer.send(text, &[PlatformId::Twitch], cx);
            });
        });
        vcx.run_until_parked();
    }

    fn connected_bus(
        composer: &Entity<ChatComposer>,
        vcx: &mut VisualTestContext,
    ) -> Arc<EventBus> {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let handed = Arc::clone(&bus);
        vcx.update(|_window, cx| composer.update(cx, |composer, cx| composer.set_bus(handed, cx)));
        bus
    }

    #[gpui::test]
    fn sending_without_a_bus_toasts_unavailable_and_stays_idle(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);

        send(&composer, vcx, "hello");

        assert_eq!(error_toasts(vcx), vec![tr!("chat_send_unavailable")]);
        assert!(!vcx.update(|_window, cx| composer.read(cx).is_sending()));
    }

    #[gpui::test]
    fn refused_sends_toast_the_reason_except_for_blank_text(cx: &mut TestAppContext) {
        for (connected, text, expected) in [
            (
                vec![],
                "hello",
                vec![tr!("chat_send_no_platform_connected")],
            ),
            (vec![PlatformId::Twitch.integration_id()], "   ", vec![]),
        ] {
            let rt = runtime();
            let (composer, vcx) = mount(cx, &rt, &connected);

            send(&composer, vcx, text);

            assert_eq!(
                error_toasts(vcx),
                expected,
                "text {text:?} with {connected:?}"
            );
        }
    }

    #[gpui::test]
    fn a_second_send_while_one_is_in_flight_is_ignored(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        connected_bus(&composer, vcx);

        send(&composer, vcx, "first");
        send(&composer, vcx, "second");

        let in_flight = vcx.update(|_window, cx| composer.read(cx).in_flight.clone());
        assert_eq!(in_flight.as_deref(), Some("first"));
    }

    fn notices(vcx: &mut VisualTestContext) -> Vec<(ToastKind, String)> {
        vcx.update(|_window, cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| (toast.kind, toast.message.to_string()))
                .collect()
        })
    }

    fn apply(composer: &Entity<ChatComposer>, vcx: &mut VisualTestContext, report: SendReport) {
        vcx.update(|_window, cx| {
            composer.update(cx, |composer, cx| composer.apply_report(report, cx));
        });
    }

    fn report(results: Vec<(PlatformId, DeliveryResult)>) -> SendReport {
        SendReport {
            message: "hello".to_owned(),
            results,
        }
    }

    fn not_delivered(reason: &str) -> DeliveryResult {
        DeliveryResult::NotDelivered(reason.to_owned())
    }

    #[gpui::test]
    fn the_field_clears_only_when_some_platform_confirmed_delivery(cx: &mut TestAppContext) {
        use DeliveryResult::{Delivered, NoResponse, Unconfirmed};
        const T: PlatformId = PlatformId::Twitch;
        const K: PlatformId = PlatformId::Kick;
        for (results, cleared) in [
            (vec![(T, Delivered)], true),
            (vec![(T, not_delivered("banned"))], false),
            (vec![(T, Unconfirmed)], false),
            (vec![(T, NoResponse)], false),
            (vec![(T, Delivered), (K, not_delivered("banned"))], true),
            (vec![(T, Unconfirmed), (K, Delivered)], true),
            (vec![(T, Unconfirmed), (K, not_delivered("banned"))], false),
            (vec![(T, NoResponse), (K, Unconfirmed)], false),
        ] {
            let rt = runtime();
            let (composer, vcx) = mount(cx, &rt, &[T.integration_id(), K.integration_id()]);
            type_text(&composer, vcx, "hello");

            apply(&composer, vcx, report(results.clone()));

            let expected = if cleared { "" } else { "hello" };
            assert_eq!(field(&composer, vcx), expected, "{results:?}");
        }
    }

    #[gpui::test]
    fn a_delivered_report_clears_the_field_only_while_it_still_holds_the_sent_text(
        cx: &mut TestAppContext,
    ) {
        for (typed, expected) in [("hello ", ""), ("hello again", "hello again")] {
            let rt = runtime();
            let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
            type_text(&composer, vcx, typed);

            apply(
                &composer,
                vcx,
                report(vec![(PlatformId::Twitch, DeliveryResult::Delivered)]),
            );

            assert_eq!(field(&composer, vcx), expected, "typed {typed:?}");
        }
    }

    #[gpui::test]
    fn each_undelivered_platform_gets_the_notice_of_its_delivery_class(cx: &mut TestAppContext) {
        let kick = platform_display_name(PlatformId::Kick);
        let unconfirmed = (
            ToastKind::Warn,
            tr!("chat_send_unconfirmed", platform = kick),
        );
        for (result, expected) in [
            (
                not_delivered("banned"),
                (
                    ToastKind::Error,
                    tr!(
                        "chat_send_not_delivered",
                        platform = kick,
                        error = "banned".to_owned()
                    ),
                ),
            ),
            (DeliveryResult::Unconfirmed, unconfirmed.clone()),
            (DeliveryResult::NoResponse, unconfirmed.clone()),
        ] {
            let rt = runtime();
            let (composer, vcx) = mount(
                cx,
                &rt,
                &[
                    PlatformId::Twitch.integration_id(),
                    PlatformId::Kick.integration_id(),
                ],
            );

            apply(
                &composer,
                vcx,
                report(vec![
                    (PlatformId::Twitch, DeliveryResult::Delivered),
                    (PlatformId::Kick, result.clone()),
                ]),
            );

            assert_eq!(notices(vcx), vec![expected], "{result:?}");
        }
    }

    #[gpui::test]
    fn a_failure_marked_unconfirmed_warns_whatever_its_cause_text_says(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        let mut observer = bus.subscribe();
        type_text(&composer, vcx, "hello");

        send(&composer, vcx, "hello");
        pump(&rt);
        let request = observer
            .try_recv()
            .unwrap()
            .expect("a send request on the bus");
        bus.publish(
            ChatSendFailed {
                channel: "twitch".to_owned(),
                error: "rejected: banned from chat".to_owned(),
                delivery: FailedDelivery::Unconfirmed,
            }
            .into_event(EventSource::Twitch, Some(request.id)),
        );
        pump(&rt);
        vcx.run_until_parked();

        assert_eq!(
            (notices(vcx), field(&composer, vcx)),
            (
                vec![(
                    ToastKind::Warn,
                    tr!(
                        "chat_send_unconfirmed",
                        platform = platform_display_name(PlatformId::Twitch)
                    )
                )],
                "hello".to_owned()
            )
        );
    }

    #[gpui::test]
    fn a_send_the_platform_confirms_clears_the_field(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        let mut observer = bus.subscribe();
        type_text(&composer, vcx, "hello");

        send(&composer, vcx, "hello");
        pump(&rt);
        let request = observer
            .try_recv()
            .unwrap()
            .expect("a send request on the bus");
        assert_eq!(request.kind, ChatSendRequest::KIND);
        bus.publish(Event::child_of(
            EventSource::Twitch,
            ChatSent::KIND,
            serde_json::json!({ "channel": "twitch", "message": "hello" }),
            request.id,
        ));
        pump(&rt);
        vcx.run_until_parked();

        assert_eq!(field(&composer, vcx), "");
        assert!(!vcx.update(|_window, cx| composer.read(cx).is_sending()));
    }

    #[gpui::test]
    fn reach_counts_only_running_integrations_as_connected(cx: &mut TestAppContext) {
        let twitch = PlatformId::Twitch.integration_id();
        let youtube = PlatformId::YouTube.integration_id();
        let kick = PlatformId::Kick.integration_id();
        let rt = runtime();
        let (composer, vcx) = mount(
            cx,
            &rt,
            &[
                PlatformId::Twitch.integration_id(),
                PlatformId::YouTube.integration_id(),
                PlatformId::Kick.integration_id(),
            ],
        );
        let states: LifecycleStates = [
            (twitch, LifecycleState::Running),
            (
                youtube,
                LifecycleState::Failed(crate::test_support::start_failure("boom")),
            ),
            (kick, LifecycleState::Starting),
        ]
        .into_iter()
        .collect();
        let lifecycle = vcx.update(|_window, cx| cx.new(|_| IntegrationLifecycle::new(states)));

        vcx.update(|_window, cx| {
            composer.update(cx, |composer, cx| composer.set_lifecycle(lifecycle, cx));
        });

        let reach = vcx
            .update(|_window, cx| composer.update(cx, |composer, cx| composer.current_reach(cx)));
        assert_eq!(
            reach,
            PlatformReach {
                enabled: vec![PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick],
                connected: vec![PlatformId::Twitch],
            }
        );
    }

    #[gpui::test]
    fn reach_has_no_connected_platform_while_every_enabled_one_is_starting_or_failed(
        cx: &mut TestAppContext,
    ) {
        let rt = runtime();
        let (composer, vcx) = mount(
            cx,
            &rt,
            &[
                PlatformId::Twitch.integration_id(),
                PlatformId::YouTube.integration_id(),
            ],
        );
        let states: LifecycleStates = [
            (
                PlatformId::Twitch.integration_id(),
                LifecycleState::Starting,
            ),
            (
                PlatformId::YouTube.integration_id(),
                LifecycleState::Failed(crate::test_support::start_failure("boom")),
            ),
        ]
        .into_iter()
        .collect();
        let lifecycle = vcx.update(|_window, cx| cx.new(|_| IntegrationLifecycle::new(states)));

        vcx.update(|_window, cx| {
            composer.update(cx, |composer, cx| composer.set_lifecycle(lifecycle, cx));
        });

        let reach = vcx
            .update(|_window, cx| composer.update(cx, |composer, cx| composer.current_reach(cx)));
        assert_eq!(reach.enabled, vec![PlatformId::Twitch, PlatformId::YouTube]);
        assert!(reach.connected.is_empty());
    }

    const BOT_ROLE: &str = "bot";

    fn bot_roles(
        sends_as: Option<SenderRole>,
        state: AccountRoleState,
    ) -> Arc<ScriptedAccountRoles> {
        ScriptedAccountRoles::declaring([scripted_role(BOT_ROLE, sends_as)])
            .starting_at(AccountRolesSnapshot {
                roles: [(AccountRoleId::new(BOT_ROLE), role_status(state))]
                    .into_iter()
                    .collect(),
                sender: None,
            })
            .shared()
    }

    fn attach_roles(
        composer: &Entity<ChatComposer>,
        vcx: &mut VisualTestContext,
        roles: &Arc<ScriptedAccountRoles>,
    ) -> Entity<BotSenderChoice> {
        vcx.update(|_window, cx| {
            let choice =
                cx.new(|cx| BotSenderChoice::new(PlatformId::Twitch, Some(roles.clone() as _), cx));
            composer.update(cx, |composer, cx| {
                composer.set_bot_sender(choice.clone(), cx)
            });
            choice
        })
    }

    fn rebuilt_composer(
        previous: &Entity<ChatComposer>,
        vcx: &mut VisualTestContext,
        rt: &tokio::runtime::Runtime,
        choice: Entity<BotSenderChoice>,
    ) -> Entity<ChatComposer> {
        let handle = rt.handle().clone();
        vcx.update(|_window, cx| {
            let home_stats = previous.read(cx).home_stats.clone();
            let composer = cx.new(|cx| ChatComposer::new(home_stats, handle, FORGE_DEFAULT, cx));
            composer.update(cx, |composer, cx| composer.set_bot_sender(choice, cx));
            composer
        })
    }

    fn attach_bot(
        composer: &Entity<ChatComposer>,
        vcx: &mut VisualTestContext,
        login: Option<&str>,
    ) -> Arc<ScriptedAccountRoles> {
        let roles = bot_roles(Some(SenderRole::Bot), bot_state(login));
        attach_roles(composer, vcx, &roles);
        roles
    }

    fn bot_state(login: Option<&str>) -> AccountRoleState {
        login.map_or(AccountRoleState::Absent, connected_as)
    }

    fn set_bot(roles: &ScriptedAccountRoles, vcx: &mut VisualTestContext, login: Option<&str>) {
        roles.set_status(BOT_ROLE, role_status(bot_state(login)));
        vcx.run_until_parked();
    }

    fn pick_switch(composer: &Entity<ChatComposer>, vcx: &mut VisualTestContext, option: usize) {
        vcx.update(|_window, cx| {
            let input = composer.read(cx).input.clone();
            input.update(cx, |_, cx| cx.emit(InputBarEvent::SwitchChanged(option)));
        });
        vcx.run_until_parked();
    }

    fn sent_sender(
        composer: &Entity<ChatComposer>,
        vcx: &mut VisualTestContext,
        rt: &tokio::runtime::Runtime,
        bus: &Arc<EventBus>,
    ) -> Option<String> {
        let mut observer = bus.subscribe();
        send(composer, vcx, "hello");
        pump(rt);
        let request = observer
            .try_recv()
            .unwrap()
            .expect("a send request on the bus");
        request
            .payload
            .get(SENDER_FIELD)
            .and_then(|sender| sender.as_str())
            .map(str::to_owned)
    }

    #[gpui::test]
    fn sends_carry_no_sender_while_no_bot_is_connected(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        attach_bot(&composer, vcx, None);

        assert_eq!(sent_sender(&composer, vcx, &rt, &bus), None);
    }

    #[gpui::test]
    fn sends_go_as_the_streamer_until_the_bot_is_picked(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        attach_bot(&composer, vcx, Some("forgebot"));

        assert_eq!(
            sent_sender(&composer, vcx, &rt, &bus).as_deref(),
            Some("streamer")
        );
    }

    #[gpui::test]
    fn picking_bot_on_the_switch_sends_as_the_bot_only(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        attach_bot(&composer, vcx, Some("forgebot"));

        pick_switch(&composer, vcx, 1);

        assert_eq!(
            sent_sender(&composer, vcx, &rt, &bus).as_deref(),
            Some("bot")
        );
    }

    #[gpui::test]
    fn a_bot_reconnect_after_a_disconnect_starts_back_at_me(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        let presence = attach_bot(&composer, vcx, Some("forgebot"));
        pick_switch(&composer, vcx, 1);

        set_bot(&presence, vcx, None);
        let while_gone = sent_sender(&composer, vcx, &rt, &bus);
        release(&composer, vcx);
        set_bot(&presence, vcx, Some("forgebot"));
        let after_return = sent_sender(&composer, vcx, &rt, &bus);

        assert_eq!(
            (while_gone, after_return.as_deref()),
            (None, Some("streamer"))
        );
    }

    fn set_connected(
        composer: &Entity<ChatComposer>,
        vcx: &mut VisualTestContext,
        connected: &[IntegrationId],
    ) {
        let connections: Vec<(IntegrationId, bool)> = [
            PlatformId::Twitch.integration_id(),
            PlatformId::YouTube.integration_id(),
            PlatformId::Kick.integration_id(),
        ]
        .into_iter()
        .map(|integration| {
            let online = connected.contains(&integration);
            (integration, online)
        })
        .collect();
        vcx.update(|_window, cx| {
            let stats = composer.read(cx).home_stats.clone();
            stats.update(cx, |stats, cx| {
                stats.set_connections(&connections);
                cx.notify();
            });
        });
        vcx.run_until_parked();
    }

    fn release(composer: &Entity<ChatComposer>, vcx: &mut VisualTestContext) {
        vcx.update(|_window, cx| composer.update(cx, |composer, _| composer.in_flight = None));
    }

    #[gpui::test]
    fn a_connected_bot_adds_no_sender_while_twitch_is_not_reachable(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::YouTube.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        attach_bot(&composer, vcx, Some("forgebot"));
        pick_switch(&composer, vcx, 1);

        assert_eq!(sent_sender(&composer, vcx, &rt, &bus), None);
    }

    #[gpui::test]
    fn the_sender_follows_twitch_dropping_out_and_coming_back(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(
            cx,
            &rt,
            &[
                PlatformId::Twitch.integration_id(),
                PlatformId::YouTube.integration_id(),
            ],
        );
        let bus = connected_bus(&composer, vcx);
        attach_bot(&composer, vcx, Some("forgebot"));
        pick_switch(&composer, vcx, 1);

        set_connected(&composer, vcx, &[PlatformId::YouTube.integration_id()]);
        let while_out = sent_sender(&composer, vcx, &rt, &bus);
        release(&composer, vcx);
        set_connected(
            &composer,
            vcx,
            &[
                PlatformId::Twitch.integration_id(),
                PlatformId::YouTube.integration_id(),
            ],
        );
        let back = sent_sender(&composer, vcx, &rt, &bus);

        assert_eq!((while_out, back.as_deref()), (None, Some("bot")));
    }

    #[gpui::test]
    fn sender_follows_bot_signing_in_after_attach(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let bus = connected_bus(&composer, vcx);
        let roles = attach_bot(&composer, vcx, None);

        set_bot(&roles, vcx, Some("forgebot"));

        assert_eq!(
            sent_sender(&composer, vcx, &rt, &bus).as_deref(),
            Some("streamer")
        );
    }

    #[gpui::test]
    fn bot_picked_in_previous_composer_is_sent_by_rebuilt_composer(cx: &mut TestAppContext) {
        let rt = runtime();
        let (first, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let roles = bot_roles(Some(SenderRole::Bot), bot_state(Some("forgebot")));
        let choice = attach_roles(&first, vcx, &roles);
        pick_switch(&first, vcx, 1);

        let rebuilt = rebuilt_composer(&first, vcx, &rt, choice);
        let bus = connected_bus(&rebuilt, vcx);

        assert_eq!(
            sent_sender(&rebuilt, vcx, &rt, &bus).as_deref(),
            Some("bot")
        );
    }

    #[gpui::test]
    fn switch_offers_bot_when_bot_signs_in_after_attach(cx: &mut TestAppContext) {
        let rt = runtime();
        let (composer, vcx) = mount(cx, &rt, &[PlatformId::Twitch.integration_id()]);
        let roles = bot_roles(Some(SenderRole::Bot), bot_state(None));
        let choice = attach_roles(&composer, vcx, &roles);
        set_bot(&roles, vcx, Some("forgebot"));
        let composer_strip = ClickArea {
            x: 0.0..1920.0,
            y: 0.0..120.0,
            step_x: 12.0,
            step_y: 10.0,
        };

        let picked = click_until(vcx, &composer_strip, |vcx| {
            vcx.update(|_window, cx| {
                choice
                    .read(cx)
                    .current()
                    .is_some_and(|sender| sender.preference == SenderPreference::BotOnly)
            })
        });

        assert!(picked, "no click on the composer picked the bot");
    }
}
