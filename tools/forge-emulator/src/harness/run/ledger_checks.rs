use tokio::time::Instant;

use super::http_checks::count_verdict;
use super::outcome::{EVIDENCE_LIMIT, Evidence, FailureCause, LedgerExcerpt, Verdict};
use crate::fakes::twitch::{FakeTwitch, Ledger, RecordedRequest};
use crate::harness::scenario::{RequestCount, TwitchSubscription};

const SUBSCRIPTION_PATH: &str = "/helix/eventsub/subscriptions";

pub(crate) fn holds_live_subscription(
    ledger: &Ledger,
    subscription_type: &str,
    version: Option<&str>,
) -> bool {
    ledger.subscriptions.iter().any(|subscription| {
        subscription.subscription_type == subscription_type
            && version.is_none_or(|version| subscription.version == version)
            && ledger
                .live_sessions()
                .any(|session| session.id == subscription.session_id)
    })
}

pub(crate) fn live_subscription_types(ledger: &Ledger) -> Vec<String> {
    let mut types: Vec<String> = Vec::new();
    for subscription in &ledger.subscriptions {
        let live = ledger
            .live_sessions()
            .any(|session| session.id == subscription.session_id);
        if live && !types.contains(&subscription.subscription_type) {
            types.push(subscription.subscription_type.clone());
        }
    }
    types
}

pub(crate) fn subscription_excerpt(ledger: &Ledger) -> LedgerExcerpt {
    LedgerExcerpt {
        requests: capped(
            ledger
                .requests
                .iter()
                .filter(|request| request.path == SUBSCRIPTION_PATH),
        ),
        subscriptions: ledger.subscriptions.clone(),
        sessions: ledger.sessions.clone(),
    }
}

pub(crate) async fn observe_subscription(
    fake: &FakeTwitch,
    deadline: Instant,
    expected: &TwitchSubscription,
) -> (Verdict, Evidence) {
    let remaining = deadline.saturating_duration_since(Instant::now());
    let version = expected.version.as_deref();
    let held = fake
        .wait_for("subscription", remaining, |ledger| {
            holds_live_subscription(ledger, &expected.subscription_type, version).then_some(())
        })
        .await
        .is_ok();
    let verdict = if held {
        Verdict::Passed
    } else {
        Verdict::Failed(FailureCause::NoSubscription)
    };
    (
        verdict,
        Evidence::Ledger(subscription_excerpt(&fake.ledger())),
    )
}

pub(crate) fn assess_no_unexpected_requests(ledger: &Ledger) -> (Verdict, Evidence) {
    let unexpected: Vec<&RecordedRequest> = ledger.unexpected_requests().collect();
    let verdict = if unexpected.is_empty() {
        Verdict::Passed
    } else {
        Verdict::Failed(FailureCause::UnexpectedRequests {
            count: unexpected.len(),
        })
    };
    let excerpt = LedgerExcerpt {
        requests: capped(unexpected.into_iter()),
        ..LedgerExcerpt::default()
    };
    (verdict, Evidence::Ledger(excerpt))
}

pub(crate) fn assess_request_count(
    ledger: &Ledger,
    expected: &RequestCount,
) -> (Verdict, Evidence) {
    let matching: Vec<&RecordedRequest> = ledger
        .requests
        .iter()
        .filter(|request| {
            request.path == expected.path
                && expected
                    .method
                    .as_deref()
                    .is_none_or(|method| request.method == method)
        })
        .collect();
    let observed = matching.len();
    let verdict = count_verdict(observed, expected);
    let excerpt = LedgerExcerpt {
        requests: capped(matching.into_iter()),
        ..LedgerExcerpt::default()
    };
    (verdict, Evidence::Ledger(excerpt))
}

