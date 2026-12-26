use forge_events::{ChatReceiveHealthChanged, TypedEvent};

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Health(ChatReceiveHealth),
    Line(String),
}

type NamedOutcome = (&'static str, fn() -> StreamOutcome);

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
async fn receive_reports_healthy_before_the_first_page_lines_and_once_across_pages() {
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

#[tokio::test(start_paused = true)]
async fn every_receive_outcome_but_an_unoffered_stream_reports_unhealthy_before_the_next_page() {
    let outcomes: [NamedOutcome; 8] = [
        ("closed", || StreamOutcome::Closed),
        ("cancelled", || StreamOutcome::Cancelled),
        ("chat ended", || StreamOutcome::ChatEnded),
        ("quota exhausted", || StreamOutcome::QuotaExhausted),
        ("rate limited", || throttled(Duration::from_secs(1))),
        ("locally throttled", || {
            locally_throttled(Duration::from_secs(1))
        }),
        ("unauthorized", || StreamOutcome::Unauthorized),
        ("transport", broken),
    ];

    for (case, outcome) in outcomes {
        let transports = Scripted::new()
            .streams(vec![
                Item::Page(page("s-1", &["m-1"])),
                Item::End(outcome()),
            ])
            .streams(vec![Item::Page(page("s-2", &["m-2"]))]);
        let mut rig = rig();

        rig.receive(&mut supervisor(&transports)).await;

        assert_eq!(
            rig.health_and_lines()[..3],
            [HEALTHY, line("m-1"), UNHEALTHY],
            "{case}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_reopened_stream_reports_healthy_again_before_its_first_lines() {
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
async fn falling_back_to_polling_from_an_unoffered_stream_keeps_receive_healthy() {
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
async fn a_failed_receive_before_any_page_reports_nothing() {
    let transports = Scripted::new().refuses(broken());
    let mut rig = rig();

    rig.receive(&mut supervisor(&transports)).await;

    assert_eq!(rig.health_and_lines(), []);
}
