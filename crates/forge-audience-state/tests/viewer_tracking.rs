use std::sync::Arc;

use forge_audience_state::spawn_viewer_tracker;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_events::{Event, EventSource};
use forge_storage::MockViewerRepo;
use forge_types::PlatformId;
use rstest::rstest;
use tokio::sync::mpsc;
use tokio::time::{Duration, timeout};

const RECV_TIMEOUT: Duration = Duration::from_secs(30);

type Recorded = (PlatformId, String, String);

fn bus() -> Arc<EventBus> {
    EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    )
}

fn chat_event(source: EventSource, kind: &str, payload: serde_json::Value) -> Event {
    Event::new(source, kind, payload)
}

fn user_message(source: EventSource, kind: &str, id: &str, login: &str) -> Event {
    chat_event(
        source,
        kind,
        serde_json::json!({ "_chat_viewer": { "id": id, "name": login } }),
    )
}

fn replayed(mut event: Event) -> Event {
    event.replay = true;
    event
}

fn tracker_recording_into(tx: mpsc::UnboundedSender<Recorded>) -> MockViewerRepo {
    let mut repo = MockViewerRepo::new();
    repo.expect_record_messages().returning(move |messages| {
        for message in messages {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = tx.send((
                message.platform,
                message.viewer_id.clone(),
                message.username.clone(),
            ));
        }
        Ok(())
    });
    repo
}

#[rstest]
#[case::twitch(EventSource::Twitch, "twitch.channel.chat.message", PlatformId::Twitch)]
#[case::youtube(EventSource::YouTube, "youtube.chat.message", PlatformId::YouTube)]
#[case::kick(EventSource::Kick, "kick.chat.message.sent", PlatformId::Kick)]
#[tokio::test]
async fn records_chat_activity(
    #[case] source: EventSource,
    #[case] kind: &str,
    #[case] platform: PlatformId,
) {
    let bus = bus();
    let (tx, mut rx) = mpsc::unbounded_channel::<Recorded>();
    spawn_viewer_tracker(Arc::clone(&bus), Arc::new(tracker_recording_into(tx)));

    bus.publish(user_message(source, kind, "v1", "alice"));

    assert_eq!(
        timeout(RECV_TIMEOUT, rx.recv()).await.unwrap().unwrap(),
        (platform, "v1".to_string(), "alice".to_string())
    );
}

#[rstest]
#[case::core_source(user_message(
    EventSource::Core,
    "twitch.channel.chat.message",
    "c1",
    "core-user",
))]
#[case::legacy_user_block(chat_event(
    EventSource::Twitch,
    "twitch.channel.chat.message",
    serde_json::json!({ "user": { "id": "legacy", "login": "legacy" } }),
))]
#[case::empty_id(user_message(
    EventSource::Twitch,
    "twitch.channel.chat.message",
    "",
    "loginonly",
))]
#[case::missing_id(chat_event(
    EventSource::Twitch,
    "twitch.channel.chat.message",
    serde_json::json!({ "_chat_viewer": { "name": "no-id" } }),
))]
#[case::replayed(replayed(user_message(
    EventSource::YouTube,
    "youtube.chat.message",
    "r1",
    "replayed",
)))]
#[tokio::test]
async fn skips_unrecordable_event(#[case] skipped: Event) {
    let bus = bus();
    let (tx, mut rx) = mpsc::unbounded_channel::<Recorded>();
    spawn_viewer_tracker(Arc::clone(&bus), Arc::new(tracker_recording_into(tx)));

    bus.publish(skipped);
    bus.publish(user_message(
        EventSource::Twitch,
        "twitch.channel.chat.message",
        "ok",
        "sentinel",
    ));

    assert_eq!(
        timeout(RECV_TIMEOUT, rx.recv()).await.unwrap().unwrap(),
        (PlatformId::Twitch, "ok".to_string(), "sentinel".to_string())
    );
}
