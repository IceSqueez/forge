use std::time::Duration;

use forge_events::{
    ChatSendFailed, ChatSendRequest, ChatSent, Delivery, Event, EventSource, EventSubscription,
    TypedEvent,
};
use forge_host::integration_catalog::chat_limits;
use forge_platform_core::SenderPreference;
use forge_types::{EventId, PlatformId};

pub(crate) const CHAT_SEND_RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);

const fn max_message_chars(platform: PlatformId) -> usize {
    chat_limits(platform).max_message_chars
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
    pub(crate) fn request_events(&self, twitch_sender: Option<SenderPreference>) -> Vec<Event> {
        let targets: Vec<Option<&'static str>> = match &self.route {
            SendRoute::Broadcast => vec![None],
            SendRoute::Targeted(platforms) => platforms
                .iter()
                .map(|platform| Some(platform.as_str()))
                .collect(),
        };
        let twitch = PlatformId::Twitch.as_str();
        targets
            .into_iter()
            .map(|target| {
                let reaches_twitch = target.is_none_or(|target| target == twitch);
                ChatSendRequest {
                    message: self.message.clone(),
                    target: target.map(str::to_owned),
                    sender: twitch_sender
                        .filter(|_| reaches_twitch)
                        .map(|sender| sender.as_str().to_owned()),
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
    Failed(String),
    NoResponse,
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
        DeliveryResult::Failed(failed.error),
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
