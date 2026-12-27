#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use forge_events::{Event, EventSource};
use forge_platform_twitch::register_twitch_triggers;
use forge_registry::{TriggerKindDescriptor, TriggerRegistry};
use rstest::rstest;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const FOLLOW: &str = "twitch.channel.follow";
const RAID: &str = "twitch.channel.raid_received";

fn follow_moment_of(kind_id: &str, payload: Value) -> Option<OffsetDateTime> {
    let mut reg = TriggerRegistry::new();
    register_twitch_triggers(&mut reg).expect("the twitch triggers register");
    let descriptor: &dyn TriggerKindDescriptor = reg.get(kind_id).expect("kind is registered");
    let kind = descriptor.event_filter().kind_prefix.unwrap_or_default();
    descriptor.follow_moment(&Event::new(EventSource::Twitch, kind, payload))
}

#[test]
fn follow_reports_followed_at_instant() {
    let expected = OffsetDateTime::parse("2026-06-13T18:00:00Z", &Rfc3339).expect("fixture parses");
    let moment = follow_moment_of(FOLLOW, json!({ "followed_at": "2026-06-13T18:00:00Z" }));
    assert_eq!(moment, Some(expected));
}

#[rstest]
#[case::missing(json!({}))]
#[case::null(json!({ "followed_at": null }))]
#[case::number(json!({ "followed_at": 1_781_373_600 }))]
#[case::bool(json!({ "followed_at": true }))]
#[case::array(json!({ "followed_at": ["2026-06-13T18:00:00Z"] }))]
fn follow_reports_none_without_text_followed_at(#[case] payload: Value) {
    assert_eq!(follow_moment_of(FOLLOW, payload), None);
}

#[test]
fn other_kind_reports_none_despite_followed_at() {
    let moment = follow_moment_of(RAID, json!({ "followed_at": "2026-06-13T18:00:00Z" }));
    assert_eq!(moment, None);
}
