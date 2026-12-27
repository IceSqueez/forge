use std::time::Duration;

use forge_events::{
    ChatSendFailed, ChatSendRequest, ChatSent, Delivery, Event, EventSource, EventSubscription,
    FailedDelivery, SendOrigin, TypedEvent,
};
use forge_host::chat_limits;
use forge_platform_core::SenderPreference;
use forge_types::{EventId, PlatformId};

pub(crate) const CHAT_SEND_RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);

const fn max_message_chars(platform: PlatformId) -> usize {
    chat_limits(platform).max_message_chars
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlatformSender {
    pub(crate) platform: PlatformId,
    pub(crate) preference: SenderPreference,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PlatformReach {
    pub(crate) enabled: Vec<PlatformId>,
    pub(crate) connected: Vec<PlatformId>,
}

impl PlatformReach {
    pub(crate) fn selectable(&self) -> Vec<PlatformId> {
        self.enabled
            .iter()
            .copied()
            .filter(|platform| self.connected.contains(platform))
            .collect()
    }

    fn route(&self, effective: &[PlatformId]) -> SendRoute {
        let selectable = self.selectable();
        let chosen: Vec<PlatformId> = effective
            .iter()
            .copied()
            .filter(|platform| selectable.contains(platform))
            .collect();
        let covers_selectable = selectable.iter().all(|platform| chosen.contains(platform));
        match chosen.as_slice() {
            [] => SendRoute::Broadcast,
            [_] => SendRoute::Targeted(chosen),
            _ if covers_selectable => SendRoute::Broadcast,
            _ => SendRoute::Targeted(chosen),
        }
    }

    fn recipients(&self, route: &SendRoute) -> Vec<PlatformId> {
        match route {
            SendRoute::Broadcast => self.selectable(),
            SendRoute::Targeted(platforms) => platforms.clone(),
        }
    }

    pub(crate) fn char_limit(&self, effective: &[PlatformId]) -> Option<usize> {
        self.recipients(&self.route(effective))
            .into_iter()
            .map(max_message_chars)
            .min()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SendRoute {
    Broadcast,
    Targeted(Vec<PlatformId>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SendPlan {
    pub(crate) message: String,
    route: SendRoute,
    pub(crate) recipients: Vec<PlatformId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SendRefusal {
    Blank,
    NoPlatformEnabled,
    NoPlatformConnected,
    TooLong { count: usize, limit: usize },
}

pub(crate) fn plan_send(
    text: &str,
    effective: &[PlatformId],
    reach: &PlatformReach,
) -> Result<SendPlan, SendRefusal> {
    let message = text.trim();
    if message.is_empty() {
        return Err(SendRefusal::Blank);
    }
    if reach.enabled.is_empty() {
        return Err(SendRefusal::NoPlatformEnabled);
    }
    if reach.selectable().is_empty() {
        return Err(SendRefusal::NoPlatformConnected);
    }
    let route = reach.route(effective);
    let recipients = reach.recipients(&route);
    let count = message.chars().count();
    if let Some(limit) = recipients.iter().copied().map(max_message_chars).min()
        && count > limit
    {
        return Err(SendRefusal::TooLong { count, limit });
    }
    Ok(SendPlan {
        message: message.to_owned(),
        route,
        recipients,
    })
}

impl SendPlan {
    pub(crate) fn request_events(&self, sender: Option<PlatformSender>) -> Vec<Event> {
        let targets: Vec<Option<&'static str>> = match &self.route {
            SendRoute::Broadcast => vec![None],
            SendRoute::Targeted(platforms) => platforms
                .iter()
                .map(|platform| Some(platform.as_str()))
                .collect(),
        };
        targets
            .into_iter()
            .map(|target| {
                ChatSendRequest {
                    message: self.message.clone(),
                    target: target.map(str::to_owned),
                    sender: sender
                        .filter(|sender| {
                            target.is_none_or(|target| target == sender.platform.as_str())
                        })
                        .map(|sender| sender.preference.as_str().to_owned()),
                    origin: SendOrigin::Operator,
                    ..ChatSendRequest::default()
                }
                .into_event(EventSource::Core, None)
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeliveryResult {
    Delivered,
    NotDelivered(String),
    Unconfirmed,
    NoResponse,
}

impl DeliveryResult {
    fn of_failure(failed: ChatSendFailed) -> Self {
        match failed.delivery {
            FailedDelivery::NotDelivered => Self::NotDelivered(failed.error),
            FailedDelivery::Unconfirmed => Self::Unconfirmed,
        }
    }
}

fn delivery_response(event: &Event, requests: &[EventId]) -> Option<(PlatformId, DeliveryResult)> {
    let caused_by = event.caused_by?;
    if !requests.contains(&caused_by) {
        return None;
    }
    if let Some(sent) = ChatSent::from_event(event) {
        return Some((
            PlatformId::from_canonical(&sent.channel)?,
            DeliveryResult::Delivered,
        ));
    }
    let failed = ChatSendFailed::from_event(event)?;
    Some((
        PlatformId::from_canonical(&failed.channel)?,
        DeliveryResult::of_failure(failed),
    ))
}

#[derive(Debug, Clone)]
pub(crate) struct SendReport {
    pub(crate) message: String,
    pub(crate) results: Vec<(PlatformId, DeliveryResult)>,
}

impl SendReport {
    pub(crate) fn unanswered(message: String, recipients: &[PlatformId]) -> Self {
        Self {
            message,
            results: recipients
                .iter()
                .map(|platform| (*platform, DeliveryResult::NoResponse))
                .collect(),
        }
    }

    fn record(&mut self, platform: PlatformId, result: DeliveryResult) -> bool {
        match self.results.iter_mut().find(|(recipient, current)| {
            *recipient == platform && *current == DeliveryResult::NoResponse
        }) {
            Some(slot) => {
                slot.1 = result;
                true
            }
            None => false,
        }
    }

    fn is_settled(&self) -> bool {
        self.results
            .iter()
            .all(|(_, result)| *result != DeliveryResult::NoResponse)
    }

    pub(crate) fn any_delivered(&self) -> bool {
        self.results
            .iter()
            .any(|(_, result)| *result == DeliveryResult::Delivered)
    }

    pub(crate) fn problems(&self) -> impl Iterator<Item = &(PlatformId, DeliveryResult)> {
        self.results
            .iter()
            .filter(|(_, result)| *result != DeliveryResult::Delivered)
    }
}

pub(crate) async fn collect_delivery(
    mut subscription: EventSubscription,
    requests: Vec<EventId>,
    mut report: SendReport,
    timeout: Duration,
) -> SendReport {
    let deadline = tokio::time::Instant::now() + timeout;
    while !report.is_settled() {
        let delivery = match tokio::time::timeout_at(deadline, subscription.next()).await {
            Ok(delivery) => delivery,
            Err(_) => break,
        };
        match delivery {
            Delivery::Event(event) => {
                if let Some((platform, result)) = delivery_response(&event, &requests) {
                    report.record(platform, result);
                }
            }
            Delivery::Skipped(_) => {}
            Delivery::Closed => break,
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_events::{Event, EventSource};
    use forge_types::EventId;
    use forge_types::PlatformId;
    use rstest::rstest;

    use super::{
        DeliveryResult, PlatformReach, PlatformSender, SendPlan, SendRefusal, SendReport,
        SendRoute, collect_delivery, delivery_response, max_message_chars, plan_send,
    };
    use forge_events::{ChatSendFailed, ChatSendRequest, ChatSent, TypedEvent};
    use forge_platform_core::SenderPreference;

    const T: PlatformId = PlatformId::Twitch;
    const Y: PlatformId = PlatformId::YouTube;
    const K: PlatformId = PlatformId::Kick;
    const LONG_WAIT: Duration = Duration::from_secs(3600);

    fn reach(enabled: &[PlatformId], connected: &[PlatformId]) -> PlatformReach {
        PlatformReach {
            enabled: enabled.to_vec(),
            connected: connected.to_vec(),
        }
    }

    fn answer(kind: &str, payload: serde_json::Value, request: EventId) -> Event {
        Event::child_of(EventSource::Twitch, kind, payload, request)
    }

    #[test]
    fn route_broadcasts_only_when_nothing_or_everything_reachable_is_chosen() {
        let all = reach(&[T, Y, K], &[T, Y, K]);
        let youtube_down = reach(&[T, Y, K], &[T, K]);
        for (reach, effective, expected) in [
            (&all, vec![], SendRoute::Broadcast),
            (&all, vec![T], SendRoute::Targeted(vec![T])),
            (&all, vec![T, Y, K], SendRoute::Broadcast),
            (&all, vec![T, K], SendRoute::Targeted(vec![T, K])),
            (&youtube_down, vec![T, Y], SendRoute::Targeted(vec![T])),
            (&youtube_down, vec![T, Y, K], SendRoute::Broadcast),
            (&youtube_down, vec![T, K], SendRoute::Broadcast),
        ] {
            assert_eq!(
                reach.route(&effective),
                expected,
                "route for {effective:?} under {reach:?}"
            );
        }
    }

    #[test]
    fn broadcast_recipients_exclude_enabled_platforms_that_are_not_connected() {
        let reach = reach(&[T, Y, K], &[T, K]);

        assert_eq!(reach.recipients(&SendRoute::Broadcast), vec![T, K]);
        assert_eq!(reach.recipients(&SendRoute::Targeted(vec![T])), vec![T]);
    }

    #[test]
    fn plan_send_routes_around_disconnected_platforms() {
        for (label, input, expected) in [
            (
                "plan_send_broadcast_skips_a_failed_platform",
                &[][..],
                SendRoute::Broadcast,
            ),
            (
                "plan_send_filters_a_targeted_disconnected_platform_out_of_the_recipients",
                &[T, Y][..],
                SendRoute::Targeted(vec![T]),
            ),
        ] {
            let plan = plan_send("hi", input, &reach(&[T, Y], &[T])).unwrap();

            assert_eq!(plan.route, expected, "{label}");
            assert_eq!(plan.recipients, vec![T], "{label}");
        }
    }

    #[test]
    fn plan_send_refuses_when_no_recipient_is_connected() {
        for (label, target, disconnected, refusal) in [
            (
                "plan_send_refuses_a_target_that_is_only_a_disconnected_platform",
                Y,
                &[T, Y][..],
                SendRefusal::NoPlatformConnected,
            ),
            (
                "plan_send_reports_no_platform_enabled_ahead_of_no_platform_connected",
                T,
                &[][..],
                SendRefusal::NoPlatformEnabled,
            ),
            (
                "plan_send_refuses_when_every_enabled_platform_is_disconnected",
                T,
                &[T, K][..],
                SendRefusal::NoPlatformConnected,
            ),
        ] {
            assert_eq!(
                plan_send("hi", &[target], &reach(disconnected, &[])),
                Err(refusal),
                "{label}"
            );
        }
    }

    #[test]
    fn plan_send_refuses_blank_text_before_checking_platforms() {
        for text in ["", "   ", "\t\r\n "] {
            assert_eq!(
                plan_send(text, &[T], &reach(&[], &[])),
                Err(SendRefusal::Blank),
                "text {text:?}"
            );
        }
    }

    #[test]
    fn plan_send_accepts_text_at_the_limit_and_refuses_one_char_over() {
        let limit = max_message_chars(T);
        let twitch_only = reach(&[T], &[T]);
        for (text, expected) in [
            ("a".repeat(limit), Ok(limit)),
            ("ж".repeat(limit), Ok(limit)),
            (format!("  {}\n", "a".repeat(limit)), Ok(limit)),
            (
                "a".repeat(limit + 1),
                Err(SendRefusal::TooLong {
                    count: limit + 1,
                    limit,
                }),
            ),
        ] {
            let outcome =
                plan_send(&text, &[T], &twitch_only).map(|plan| plan.message.chars().count());
            assert_eq!(outcome, expected, "text of {} chars", text.chars().count());
        }
    }

    #[test]
    fn plan_send_limit_is_the_tightest_among_the_connected_recipients() {
        let youtube = max_message_chars(Y);
        let text = "a".repeat(youtube + 1);

        assert_eq!(
            plan_send(&text, &[], &reach(&[T, Y], &[T, Y])),
            Err(SendRefusal::TooLong {
                count: youtube + 1,
                limit: youtube,
            })
        );
        assert!(plan_send(&text, &[T], &reach(&[T, Y, K], &[T, Y, K])).is_ok());
    }

    #[test]
    fn a_disconnected_platform_does_not_clamp_the_broadcast_limit() {
        let text = "a".repeat(max_message_chars(Y) + 1);
        let youtube_down = reach(&[T, Y], &[T]);

        assert!(plan_send(&text, &[], &youtube_down).is_ok());
        assert_eq!(youtube_down.char_limit(&[]), Some(max_message_chars(T)));
    }

    #[test]
    fn plan_send_carries_the_trimmed_message_and_its_route() {
        let plan = plan_send("  hello there \n", &[K], &reach(&[T, K], &[T, K])).unwrap();

        assert_eq!(
            plan,
            SendPlan {
                message: "hello there".to_owned(),
                route: SendRoute::Targeted(vec![K]),
                recipients: vec![K],
            }
        );
    }

    #[test]
    fn broadcast_plan_publishes_one_untargeted_operator_request() {
        let plan = SendPlan {
            message: "hi all".to_owned(),
            route: SendRoute::Broadcast,
            recipients: vec![T, K],
        };

        let events = plan.request_events(None);

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].source, EventSource::Core);
        assert_eq!(events[0].kind, ChatSendRequest::KIND);
        assert_eq!(
            events[0].payload,
            serde_json::json!({ "message": "hi all", "origin": "operator" })
        );
    }

    #[test]
    fn targeted_plan_publishes_one_operator_request_per_platform_by_wire_id() {
        let plan = SendPlan {
            message: "hi".to_owned(),
            route: SendRoute::Targeted(vec![Y, K]),
            recipients: vec![Y, K],
        };

        let events = plan.request_events(None);

        let shapes: Vec<_> = events
            .iter()
            .map(|event| (event.source, event.kind.as_str(), event.payload.clone()))
            .collect();
        assert_eq!(
            shapes,
            vec![
                (
                    EventSource::Core,
                    ChatSendRequest::KIND,
                    serde_json::json!({ "target": "youtube", "message": "hi", "origin": "operator" })
                ),
                (
                    EventSource::Core,
                    ChatSendRequest::KIND,
                    serde_json::json!({ "target": "kick", "message": "hi", "origin": "operator" })
                ),
            ]
        );
        assert_ne!(events[0].id, events[1].id);
    }

    #[test]
    fn delivery_response_maps_only_answers_to_our_requests_from_chat_platforms() {
        let ours = EventId::new();
        let foreign = EventId::new();
        let requests = [ours];
        let cases = [
            (
                Event::new(
                    EventSource::Twitch,
                    ChatSent::KIND,
                    serde_json::json!({ "channel": "twitch", "message": "hi" }),
                ),
                None,
            ),
            (
                answer(
                    ChatSent::KIND,
                    serde_json::json!({ "channel": "twitch", "message": "hi" }),
                    foreign,
                ),
                None,
            ),
            (
                answer(
                    ChatSent::KIND,
                    serde_json::json!({ "channel": "twitch", "message": "hi" }),
                    ours,
                ),
                Some((T, DeliveryResult::Delivered)),
            ),
            (
                answer(
                    ChatSendFailed::KIND,
                    serde_json::json!({ "channel": "kick", "error": "slow mode", "delivery": "not_delivered" }),
                    ours,
                ),
                Some((K, DeliveryResult::NotDelivered("slow mode".to_owned()))),
            ),
            (
                answer(
                    ChatSendFailed::KIND,
                    serde_json::json!({ "channel": "youtube" }),
                    ours,
                ),
                None,
            ),
            (
                answer(
                    ChatSent::KIND,
                    serde_json::json!({ "channel": "obs", "message": "hi" }),
                    ours,
                ),
                None,
            ),
            (
                answer(
                    ChatSent::KIND,
                    serde_json::json!({ "channel": "myspace", "message": "hi" }),
                    ours,
                ),
                None,
            ),
            (answer(ChatSent::KIND, serde_json::json!({}), ours), None),
            (
                answer(
                    "chat.whisper.sent",
                    serde_json::json!({ "channel": "twitch", "message": "hi" }),
                    ours,
                ),
                None,
            ),
        ];

        for (event, expected) in cases {
            assert_eq!(
                delivery_response(&event, &requests),
                expected,
                "{} {}",
                event.kind,
                event.payload
            );
        }
    }

    #[test]
    fn a_failure_takes_its_delivery_class_from_the_delivery_field_not_the_cause_text() {
        let request = EventId::new();
        for (error, delivery, expected) in [
            (
                "timed out waiting for confirmation",
                "not_delivered",
                DeliveryResult::NotDelivered("timed out waiting for confirmation".to_owned()),
            ),
            (
                "banned from chat",
                "unconfirmed",
                DeliveryResult::Unconfirmed,
            ),
        ] {
            let event = answer(
                ChatSendFailed::KIND,
                serde_json::json!({ "channel": "kick", "error": error, "delivery": delivery }),
                request,
            );

            assert_eq!(
                delivery_response(&event, &[request]),
                Some((K, expected)),
                "{error:?} marked {delivery}"
            );
        }
    }

    #[test]
    fn record_keeps_the_first_answer_per_recipient() {
        let mut report = SendReport::unanswered("hi".to_owned(), &[T]);

        let first = report.record(T, DeliveryResult::NotDelivered("boom".to_owned()));
        let second = report.record(T, DeliveryResult::Delivered);

        assert_eq!((first, second), (true, false));
        assert_eq!(
            report.results,
            vec![(T, DeliveryResult::NotDelivered("boom".to_owned()))]
        );
    }

    #[test]
    fn record_ignores_platforms_that_were_not_recipients() {
        let mut report = SendReport::unanswered("hi".to_owned(), &[T]);

        assert!(!report.record(K, DeliveryResult::Delivered));
        assert_eq!(report.results, vec![(T, DeliveryResult::NoResponse)]);
    }

    #[test]
    fn a_report_settles_only_once_every_recipient_answered() {
        let mut report = SendReport::unanswered("hi".to_owned(), &[T, K]);
        let mut settled = vec![report.is_settled()];

        report.record(T, DeliveryResult::Delivered);
        settled.push(report.is_settled());
        report.record(K, DeliveryResult::NotDelivered("x".to_owned()));
        settled.push(report.is_settled());

        assert_eq!(settled, vec![false, false, true]);
    }

    #[test]
    fn problems_list_every_recipient_that_did_not_deliver() {
        let mut report = SendReport::unanswered("hi".to_owned(), &[T, Y, K]);
        report.record(T, DeliveryResult::Delivered);
        report.record(K, DeliveryResult::NotDelivered("banned".to_owned()));

        let problems: Vec<_> = report.problems().cloned().collect();

        assert!(report.any_delivered());
        assert_eq!(
            problems,
            vec![
                (Y, DeliveryResult::NoResponse),
                (K, DeliveryResult::NotDelivered("banned".to_owned())),
            ]
        );
    }

    #[test]
    fn any_delivered_is_false_when_nothing_landed() {
        let mut report = SendReport::unanswered("hi".to_owned(), &[T, K]);
        report.record(T, DeliveryResult::NotDelivered("x".to_owned()));

        assert!(!report.any_delivered());
    }

    fn bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn collect_delivery_returns_as_soon_as_every_recipient_answered() {
        let bus = bus();
        let request = EventId::new();
        let subscription = bus.subscribe();
        bus.publish(answer(
            ChatSent::KIND,
            serde_json::json!({ "channel": "twitch", "message": "hi" }),
            request,
        ));
        bus.publish(answer(
            ChatSendFailed::KIND,
            serde_json::json!({ "channel": "kick", "error": "x" }),
            request,
        ));
        let started = tokio::time::Instant::now();

        let report = collect_delivery(
            subscription,
            vec![request],
            SendReport::unanswered("hi".to_owned(), &[T, K]),
            LONG_WAIT,
        )
        .await;

        assert!(report.is_settled());
        assert!(started.elapsed() < LONG_WAIT);
    }

    #[tokio::test(start_paused = true)]
    async fn collect_delivery_marks_silent_recipients_as_no_response_at_the_deadline() {
        let bus = bus();
        let request = EventId::new();
        let subscription = bus.subscribe();
        bus.publish(answer(
            ChatSent::KIND,
            serde_json::json!({ "channel": "twitch", "message": "hi" }),
            request,
        ));
        bus.publish(answer(
            ChatSent::KIND,
            serde_json::json!({ "channel": "kick", "message": "hi" }),
            EventId::new(),
        ));

        let report = collect_delivery(
            subscription,
            vec![request],
            SendReport::unanswered("hi".to_owned(), &[T, K]),
            Duration::from_millis(50),
        )
        .await;

        assert_eq!(
            report.results,
            vec![
                (T, DeliveryResult::Delivered),
                (K, DeliveryResult::NoResponse)
            ]
        );
    }

    fn plan(route: SendRoute) -> SendPlan {
        let recipients = match &route {
            SendRoute::Broadcast => vec![T, Y, K],
            SendRoute::Targeted(platforms) => platforms.clone(),
        };
        SendPlan {
            message: "hi".to_owned(),
            route,
            recipients,
        }
    }

    fn senders(requests: &[Event]) -> Vec<(Option<String>, Option<String>)> {
        requests
            .iter()
            .filter_map(ChatSendRequest::from_event)
            .map(|request| (request.target, request.sender))
            .collect()
    }

    fn sender(platform: PlatformId) -> Option<PlatformSender> {
        Some(PlatformSender {
            platform,
            preference: SenderPreference::BotOnly,
        })
    }

    #[rstest]
    #[case::broadcast(SendRoute::Broadcast, T, vec![(None, Some("bot"))])]
    #[case::matching_target_among_others(
        SendRoute::Targeted(vec![Y, T, K]),
        T,
        vec![(Some("youtube"), None), (Some("twitch"), Some("bot")), (Some("kick"), None)]
    )]
    #[case::non_twitch_sender_platform(
        SendRoute::Targeted(vec![T, K]),
        K,
        vec![(Some("twitch"), None), (Some("kick"), Some("bot"))]
    )]
    #[case::no_matching_target(
        SendRoute::Targeted(vec![Y, K]),
        T,
        vec![(Some("youtube"), None), (Some("kick"), None)]
    )]
    fn sender_is_set_only_on_requests_reaching_its_platform(
        #[case] route: SendRoute,
        #[case] platform: PlatformId,
        #[case] expected: Vec<(Option<&str>, Option<&str>)>,
    ) {
        let requests = plan(route).request_events(sender(platform));

        let expected: Vec<_> = expected
            .into_iter()
            .map(|(target, sender)| (target.map(str::to_owned), sender.map(str::to_owned)))
            .collect();
        assert_eq!(senders(&requests), expected);
    }
}
