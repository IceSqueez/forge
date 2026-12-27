use forge_events::{ChatReceiveHealthChanged, TypedEvent};

use rstest::rstest;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Health(ChatReceiveHealth),
    Line(String),
}

const HEALTHY: Seen = Seen::Health(ChatReceiveHealth::Healthy);
const UNHEALTHY: Seen = Seen::Health(ChatReceiveHealth::Unhealthy);

fn line(id: &str) -> Seen {
    Seen::Line(id.to_owned())
}

impl Rig {
    fn health_and_lines(&mut self) -> Vec<Seen> {
        self.published()
            .into_iter()
            .filter_map(|event| {
                if let Some(fact) = ChatReceiveHealthChanged::from_event(&event) {
                    return Some(Seen::Health(fact.health));
                }
                (event.kind == event_kinds::CHAT_MESSAGE).then(|| {
                    Seen::Line(
                        serde_json::from_value::<ChatPayload>(
                            event.payload[ChatPayload::KEY].clone(),
                        )
                        .unwrap()
                        .platform_msg_id,
                    )
                })
            })
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn reports_healthy_once_before_first_lines_across_pages() {
    let transports = Scripted::new().streams(vec![
        Item::Page(page("s-1", &["m-1"])),
        Item::Page(page("s-2", &["m-2"])),
    ]);
    let mut rig = rig();

    rig.receive(&mut supervisor(&transports)).await;

    assert_eq!(
        rig.health_and_lines(),
        [HEALTHY, line("m-1"), line("m-2"), UNHEALTHY]
    );
}

#[rstest]
#[case::closed(StreamOutcome::Closed)]
#[case::cancelled(StreamOutcome::Cancelled)]
#[case::chat_ended(StreamOutcome::ChatEnded)]
#[case::quota_exhausted(StreamOutcome::QuotaExhausted)]
#[case::rate_limited(throttled(Duration::from_secs(1)))]
#[case::locally_throttled(locally_throttled(Duration::from_secs(1)))]
#[case::unauthorized(StreamOutcome::Unauthorized)]
#[case::transport(broken())]
#[tokio::test(start_paused = true)]
async fn reports_unhealthy_before_next_page_when_stream_ends(#[case] outcome: StreamOutcome) {
    let transports = Scripted::new()
        .streams(vec![Item::Page(page("s-1", &["m-1"])), Item::End(outcome)])
        .streams(vec![Item::Page(page("s-2", &["m-2"]))]);
    let mut rig = rig();

    rig.receive(&mut supervisor(&transports)).await;

    assert_eq!(
        rig.health_and_lines()[..3],
        [HEALTHY, line("m-1"), UNHEALTHY]
    );
}

#[tokio::test(start_paused = true)]
async fn reports_healthy_again_when_stream_reopens() {
    let transports = Scripted::new()
        .streams(vec![
            Item::Page(page("s-1", &["m-1"])),
            Item::End(StreamOutcome::Closed),
        ])
        .streams(vec![Item::Page(page("s-2", &["m-2"]))]);
    let mut rig = rig();

    rig.receive(&mut supervisor(&transports)).await;

    assert_eq!(
        rig.health_and_lines(),
        [
            HEALTHY,
            line("m-1"),
            UNHEALTHY,
            HEALTHY,
            line("m-2"),
            UNHEALTHY
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn stays_healthy_on_fallback_to_polling() {
    let transports = Scripted::new()
        .streams(vec![
            Item::Page(page("s-1", &["m-1"])),
            Item::End(StreamOutcome::ProtocolNotOffered),
        ])
        .polls(page("p-1", &["m-2"]));
    let mut rig = rig();

    rig.receive(&mut supervisor(&transports)).await;

    assert_eq!(
        rig.health_and_lines(),
        [HEALTHY, line("m-1"), line("m-2"), UNHEALTHY]
    );
}

#[tokio::test(start_paused = true)]
async fn reports_nothing_when_failing_before_first_page() {
    let transports = Scripted::new().refuses(broken());
    let mut rig = rig();

    rig.receive(&mut supervisor(&transports)).await;

    assert_eq!(rig.health_and_lines(), []);
}
