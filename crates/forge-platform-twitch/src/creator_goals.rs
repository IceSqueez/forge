use crate::error::TwitchError;
use forge_events::{Event, EventPublisher, EventSource, TypedEvent};
use tracing::debug;

use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::vocabulary::events::engagement::{GoalProgress, GoalProgressed};

const GOALS_PATH: &str = "/helix/goals";
const BROADCASTER_ID_PARAM: &str = "broadcaster_id";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GoalProgressOrigin {
    Live,
    ConnectSync,
}

pub(crate) fn goal_progress_event(goal: &serde_json::Value, origin: GoalProgressOrigin) -> Event {
    let progress = GoalProgress {
        id: goal
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned(),
        goal_type: goal
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned(),
        current_amount: goal
            .get("current_amount")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        target_amount: goal
            .get("target_amount")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        is_synced: origin == GoalProgressOrigin::ConnectSync,
    };

    debug!(
        goal_id = %progress.id,
        current_amount = progress.current_amount,
        is_synced = progress.is_synced,
        "goal progress"
    );

    GoalProgressed { goal: progress }.into_event(EventSource::Twitch, None)
}

pub(crate) async fn publish_current_goals(
    transport: &dyn HelixTransport,
    bus: &dyn EventPublisher,
    broadcaster_id: &str,
) -> Result<usize, TwitchError> {
    let request = HelixRequest::new(HelixMethod::Get, GOALS_PATH)
        .query(BROADCASTER_ID_PARAM, broadcaster_id.to_owned());
    let body = transport.execute(request).await?;
    let Some(goals) = body.get("data").and_then(|d| d.as_array()) else {
        return Ok(0);
    };
    for goal in goals {
        bus.publish(goal_progress_event(goal, GoalProgressOrigin::ConnectSync));
    }
    Ok(goals.len())
}

#[cfg(test)]
mod tests {
    use crate::test_support::bot_account::RecordingBus;

    use rstest::rstest;
    use serde_json::{Value, json};

    use super::*;
    use crate::test_support::MockTransport;

    const BROADCASTER: &str = "4242";
    const UNAVAILABLE: u16 = reqwest::StatusCode::SERVICE_UNAVAILABLE.as_u16();

    fn helix_row(id: &str, current: i64) -> Value {
        json!({
            "id": id,
            "broadcaster_id": BROADCASTER,
            "broadcaster_name": "Streamer",
            "broadcaster_login": "streamer",
            "type": "follower",
            "description": "Road to 1k",
            "current_amount": current,
            "target_amount": 1000,
            "created_at": "2026-10-01T12:00:00Z",
        })
    }

    mod goal_progress_event {
        use super::*;

        #[test]
        fn maps_wire_fields_into_goal_object() {
            let event = goal_progress_event(&helix_row("goal-1", 250), GoalProgressOrigin::Live);

            assert_eq!(
                (event.source, event.kind.as_str(), event.payload),
                (
                    EventSource::Twitch,
                    "twitch.channel.goal.progress",
                    json!({
                        "goal": {
                            "id": "goal-1",
                            "type": "follower",
                            "current_amount": 250,
                            "target_amount": 1000,
                            "is_synced": false,
                        },
                    })
                )
            );
        }

        #[rstest]
        #[case::live(GoalProgressOrigin::Live, false)]
        #[case::connect_sync(GoalProgressOrigin::ConnectSync, true)]
        fn marks_synced_only_for_connect_sync(
            #[case] origin: GoalProgressOrigin,
            #[case] expected: bool,
        ) {
            let event = goal_progress_event(&helix_row("goal-1", 1), origin);

            assert_eq!(event.payload["goal"]["is_synced"].as_bool(), Some(expected));
        }

        #[test]
        fn publishes_same_payload_for_helix_row_as_eventsub_event() {
            let eventsub_event = json!({
                "id": "goal-1",
                "broadcaster_user_id": BROADCASTER,
                "broadcaster_user_name": "Streamer",
                "broadcaster_user_login": "streamer",
                "type": "follower",
                "description": "Road to 1k",
                "current_amount": 250,
                "target_amount": 1000,
                "started_at": "2026-10-01T12:00:00Z",
            });
            let origin = GoalProgressOrigin::ConnectSync;

            let from_helix = goal_progress_event(&helix_row("goal-1", 250), origin);
            let from_eventsub = goal_progress_event(&eventsub_event, origin);

            assert_eq!(from_helix.payload, from_eventsub.payload);
        }