fn capped<'a>(requests: impl Iterator<Item = &'a RecordedRequest>) -> Vec<RecordedRequest> {
    requests.take(EVIDENCE_LIMIT).cloned().collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::fakes::twitch::{CredentialCheck, RecordedSession, RecordedSubscription};
    use forge_platform_twitch::vocabulary::topics;
    use rstest::rstest;

    fn request(method: &str, path: &str, modeled: bool) -> RecordedRequest {
        RecordedRequest {
            method: method.to_owned(),
            path: path.to_owned(),
            query: Vec::new(),
            body: None,
            credentials: CredentialCheck::Accepted,
            status: if modeled { 200 } else { 404 },
            response: Value::Null,
            modeled,
        }
    }

    fn session(id: &str, live: bool) -> RecordedSession {
        RecordedSession {
            id: id.to_owned(),
            reconnected_from: None,
            connected_at: "2026-09-13T10:00:00Z".to_owned(),
            live,
        }
    }

    fn subscription(session_id: &str, subscription_type: &str) -> RecordedSubscription {
        RecordedSubscription {
            id: format!("sub-{session_id}"),
            session_id: session_id.to_owned(),
            subscription_type: subscription_type.to_owned(),
            version: "1".to_owned(),
            condition: json!({}),
            created_at: "2026-09-13T10:00:00Z".to_owned(),
        }
    }

    fn count(spec: Value) -> RequestCount {
        serde_json::from_value(spec).unwrap()
    }

    mod request_count {
        use super::*;

        fn ledger() -> Ledger {
            Ledger {
                requests: vec![
                    request("POST", SUBSCRIPTION_PATH, true),
                    request("POST", SUBSCRIPTION_PATH, true),
                    request("GET", SUBSCRIPTION_PATH, true),
                    request("POST", "/helix/eventsub/subscriptions/extra", false),
                ],
                ..Ledger::default()
            }
        }

        #[rstest]
        #[case::at_min(json!({ "method": "POST", "path": SUBSCRIPTION_PATH, "min": 2 }), true)]
        #[case::one_under_min(json!({ "method": "POST", "path": SUBSCRIPTION_PATH, "min": 3 }), false)]
        #[case::at_max(json!({ "method": "POST", "path": SUBSCRIPTION_PATH, "max": 2 }), true)]
        #[case::one_over_max(json!({ "method": "POST", "path": SUBSCRIPTION_PATH, "max": 1 }), false)]
        #[case::any_method_exact(json!({ "path": SUBSCRIPTION_PATH, "min": 3, "max": 3 }), true)]
        #[case::unseen_method_at_zero(json!({ "method": "DELETE", "path": SUBSCRIPTION_PATH, "max": 0 }), true)]
        fn verdict(#[case] spec: Value, #[case] holds: bool) {
            let (verdict, _) = assess_request_count(&ledger(), &count(spec));
            assert_eq!(verdict == Verdict::Passed, holds);
        }
    }

    mod unmodeled {
        use super::*;

        fn ledger() -> Ledger {
            Ledger {
                requests: vec![
                    request("GET", "/helix/users", true),
                    request("GET", "/helix/channels", false),
                ],
                ..Ledger::default()
            }
        }

        #[test]
        fn fails_check() {
            let (verdict, _) = assess_no_unexpected_requests(&ledger());
            assert_eq!(
                verdict,
                Verdict::Failed(FailureCause::UnexpectedRequests { count: 1 })
            );
        }

        #[test]
        fn lists_requests_as_evidence() {
            let (_, evidence) = assess_no_unexpected_requests(&ledger());
            let Evidence::Ledger(excerpt) = evidence else {
                panic!("ledger evidence expected");
            };
            let paths: Vec<&str> = excerpt.requests.iter().map(|r| r.path.as_str()).collect();
            assert_eq!(paths, ["/helix/channels"]);
        }
    }

    mod subscription {
        use super::*;

        #[rstest]
        #[case::live_any_version(topics::CHANNEL_CHAT_MESSAGE, None, true)]
        #[case::live_matching_version(topics::CHANNEL_CHAT_MESSAGE, Some("1"), true)]
        #[case::live_other_version(topics::CHANNEL_CHAT_MESSAGE, Some("2"), false)]
        #[case::closed_session(topics::CHANNEL_FOLLOW, None, false)]
        #[case::never_subscribed(topics::CHANNEL_RAID, None, false)]
        fn held(
            #[case] subscription_type: &str,
            #[case] version: Option<&str>,
            #[case] expected: bool,
        ) {
            let ledger = Ledger {
                sessions: vec![session("closed", false), session("live", true)],
                subscriptions: vec![
                    subscription("closed", topics::CHANNEL_FOLLOW),
                    subscription("live", topics::CHANNEL_CHAT_MESSAGE),
                ],
                ..Ledger::default()
            };
            assert_eq!(
                holds_live_subscription(&ledger, subscription_type, version),
                expected
            );
        }
    }

    mod live_types {
        use super::*;

        #[test]
        fn names_each_type_once() {
            let ledger = Ledger {
                subscriptions: vec![
                    subscription("live", topics::CHANNEL_CHAT_MESSAGE),
                    subscription("successor", topics::CHANNEL_CHAT_MESSAGE),
                ],
                sessions: vec![session("live", true), session("successor", true)],
                ..Ledger::default()
            };

            assert_eq!(
                live_subscription_types(&ledger),
                [topics::CHANNEL_CHAT_MESSAGE]
            );
        }

        #[test]
        fn drops_types_of_closed_sessions() {
            let ledger = Ledger {
                subscriptions: vec![
                    subscription("gone", topics::CHANNEL_RAID),
                    subscription("live", topics::CHANNEL_SUBSCRIBE),
                ],
                sessions: vec![session("gone", false), session("live", true)],
                ..Ledger::default()
            };

            assert_eq!(
                live_subscription_types(&ledger),
                [topics::CHANNEL_SUBSCRIBE]
            );
        }
    }
}
