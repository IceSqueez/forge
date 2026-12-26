use forge_events::{
    ChatSendAttempt, ChatSendFailed, ChatSendRequest, ChatSent, CorrelatedChatSendAttempt, Event,
    EventSource, FailedDelivery, TypedEvent,
};
use forge_types::{
    ChatPayload, EventId, PermissionRung, PlatformId, UserBadge, authored_by_connected_bot,
    requested_chat_target,
};
use serde::Deserialize;
use tokio::time::Instant;

use forge_audience_state::{AttemptOrigin, ChatLine, EchoSpeaker, EchoVerdict, OwnChatSends};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatAuthor {
    Audience,
    ConcurrentWithForge,
    PossiblyForge,
    Forge,
}

impl ChatAuthor {
    pub(crate) fn may_be_forge(self) -> bool {
        matches!(self, Self::Forge | Self::PossiblyForge)
    }
}

#[derive(Default)]
pub(crate) struct ChatAuthorship {
    sends: OwnChatSends,
    last_judged: Option<(EventId, ChatAuthor)>,
}

impl ChatAuthorship {
    pub(crate) fn observe(&mut self, event: &Event) {
        self.track_send(event);
        self.author_of(event);
    }

    fn track_send(&mut self, event: &Event) {
        let now = Instant::now().into_std();
        if let Some(request) = automation_request(event) {
            let requested = request.target.as_deref().and_then(requested_chat_target);
            for platform in PlatformId::ALL {
                if requested.is_none_or(|wire| PlatformId::from_wire(wire) == Some(platform)) {
                    self.sends
                        .record(platform, event.id, &request.message, None, now);
                }
            }
            return;
        }
        let Some(platform) = event.source.to_platform_id() else {
            return;
        };
        if let Some(CorrelatedChatSendAttempt {
            attempt: ChatSendAttempt {
                message, sent_as, ..
            },
            outcomes_caused_by,
        }) = CorrelatedChatSendAttempt::from_event(event)
        {
            let origin = match outcomes_caused_by {
                Some(request) => AttemptOrigin::Routed { request },
                None => AttemptOrigin::Direct { attempt: event.id },
            };
            self.sends
                .attempted(platform, origin, &message, sent_as, now);
            return;
        }
        let Some(origin) = event.caused_by else {
            return;
        };
        if let Some(sent) = ChatSent::from_event(event) {
            let sender = sent.sent_as.map(|acting| acting.role);
            self.sends
                .delivered(platform, origin, sent.message_id, sender, now);
        } else if let Some(failed) = ChatSendFailed::from_event(event) {
            match failed.delivery {
                FailedDelivery::NotDelivered => self.sends.abandon(platform, origin),
                FailedDelivery::Unconfirmed => self.sends.unconfirmed(platform, origin, now),
            }
        }
    }

    pub(crate) fn author_of(&mut self, event: &Event) -> ChatAuthor {
        if let Some((judged, author)) = self.last_judged
            && judged == event.id
        {
            return author;
        }
        let connected_bot = authored_by_connected_bot(&event.payload);
        let verdict = if event.is_rehearsal() {
            EchoVerdict::Unrelated
        } else {
            self.judge_echo(event, connected_bot)
        };
        let author = match verdict {
            _ if connected_bot => ChatAuthor::Forge,
            EchoVerdict::Claimed => ChatAuthor::Forge,
            EchoVerdict::Possible => ChatAuthor::PossiblyForge,
            EchoVerdict::Concurrent => ChatAuthor::ConcurrentWithForge,
            EchoVerdict::Unrelated => ChatAuthor::Audience,
        };
        self.last_judged = Some((event.id, author));
        author
    }

