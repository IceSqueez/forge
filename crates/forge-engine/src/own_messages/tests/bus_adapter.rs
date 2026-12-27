use std::time::{Duration, Instant};

use forge_events::{
    ChatReceiveHealth, ChatReceiveHealthChanged, ChatSendAttempt, ChatSendFailed, ChatSent,
    CorrelatedChatSendAttempt, Event, EventSource, FailedDelivery, SendOrigin, SenderRole,
    TypedEvent,
};
use forge_types::{AuthorAccount, ChatPayload, ChatSegment, EventId, ModerationMarks};
use serde_json::json;

use super::super::bus_facts::OwnMessages;
use super::super::facts::LineVerdict;
use super::{LINE, PLATFORM, TICK, WARM, bot_account_echo};

struct BusRig {
    own: OwnMessages,
    base: Instant,
    request: EventId,
}

impl BusRig {
    fn warm() -> Self {
        let mut rig = Self {
            own: OwnMessages::new(bot_account_echo),
            base: Instant::now(),
            request: EventId::new(),
        };
        let healthy = ChatReceiveHealthChanged {
            health: ChatReceiveHealth::Healthy,
        }
        .into_event(source(), None);
        rig.observe(Duration::ZERO, &healthy);
        rig
    }

    fn observe(&mut self, t: Duration, event: &Event) {
        self.own.observe(event, self.base + t);
    }

    fn verdict(&mut self, t: Duration, event: &Event) -> LineVerdict {
        self.own.verdict_of(event, self.base + t)
    }

    fn announce(&mut self, t: Duration, message: &str) {
        let attempt = CorrelatedChatSendAttempt {
            attempt: ChatSendAttempt {
                channel: PLATFORM.as_str().to_owned(),
                message: message.to_owned(),
                sent_as: Some(SenderRole::Streamer),
                origin: SendOrigin::Automation,
            },
            outcomes_caused_by: Some(self.request),
        }
        .into_event(source(), Some(EventId::new()));
        self.observe(t, &attempt);
    }

    fn answer(&mut self, t: Duration, outcome: impl TypedEvent) {
        let answer = outcome.into_event(source(), Some(self.request));
        self.observe(t, &answer);
    }

    fn delivered_as(&mut self, t: Duration, message_id: &str) {
        self.answer(
            t,
            ChatSent {
                channel: PLATFORM.as_str().to_owned(),
                message: LINE.to_owned(),
                reply_to_message_id: None,
                sent_as: None,
                message_id: Some(message_id.to_owned()),
            },
        );
    }
}

fn source() -> EventSource {
    EventSource::from(PLATFORM)
}

fn streamer_line(message_id: &str, text: &str) -> Event {
    let chat = ChatPayload {
        platform_msg_id: message_id.to_owned(),
        author: "streamer".to_owned(),
        author_color: None,
        segments: vec![ChatSegment::Text {
            text: text.to_owned(),
        }],
        badges: Vec::new(),
        badge_images: Vec::new(),
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::Streamer,
        mirrored: false,
    };
    Event::new(
        source(),
        "test.chat.message",
        json!({ (ChatPayload::KEY): serde_json::to_value(&chat).unwrap() }),
    )
}

#[test]
fn verdict_decided_at_observation_is_kept_for_every_reader() {
    let mut rig = BusRig::warm();
    rig.announce(WARM, LINE);
    rig.delivered_as(WARM, "m-1");
    let echo = streamer_line("m-1", "edited by the platform");
    rig.observe(WARM + TICK, &echo);

    assert_eq!(rig.verdict(WARM + TICK * 2, &echo), LineVerdict::ForgeLine);
}

fn verdict_after_failure(delivery: FailedDelivery) -> LineVerdict {
    let mut rig = BusRig::warm();
    rig.announce(WARM, LINE);
    rig.answer(
        WARM + TICK,
        ChatSendFailed {
            channel: PLATFORM.as_str().to_owned(),
            error: "refused".to_owned(),
            delivery,
        },
    );
    rig.verdict(WARM + TICK * 2, &streamer_line("x", "unrelated"))
}

#[test]
fn not_delivered_failure_retires_send_announced_for_its_request() {
    assert_eq!(
        verdict_after_failure(FailedDelivery::NotDelivered),
        LineVerdict::Genuine
    );
}

#[test]
fn unconfirmed_failure_keeps_send_guarding() {
    assert_eq!(
        verdict_after_failure(FailedDelivery::Unconfirmed),
        LineVerdict::UnverifiedOwnLine
    );
}

fn rehearsal_of(message_id: &str) -> Event {
    let mut rehearsal = streamer_line(message_id, LINE);
    rehearsal.mark_test_in_object_payload();
    rehearsal
}

#[test]
fn rehearsal_line_carrying_send_id_is_genuine() {
    let mut rig = BusRig::warm();
    rig.announce(WARM, LINE);
    rig.delivered_as(WARM, "m-1");

    assert_eq!(
        rig.verdict(WARM + TICK, &rehearsal_of("m-1")),
        LineVerdict::Genuine
    );
}

#[test]
fn rehearsal_line_leaves_send_it_matches_open() {
    let mut rig = BusRig::warm();
    rig.announce(WARM, LINE);
    rig.delivered_as(WARM, "m-1");
    rig.verdict(WARM + TICK, &rehearsal_of("m-1"));

    assert_eq!(
        rig.verdict(WARM + TICK * 2, &streamer_line("m-1", "edited")),
        LineVerdict::ForgeLine
    );
}

#[test]
fn echo_differing_only_in_letter_case_or_spacing_is_forge_line() {
    let mut rig = BusRig::warm();
    rig.announce(WARM, "Thanks  for the FOLLOW");

    assert_eq!(
        rig.verdict(WARM + TICK, &streamer_line("x", LINE)),
        LineVerdict::ForgeLine
    );
}