        #[rstest]
        #[case::empty_object(json!({}))]
        #[case::null(Value::Null)]
        #[case::mistyped(json!({ "id": 7, "type": null, "current_amount": "12", "target_amount": 1.5 }))]
        fn falls_back_to_defaults_when_fields_unusable(#[case] input: Value) {
            let event = goal_progress_event(&input, GoalProgressOrigin::Live);

            let goal = &event.payload["goal"];
            assert_eq!(
                (
                    &goal["id"],
                    &goal["type"],
                    &goal["current_amount"],
                    &goal["target_amount"]
                ),
                (&json!(""), &json!(""), &json!(0), &json!(0))
            );
        }
    }

    mod publish_current_goals {
        use super::*;

        #[tokio::test]
        async fn requests_goals_of_broadcaster() {
            let transport = MockTransport::returning(Ok(json!({ "data": [] })));

            publish_current_goals(&transport, &RecordingBus::default(), BROADCASTER)
                .await
                .unwrap();

            let request = transport.last_request();
            assert_eq!(
                (request.method, request.path, request.query),
                (
                    HelixMethod::Get,
                    "/helix/goals",
                    vec![("broadcaster_id".to_owned(), BROADCASTER.to_owned())]
                )
            );
        }

        #[rstest]
        #[case::no_goals(vec![])]
        #[case::one_goal(vec![helix_row("goal-a", 3)])]
        #[case::two_goals(vec![helix_row("goal-a", 3), helix_row("goal-b", 9)])]
        #[tokio::test]
        async fn publishes_each_active_goal_once_as_synced(#[case] rows: Vec<Value>) {
            let transport = MockTransport::returning(Ok(json!({ "data": rows })));
            let bus = RecordingBus::default();

            let synced = publish_current_goals(&transport, &bus, BROADCASTER)
                .await
                .unwrap();

            let events = bus.taken();
            let published: Vec<(&str, bool)> = events
                .iter()
                .map(|event| {
                    (
                        event.payload["goal"]["id"].as_str().unwrap(),
                        event.payload["goal"]["is_synced"].as_bool().unwrap(),
                    )
                })
                .collect();
            let expected: Vec<(&str, bool)> = rows
                .iter()
                .map(|row| (row["id"].as_str().unwrap(), true))
                .collect();
            assert_eq!((published, synced), (expected, rows.len()));
        }

        #[rstest]
        #[case::null(Value::Null)]
        #[case::empty_object(json!({}))]
        #[case::data_null(json!({ "data": null }))]
        #[case::data_object(json!({ "data": { "id": "goal-a" } }))]
        #[tokio::test]
        async fn publishes_nothing_without_data_array(#[case] body: Value) {
            let transport = MockTransport::returning(Ok(body));
            let bus = RecordingBus::default();

            let synced = publish_current_goals(&transport, &bus, BROADCASTER)
                .await
                .unwrap();

            assert_eq!((synced, bus.taken().len()), (0, 0));
        }

        #[rstest]
        #[case::reauth(|| TwitchError::ReauthRequired)]
        #[case::rate_limited(|| TwitchError::RateLimited)]
        #[case::unavailable(|| TwitchError::Http { status: UNAVAILABLE, body: String::new() })]
        #[case::transport(|| TwitchError::Transport("connection reset".to_owned()))]
        #[tokio::test]
        async fn returns_request_error_without_publishing(#[case] failure: fn() -> TwitchError) {
            let transport = MockTransport::returning(Err(failure()));
            let bus = RecordingBus::default();

            let error = publish_current_goals(&transport, &bus, BROADCASTER)
                .await
                .unwrap_err();

            assert_eq!(
                (std::mem::discriminant(&error), bus.taken().len()),
                (std::mem::discriminant(&failure()), 0)
            );
        }
    }
}