    fn judge_echo(&mut self, event: &Event, connected_bot: bool) -> EchoVerdict {
        let Some(platform) = event.source.to_platform_id() else {
            return EchoVerdict::Unrelated;
        };
        let Some(chat) = chat_line(event) else {
            return EchoVerdict::Unrelated;
        };
        let speaker = EchoSpeaker {
            broadcaster: PermissionRung::from_badges(&chat.badges) == PermissionRung::Broadcaster,
            connected_bot,
            bot_badge: chat.badges.contains(&UserBadge::Bot),
        };
        let line = ChatLine {
            message_id: &chat.platform_msg_id,
            segments: &chat.segments,
            speaker,
        };
        self.sends.judge(platform, &line, Instant::now().into_std())
    }
}

fn automation_request(event: &Event) -> Option<ChatSendRequest> {
    if event.caused_by.is_none() || !matches!(event.source, EventSource::Core | EventSource::Rhai) {
        return None;
    }
    ChatSendRequest::from_event(event).filter(|request| request.whisper_to_login.is_none())
}

fn chat_line(event: &Event) -> Option<ChatPayload> {
    event
        .payload
        .get(ChatPayload::KEY)
        .and_then(|value| ChatPayload::deserialize(value).ok())
        .filter(|chat| !chat.is_event)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_events::{ActingSender, SendOrigin, SenderRole};
    use forge_types::{AUTHOR_IS_CONNECTED_BOT_FIELD, AuthorAccount, ChatSegment, ModerationMarks};
    use serde_json::json;

    use super::*;

    const ECHO: &str = "!scene ending";

    fn chat_line_event(
        platform: PlatformId,
        message_id: &str,
        text: &str,
        badges: Vec<UserBadge>,
    ) -> Event {
        let chat = ChatPayload {
            platform_msg_id: message_id.to_owned(),
            author: "someone".to_owned(),
            author_color: None,
            segments: vec![ChatSegment::Text {
                text: text.to_owned(),
            }],
            badges,
            badge_images: Vec::new(),
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::default(),
            mirrored: false,
        };
        Event::new(
            EventSource::from(platform),
            "chat.message",
            json!({ (ChatPayload::KEY): serde_json::to_value(&chat).unwrap() }),
        )
    }

    fn broadcaster_line(platform: PlatformId, text: &str) -> Event {
        chat_line_event(platform, "echo-id", text, vec![UserBadge::Broadcaster])
    }

    fn request(payload: serde_json::Value, caused_by: Option<EventId>) -> Event {
        let mut event = Event::new(EventSource::Core, ChatSendRequest::KIND, payload);
        event.caused_by = caused_by;
        event
    }

    fn run_request(text: &str) -> Event {
        request(json!({ "message": text }), Some(EventId::new()))
    }

    fn attempt(platform: PlatformId, text: &str, sent_as: Option<SenderRole>) -> Event {
        ChatSendAttempt {
            channel: platform.as_str().to_owned(),
            message: text.to_owned(),
            sent_as,
            origin: SendOrigin::Automation,
        }
        .into_event(EventSource::from(platform), Some(EventId::new()))
    }

    fn routed(platform: PlatformId, request: &Event, sent_as: Option<SenderRole>) -> Event {
        CorrelatedChatSendAttempt {
            attempt: ChatSendAttempt {
                channel: platform.as_str().to_owned(),
                message: ECHO.to_owned(),
                sent_as,
                origin: SendOrigin::Automation,
            },
            outcomes_caused_by: Some(request.id),
        }
        .into_event(EventSource::from(platform), Some(request.id))
    }

    fn direct(platform: PlatformId, caused_by: &Event) -> Event {
        ChatSendAttempt {
            channel: platform.as_str().to_owned(),
            message: ECHO.to_owned(),
            sent_as: None,
            origin: SendOrigin::Automation,
        }
        .into_event(EventSource::from(platform), Some(caused_by.id))
    }

    fn failed(platform: PlatformId, request: &Event, delivery: &str) -> Event {
        Event::child_of(
            EventSource::from(platform),
            ChatSendFailed::KIND,
            json!({ "channel": platform.as_str(), "error": "x", "delivery": delivery }),
            request.id,
        )
    }

    fn sent(
        platform: PlatformId,
        origin: &Event,
        message_id: Option<&str>,
        role: Option<SenderRole>,
    ) -> Event {
        ChatSent {
            channel: platform.as_str().to_owned(),
            message: ECHO.to_owned(),
            reply_to_message_id: None,
            sent_as: role.map(|role| ActingSender {
                role,
                login: "forge".to_owned(),
            }),
            message_id: message_id.map(str::to_owned),
        }
        .into_event(EventSource::from(platform), Some(origin.id))
    }

    fn author_after(sends: &[Event], line: &Event) -> ChatAuthor {
        let mut authorship = ChatAuthorship::default();
        for send in sends {
            authorship.observe(send);
        }
        authorship.observe(line);
        authorship.author_of(line)
    }

    #[test]
    fn a_routed_or_direct_send_makes_its_broadcaster_badged_echo_forge_on_every_platform() {
        for platform in PlatformId::ALL {
            for send in [
                run_request(ECHO),
                attempt(platform, ECHO, Some(SenderRole::Streamer)),
            ] {
                assert_eq!(
                    author_after(
                        std::slice::from_ref(&send),
                        &broadcaster_line(platform, ECHO)
                    ),
                    ChatAuthor::Forge,
                    "{platform:?} {}",
                    send.kind
                );
            }
        }
    }

    #[test]
    fn a_targeted_request_opens_a_send_only_on_the_platform_it_names() {
        let send = request(
            json!({ "message": ECHO, "target": " Kick " }),
            Some(EventId::new()),
        );

        let authors = PlatformId::ALL.map(|platform| {
            author_after(
                std::slice::from_ref(&send),
                &broadcaster_line(platform, ECHO),
            )
        });

        assert_eq!(
            authors,
            [
                ChatAuthor::Audience,
                ChatAuthor::Audience,
                ChatAuthor::Forge
            ]
        );
    }

    #[test]
    fn lines_the_streamer_typed_themselves_keep_their_audience_standing() {
        let composer = request(json!({ "message": ECHO }), None);
        let whisper = request(
            json!({ "message": ECHO, "whisper_to_login": "viewer" }),
            Some(EventId::new()),
        );
        let mut from_a_platform = run_request(ECHO);
        from_a_platform.source = EventSource::Twitch;

        for (label, sends) in [
            ("no send open", vec![]),
            ("composer line", vec![composer]),
            ("whisper", vec![whisper]),
            ("request not from automation", vec![from_a_platform]),
        ] {
            assert_eq!(
                author_after(&sends, &broadcaster_line(PlatformId::Twitch, ECHO)),
                ChatAuthor::Audience,
                "{label}"
            );
        }
    }

    #[test]
    fn the_role_a_delivery_reports_decides_who_can_claim_a_routed_send() {
        let send = run_request(ECHO);
        let delivered_as_bot = sent(PlatformId::Kick, &send, None, Some(SenderRole::Bot));

        assert_eq!(
            author_after(
                &[send, delivered_as_bot],
                &broadcaster_line(PlatformId::Kick, ECHO)
            ),
            ChatAuthor::PossiblyForge
        );
    }

    #[test]
    fn a_viewer_line_carrying_the_delivered_message_id_is_forge() {
        let send = run_request(ECHO);
        let leaving = routed(PlatformId::Twitch, &send, None);
        let delivered = sent(
            PlatformId::Twitch,
            &send,
            Some("tw-1"),
            Some(SenderRole::Bot),
        );
        let echo = chat_line_event(PlatformId::Twitch, "tw-1", "reworded", vec![]);

        assert_eq!(
            author_after(&[send, leaving, delivered], &echo),
            ChatAuthor::Forge
        );
    }

    #[test]
    fn the_connected_bot_does_not_claim_a_send_the_streamer_made() {
        let send = attempt(PlatformId::Twitch, ECHO, Some(SenderRole::Streamer));
        let mut line = chat_line_event(PlatformId::Twitch, "b-1", ECHO, vec![]);
        line.payload[AUTHOR_IS_CONNECTED_BOT_FIELD] = json!(true);
        let mut authorship = ChatAuthorship::default();
        authorship.observe(&send);
        authorship.observe(&line);

        let real = broadcaster_line(PlatformId::Twitch, ECHO);
        authorship.observe(&real);

        assert_eq!(authorship.author_of(&real), ChatAuthor::Forge);
    }

    #[test]
    fn only_a_failure_that_says_nothing_was_delivered_closes_the_send() {
        for (delivery, author) in [
            (Some("not_delivered"), ChatAuthor::Audience),
            (Some("unconfirmed"), ChatAuthor::Forge),
            (None, ChatAuthor::Forge),
        ] {
            let send = run_request(ECHO);
            let leaving = routed(PlatformId::Kick, &send, None);
            let mut payload = json!({ "channel": "kick", "error": "x" });
            if let Some(delivery) = delivery {
                payload["delivery"] = json!(delivery);
            }
            let failed = Event::child_of(EventSource::Kick, ChatSendFailed::KIND, payload, send.id);

            assert_eq!(
                author_after(
                    &[send, leaving, failed],
                    &broadcaster_line(PlatformId::Kick, ECHO)
                ),
                author,
                "{delivery:?}"
            );
        }
    }

    #[test]
    fn a_line_from_the_connected_bot_is_forge_with_nothing_sent() {
        let mut line = chat_line_event(PlatformId::Twitch, "b-1", "hello", vec![]);
        line.payload[AUTHOR_IS_CONNECTED_BOT_FIELD] = json!(true);

        assert_eq!(author_after(&[], &line), ChatAuthor::Forge);
    }

    #[test]
    fn a_rehearsed_echo_neither_counts_as_forge_nor_uses_up_the_send() {
        let mut test_marked = broadcaster_line(PlatformId::Kick, ECHO);
        test_marked.mark_test_in_object_payload();
        let mut replayed = broadcaster_line(PlatformId::Kick, ECHO);
        replayed.replay = true;
        for rehearsal in [test_marked, replayed] {
            let mut authorship = ChatAuthorship::default();
            authorship.observe(&attempt(PlatformId::Kick, ECHO, None));

            authorship.observe(&rehearsal);
            let rehearsed = authorship.author_of(&rehearsal);
            let real = broadcaster_line(PlatformId::Kick, ECHO);
            authorship.observe(&real);

            assert_eq!(
                (rehearsed, authorship.author_of(&real)),
                (ChatAuthor::Audience, ChatAuthor::Forge)
            );
        }
    }

    async fn author_after_waits(steps: &[(u64, Event)], wait: u64, line: &Event) -> ChatAuthor {
        let mut authorship = ChatAuthorship::default();
        for (pause, event) in steps {
            tokio::time::advance(Duration::from_secs(*pause)).await;
            authorship.observe(event);
        }
        tokio::time::advance(Duration::from_secs(wait)).await;
        authorship.observe(line);
        authorship.author_of(line)
    }

    #[tokio::test(start_paused = true)]
    async fn a_queued_request_stops_counting_after_five_minutes_unless_it_left_for_the_platform() {
        for (leaves, wait, author) in [
            (false, 300, ChatAuthor::Forge),
            (false, 301, ChatAuthor::Audience),
            (true, 320, ChatAuthor::Forge),
            (true, 321, ChatAuthor::Audience),
        ] {
            let send = run_request(ECHO);
            let mut steps = vec![(0, send.clone())];
            if leaves {
                steps.push((0, routed(PlatformId::Kick, &send, None)));
            }

            let line = broadcaster_line(PlatformId::Kick, ECHO);

            assert_eq!(
                author_after_waits(&steps, wait, &line).await,
                author,
                "leaves {leaves}, {wait} s"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_that_leaves_after_five_minutes_in_the_queue_still_claims_its_echo() {
        let send = run_request(ECHO);
        let steps = [
            (0, send.clone()),
            (400, routed(PlatformId::Kick, &send, None)),
        ];

        let line = broadcaster_line(PlatformId::Kick, ECHO);

        assert_eq!(
            author_after_waits(&steps, 1, &line).await,
            ChatAuthor::Forge
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_past_its_echo_window_returns_when_its_outcome_arrives_without_an_attempt() {
        for outcome in ["sent", "unconfirmed"] {
            let send = run_request(ECHO);
            let arrives = match outcome {
                "sent" => sent(PlatformId::Kick, &send, None, None),
                delivery => failed(PlatformId::Kick, &send, delivery),
            };
            let steps = [(0, send.clone()), (400, arrives)];

            let line = broadcaster_line(PlatformId::Kick, ECHO);

            assert_eq!(
                author_after_waits(&steps, 1, &line).await,
                ChatAuthor::Forge,
                "{outcome}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_routed_attempt_whose_request_was_never_seen_is_closed_by_that_request() {
        for (outcome, wait, author) in [
            ("sent", 300, ChatAuthor::PossiblyForge),
            ("sent", 301, ChatAuthor::Audience),
            ("not_delivered", 0, ChatAuthor::Audience),
        ] {
            let unseen = run_request(ECHO);
            let arrives = match outcome {
                "sent" => sent(PlatformId::Kick, &unseen, None, None),
                delivery => failed(PlatformId::Kick, &unseen, delivery),
            };
            let steps = [(0, routed(PlatformId::Kick, &unseen, None)), (0, arrives)];

            let line = chat_line_event(PlatformId::Kick, "echo-id", ECHO, vec![]);

            assert_eq!(
                author_after_waits(&steps, wait, &line).await,
                author,
                "{outcome} {wait} s"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_direct_attempt_caused_by_a_request_does_not_take_over_its_record() {
        let send = run_request(ECHO);
        let steps = [
            (0, send.clone()),
            (0, direct(PlatformId::Kick, &send)),
            (0, sent(PlatformId::Kick, &send, None, None)),
        ];

        let line = chat_line_event(PlatformId::Kick, "echo-id", ECHO, vec![]);

        assert_eq!(
            author_after_waits(&steps, 301, &line).await,
            ChatAuthor::PossiblyForge
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_that_left_after_its_echo_window_is_closed_by_its_outcome() {
        for (outcome, wait, author) in [
            ("sent", 300, ChatAuthor::PossiblyForge),
            ("sent", 301, ChatAuthor::Audience),
            ("not_delivered", 0, ChatAuthor::Audience),
        ] {
            let send = run_request(ECHO);
            let arrives = match outcome {
                "sent" => sent(PlatformId::Kick, &send, None, None),
                delivery => failed(PlatformId::Kick, &send, delivery),
            };
            let steps = [
                (0, send.clone()),
                (400, routed(PlatformId::Kick, &send, None)),
                (0, arrives),
            ];

            let line = chat_line_event(PlatformId::Kick, "echo-id", ECHO, vec![]);

            assert_eq!(
                author_after_waits(&steps, wait, &line).await,
                author,
                "{outcome} {wait} s"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_settled_send_stops_demoting_other_broadcaster_lines_after_its_grace() {
        for (platform, grace) in [
            (PlatformId::Twitch, 105),
            (PlatformId::Kick, 105),
            (PlatformId::YouTube, 145),
        ] {
            for (wait, author) in [
                (grace, ChatAuthor::PossiblyForge),
                (grace + 1, ChatAuthor::Audience),
            ] {
                let mut authorship = ChatAuthorship::default();
                let send = run_request(ECHO);
                authorship.observe(&send);
                authorship.observe(&routed(platform, &send, None));
                authorship.observe(&sent(platform, &send, None, None));

                tokio::time::advance(Duration::from_secs(wait)).await;
                let line = broadcaster_line(platform, "!uptime");
                authorship.observe(&line);

                assert_eq!(authorship.author_of(&line), author, "{platform:?} {wait} s");
            }
        }
    }
}
