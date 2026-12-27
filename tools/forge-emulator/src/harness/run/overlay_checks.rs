use std::collections::BTreeMap;

use serde_json::Value;
use tokio::time::Instant;

use super::outcome::{
    EVIDENCE_LIMIT, Evidence, FailureCause, OverlayEvidence, ReceivedContent, RunClock, Verdict,
};
use crate::harness::overlay::{OverlayPage, ReceivedFrame};
use crate::harness::scenario::OverlayContent;

const FRAME_KEY: &str = "frame";
const CONTENT_FRAME: &str = "content";
const CONTENT_KEY: &str = "content";
const DURATION_KEY: &str = "durationMs";
const TAG_KEY: &str = "type";
const TAGGED_VALUE_KEY: &str = "value";
const POINTER_SEPARATOR: char = '/';

pub(crate) async fn observe_overlay_content(
    page: &OverlayPage,
    from: usize,
    deadline: Instant,
    expected: &OverlayContent,
    clock: RunClock,
) -> (Verdict, Evidence) {
    page.wait_until(deadline, |frames| {
        has_passing_frame(frames.get(from..).unwrap_or_default(), &expected.values.0)
    })
    .await;

    let frames = page.read(|frames| collect(frames.get(from..).unwrap_or_default(), clock));
    let (verdict, evidence) = verdict_for(&expected.overlay, frames, &expected.values.0);
    match (verdict, page.closure()) {
        (Verdict::Failed(FailureCause::NoOverlayContent { .. }), Some(reason)) => (
            Verdict::Failed(FailureCause::PageClosed { reason }),
            evidence,
        ),
        (verdict, _) => (verdict, evidence),
    }
}

pub(crate) fn verdict_for(
    overlay: &str,
    frames: Vec<ReceivedContent>,
    expected: &BTreeMap<String, String>,
) -> (Verdict, Evidence) {
    let matched = frames.iter().find(|frame| passes(&frame.content, expected));
    let evidence = |mismatched: Vec<String>, tagged: Vec<String>, frames: Vec<ReceivedContent>| {
        Evidence::Overlay(OverlayEvidence {
            overlay: overlay.to_owned(),
            frames,
            mismatched,
            tagged,
        })
    };
    if matched.is_some() {
        return (
            Verdict::Passed,
            evidence(Vec::new(), Vec::new(), listed(frames)),
        );
    }

    let closest = frames
        .iter()
        .min_by_key(|frame| mismatched_keys(&frame.content, expected).len());
    let (mismatched, tagged) = closest.map_or_else(
        || (Vec::new(), Vec::new()),
        |frame| {
            (
                mismatched_keys(&frame.content, expected),
                tagged_pointers(&frame.content),
            )
        },
    );
    let observed = frames.len();
    let cause = if tagged.is_empty() {
        FailureCause::NoOverlayContent { observed }
    } else {
        FailureCause::TaggedOverlayValue {
            pointers: tagged.clone(),
        }
    };
    (
        Verdict::Failed(cause),
        evidence(mismatched, tagged, listed(frames)),
    )
}

fn listed(mut frames: Vec<ReceivedContent>) -> Vec<ReceivedContent> {
    frames.truncate(EVIDENCE_LIMIT);
    frames
}

fn collect(frames: &[ReceivedFrame], clock: RunClock) -> Vec<ReceivedContent> {
    frames
        .iter()
        .filter_map(|frame| {
            content_of(frame).map(|content| ReceivedContent {
                arrived_ms: clock.millis(frame.arrived),
                content: content.clone(),
                duration_ms: frame.raw.get(DURATION_KEY).and_then(Value::as_u64),
            })
        })
        .collect()
}

fn content_of(frame: &ReceivedFrame) -> Option<&Value> {
    (frame.raw.get(FRAME_KEY).and_then(Value::as_str) == Some(CONTENT_FRAME))
        .then(|| frame.raw.get(CONTENT_KEY))
        .flatten()
}

