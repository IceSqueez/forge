use std::collections::BTreeSet;

use forge_emulator::fakes::twitch::{Viewer, ViewerBadge};
use forge_emulator::harness::scenario::{
    ChatViewer, Crowd, CrowdLine, EventPattern, ObservedEvent, PayloadMatchers,
};
use forge_events::{Event, EventSource};
use forge_events::{TimerTick, TypedEvent};
use rstest::rstest;
use serde_json::json;

fn chat_event() -> Event {
    Event::new(
        EventSource::Twitch,
        "chat.message",
        json!({
            "message": "!ping now",
            "user": { "login": "alice", "id": "200000042" },
            "reply": null,
            "badges": [{ "set_id": "moderator" }],
            "a/b": { "c~d": 7 }
        }),
    )
}

fn observed(spec: serde_json::Value) -> ObservedEvent {
    serde_json::from_value(spec).unwrap()
}

mod event_pattern {
    use super::*;

    #[rstest]
    #[case::kind_alone(json!({ "kind": "chat.message", "within_ms": 1 }), true)]
    #[case::other_kind(json!({ "kind": "chat.messages", "within_ms": 1 }), false)]
    #[case::matching_source(
        json!({ "source": "twitch", "kind": "chat.message", "within_ms": 1 }),
        true
    )]
    #[case::other_source(
        json!({ "source": "kick", "kind": "chat.message", "within_ms": 1 }),
        false
    )]
    #[case::nested_equals(
        json!({ "kind": "chat.message", "payload": { "/user/login": { "equals": "alice" } }, "within_ms": 1 }),
        true
    )]
    #[case::nested_equals_other_value(
        json!({ "kind": "chat.message", "payload": { "/user/login": { "equals": "bob" } }, "within_ms": 1 }),
        false
    )]
    #[case::equals_is_type_strict(
        json!({ "kind": "chat.message", "payload": { "/user/id": { "equals": 200000042 } }, "within_ms": 1 }),
        false
    )]
    #[case::equals_null_on_null_field(
        json!({ "kind": "chat.message", "payload": { "/reply": { "equals": null } }, "within_ms": 1 }),
        true
    )]
    #[case::equals_null_on_missing_field(
        json!({ "kind": "chat.message", "payload": { "/cheer": { "equals": null } }, "within_ms": 1 }),
        false
    )]
    #[case::present_on_null_field(
        json!({ "kind": "chat.message", "payload": { "/reply": { "present": true } }, "within_ms": 1 }),
        true
    )]
    #[case::absent_field(
        json!({ "kind": "chat.message", "payload": { "/cheer": { "present": false } }, "within_ms": 1 }),
        true
    )]
    #[case::contains_on_string(
        json!({ "kind": "chat.message", "payload": { "/message": { "contains": "ping" } }, "within_ms": 1 }),
        true
    )]
    #[case::contains_on_non_string(
        json!({ "kind": "chat.message", "payload": { "/user": { "contains": "alice" } }, "within_ms": 1 }),
        false
    )]
    #[case::array_index_pointer(
        json!({ "kind": "chat.message", "payload": { "/badges/0/set_id": { "equals": "moderator" } }, "within_ms": 1 }),
        true
    )]
    #[case::escaped_pointer_segments(
        json!({ "kind": "chat.message", "payload": { "/a~1b/c~0d": { "equals": 7 } }, "within_ms": 1 }),
        true
    )]
    #[case::one_failing_matcher(
        json!({ "kind": "chat.message", "payload": {
            "/message": { "contains": "ping" },
            "/user/login": { "equals": "bob" }
        }, "within_ms": 1 }),
        false
    )]
    fn matches_chat_event(#[case] spec: serde_json::Value, #[case] expected: bool) {
        assert_eq!(observed(spec).pattern().matches(&chat_event()), expected);
    }

    #[test]
    fn empty_pointer_compares_whole_payload() {
        let event = Event::new(EventSource::Core, "timer.tick", json!(3));
        let payload: PayloadMatchers =
            serde_json::from_value(json!({ "": { "equals": 3 } })).unwrap();
        let pattern = EventPattern {
            source: None,
            kind: TimerTick::KIND,
            payload: &payload,
        };
        assert!(pattern.matches(&event));
    }
}

mod crowd {
    use super::*;

    fn mixed_crowd() -> Crowd {
        serde_json::from_value(json!({
            "viewers": 4,
            "chatter": ["hi {login}", "#{n}", "gg"],
            "chatter_per_viewer": 2,
            "command_senders": 2,
            "commands": ["!ping", "!dice"]
        }))
        .unwrap()
    }

    fn plan_summary(crowd: &Crowd) -> Vec<(String, String, CrowdLine)> {
        crowd
            .plan()
            .into_iter()
            .map(|message| (message.viewer.login, message.text, message.line))
            .collect()
    }