fn has_passing_frame(frames: &[ReceivedFrame], expected: &BTreeMap<String, String>) -> bool {
    frames
        .iter()
        .filter_map(content_of)
        .any(|content| passes(content, expected))
}

fn passes(content: &Value, expected: &BTreeMap<String, String>) -> bool {
    mismatched_keys(content, expected).is_empty() && tagged_pointers(content).is_empty()
}

pub(crate) fn mismatched_keys(content: &Value, expected: &BTreeMap<String, String>) -> Vec<String> {
    expected
        .iter()
        .filter(|(key, text)| content.get(key.as_str()) != Some(&Value::String((*text).clone())))
        .map(|(key, _)| key.clone())
        .collect()
}

pub(crate) fn tagged_pointers(content: &Value) -> Vec<String> {
    let mut found = Vec::new();
    walk(content, &mut String::new(), &mut found);
    found
}

fn walk(value: &Value, pointer: &mut String, found: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            if fields.contains_key(TAG_KEY) && fields.contains_key(TAGGED_VALUE_KEY) {
                found.push(if pointer.is_empty() {
                    POINTER_SEPARATOR.to_string()
                } else {
                    pointer.clone()
                });
                return;
            }
            for (key, field) in fields {
                descend(pointer, &escaped(key), field, found);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                descend(pointer, &index.to_string(), item, found);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn descend(pointer: &mut String, segment: &str, value: &Value, found: &mut Vec<String>) {
    let restore = pointer.len();
    pointer.push(POINTER_SEPARATOR);
    pointer.push_str(segment);
    walk(value, pointer, found);
    pointer.truncate(restore);
}

fn escaped(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use rstest::rstest;

    fn expected(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn frame(content: Value) -> ReceivedContent {
        ReceivedContent {
            arrived_ms: 0,
            content,
            duration_ms: None,
        }
    }

    fn overlay_evidence(evidence: Evidence) -> OverlayEvidence {
        let Evidence::Overlay(overlay) = evidence else {
            panic!("expected overlay evidence");
        };
        overlay
    }

    mod content {
        use super::*;

        #[test]
        fn passes_on_plain_frame_with_expected_values() {
            let (verdict, _) = verdict_for(
                "Alert Box",
                vec![frame(
                    json!({ "headline": "alice raised an alert", "subline": "via !alert" }),
                )],
                &expected(&[
                    ("headline", "alice raised an alert"),
                    ("subline", "via !alert"),
                ]),
            );

            assert_eq!(verdict, Verdict::Passed);
        }

        fn tagged_alert_frame() -> ReceivedContent {
            frame(json!({
                "headline": { "type": "string", "value": "alice raised an alert" },
                "subline": { "type": "string", "value": "via !alert" },
            }))
        }

        #[rstest]
        #[case::expected_key_tagged(
            tagged_alert_frame(),
            "headline",
            "alice raised an alert",
            &["/headline", "/subline"]
        )]
        #[case::other_key_tagged(
            frame(json!({ "label": "Sub goal", "value": { "type": "int", "value": 42 } })),
            "label",
            "Sub goal",
            &["/value"]
        )]
        fn fails_as_tagged(
            #[case] received: ReceivedContent,
            #[case] key: &str,
            #[case] value: &str,
            #[case] tagged: &[&str],
        ) {
            let (verdict, _) = verdict_for("Overlay", vec![received], &expected(&[(key, value)]));

            let pointers: Vec<String> = tagged.iter().map(|p| (*p).to_owned()).collect();
            assert_eq!(
                verdict,
                Verdict::Failed(FailureCause::TaggedOverlayValue { pointers })
            );
        }

        #[test]
        fn reports_raw_tagged_frame() {
            let (_, evidence) = verdict_for(
                "Alert Box",
                vec![tagged_alert_frame()],
                &expected(&[("headline", "alice raised an alert")]),
            );

            assert_eq!(
                overlay_evidence(evidence).frames[0].content["headline"]["value"],
                json!("alice raised an alert")
            );
        }

        #[rstest]
        #[case::missing(json!({}))]
        #[case::non_string(json!({ "headline": 42 }))]
        #[case::other_text(json!({ "headline": "other wording" }))]
        fn reports_differing_key(#[case] content: Value) {
            assert_eq!(
                mismatched_keys(&content, &expected(&[("headline", "expected")])),
                ["headline".to_owned()]
            );
        }

        #[test]
        fn reports_no_key_for_pinned_value() {
            let content = json!({ "headline": "expected" });
            assert!(mismatched_keys(&content, &expected(&[("headline", "expected")])).is_empty());
        }

        #[test]
        fn reports_zero_observed_without_frames() {
            let (verdict, _) =
                verdict_for("Alert Box", Vec::new(), &expected(&[("headline", "x")]));

            assert_eq!(
                verdict,
                Verdict::Failed(FailureCause::NoOverlayContent { observed: 0 })
            );
        }

        #[test]
        fn names_watched_overlay_without_frames() {
            let (_, evidence) =
                verdict_for("Alert Box", Vec::new(), &expected(&[("headline", "x")]));

            let overlay = overlay_evidence(evidence);
            assert_eq!(
                (overlay.overlay.as_str(), overlay.frames.len()),
                ("Alert Box", 0)
            );
        }

        fn near_miss_evidence() -> OverlayEvidence {
            let (_, evidence) = verdict_for(
                "Alert Box",
                vec![
                    frame(json!({ "headline": "wrong", "subline": "wrong" })),
                    frame(json!({ "headline": "right", "subline": "wrong" })),
                ],
                &expected(&[("headline", "right"), ("subline", "right")]),
            );
            overlay_evidence(evidence)
        }

        #[test]
        fn reports_differences_of_closest_frame() {
            assert_eq!(near_miss_evidence().mismatched, ["subline".to_owned()]);
        }

        #[test]
        fn reports_every_frame_in_window() {
            assert_eq!(near_miss_evidence().frames.len(), 2);
        }
    }

    mod passing_frame {
        use super::*;

        fn received(content: Value) -> ReceivedFrame {
            ReceivedFrame {
                arrived: Instant::now(),
                raw: json!({ "frame": "content", "content": content }),
            }
        }

        fn tagged() -> ReceivedFrame {
            received(json!({
                "label": "Sub goal",
                "value": { "type": "int", "value": 42 },
            }))
        }

        #[test]
        fn is_absent_for_tagged_frame_alone() {
            let wanted = expected(&[("label", "Sub goal")]);
            assert!(!has_passing_frame(&[tagged()], &wanted));
        }

        #[test]
        fn is_found_in_clean_frame_after_tagged_one() {
            let wanted = expected(&[("label", "Sub goal")]);
            let clean = received(json!({ "label": "Sub goal", "value": 42 }));
            assert!(has_passing_frame(&[tagged(), clean], &wanted));
        }
    }

    mod tagged {
        use super::*;

        #[rstest]
        #[case::array_element(json!({ "items": [{ "type": "int", "value": 1 }] }), "/items/0")]
        #[case::key_with_pointer_separator(json!({ "a/b": { "type": "bool", "value": true } }), "/a~1b")]
        fn found_at_depth(#[case] content: Value, #[case] pointer: &str) {
            assert_eq!(tagged_pointers(&content), [pointer.to_owned()]);
        }

        #[rstest]
        #[case::one_tag_key(json!({ "headline": "type and value", "meta": { "type": "note" } }))]
        #[case::plain_strings(json!({ "headline": "plain" }))]
        fn absent_in_plain_object(#[case] content: Value) {
            assert!(tagged_pointers(&content).is_empty());
        }
    }
}