    #[test]
    fn rotates_chatter() {
        let lines: Vec<CrowdLine> = plan_summary(&mixed_crowd())
            .into_iter()
            .map(|(_, _, line)| line)
            .filter(|line| matches!(line, CrowdLine::Chatter(_)))
            .collect();
        assert_eq!(lines, [0, 1, 1, 2, 2, 0, 0, 1].map(CrowdLine::Chatter),);
    }

    #[test]
    fn renders_placeholders() {
        let texts: Vec<(String, String)> = plan_summary(&mixed_crowd())
            .into_iter()
            .filter(|(_, _, line)| matches!(line, CrowdLine::Chatter(_)))
            .map(|(login, text, _)| (login, text))
            .collect();
        let s = |login: &str, text: &str| (login.to_owned(), text.to_owned());
        assert_eq!(
            texts,
            [
                s("crowd_0001", "hi crowd_0001"),
                s("crowd_0001", "#1"),
                s("crowd_0002", "#2"),
                s("crowd_0002", "gg"),
                s("crowd_0003", "gg"),
                s("crowd_0003", "hi crowd_0003"),
                s("crowd_0004", "hi crowd_0004"),
                s("crowd_0004", "#4"),
            ]
        );
    }

    #[test]
    fn spreads_commands() {
        let plan = plan_summary(&mixed_crowd());
        let s = |index: usize, login: &str, text: &str, line| {
            (index, login.to_owned(), text.to_owned(), line)
        };
        let commands: Vec<(usize, String, String, CrowdLine)> = plan
            .into_iter()
            .enumerate()
            .filter(|(_, (_, _, line))| matches!(line, CrowdLine::Command(_)))
            .map(|(index, (login, text, line))| (index, login, text, line))
            .collect();
        assert_eq!(
            commands,
            [
                s(4, "crowd_0002", "!ping", CrowdLine::Command(0)),
                s(9, "crowd_0004", "!dice", CrowdLine::Command(1)),
            ]
        );
    }

    fn ping_crowd(viewers: u32, senders: u32) -> Crowd {
        serde_json::from_value(json!({
            "viewers": viewers,
            "command_senders": senders,
            "commands": ["!ping"]
        }))
        .unwrap()
    }

    #[rstest]
    #[case::single_viewer(1, 1)]
    #[case::one_of_several(7, 1)]
    #[case::uneven_share(7, 3)]
    #[case::even_share(40, 8)]
    #[case::every_viewer(9, 9)]
    #[case::all_but_one(1000, 999)]
    fn command_senders_are_distinct_viewers(#[case] viewers: u32, #[case] senders: u32) {
        let command_senders: Vec<String> = ping_crowd(viewers, senders)
            .plan()
            .into_iter()
            .filter(|message| matches!(message.line, CrowdLine::Command(_)))
            .map(|message| message.viewer.user_id)
            .collect();
        let distinct: BTreeSet<&String> = command_senders.iter().collect();
        assert_eq!(
            (command_senders.len(), distinct.len()),
            (senders as usize, senders as usize)
        );
    }

    #[rstest]
    #[case::single_viewer(1, 1)]
    #[case::uneven_share(7, 3)]
    #[case::all_but_one(1000, 999)]
    fn message_count_matches_plan_length(#[case] viewers: u32, #[case] senders: u32) {
        let crowd = ping_crowd(viewers, senders);
        assert_eq!(crowd.plan().len() as u64, crowd.message_count());
    }

    #[test]
    fn viewer_ids_follow_join_order() {
        let crowd: Crowd =
            serde_json::from_value(json!({ "viewers": 3, "chatter": ["x"] })).unwrap();
        let ids: Vec<String> = crowd
            .plan()
            .into_iter()
            .map(|message| message.viewer.user_id)
            .collect();
        assert_eq!(ids, ["300000001", "300000002", "300000003"]);
    }
}

mod chat_viewer {
    use super::*;

    fn viewer(spec: serde_json::Value) -> Viewer {
        serde_json::from_value::<ChatViewer>(spec)
            .unwrap()
            .to_viewer()
    }

    #[test]
    fn uses_login_as_default_display_name() {
        let viewer = viewer(json!({ "user_id": "1", "login": "alice" }));
        assert_eq!(viewer.display_name, "alice");
    }

    #[test]
    fn keeps_declared_display_name() {
        let viewer = viewer(json!({ "user_id": "1", "login": "alice", "display_name": "Аліса" }));
        assert_eq!(viewer.display_name, "Аліса");
    }

    #[test]
    fn keeps_badges() {
        let viewer = viewer(json!({
            "user_id": "1",
            "login": "alice",
            "badges": ["vip", { "subscriber": { "months": 12 } }]
        }));
        assert_eq!(
            viewer.badges,
            [ViewerBadge::Vip, ViewerBadge::Subscriber { months: 12 }]
        );
    }
}
