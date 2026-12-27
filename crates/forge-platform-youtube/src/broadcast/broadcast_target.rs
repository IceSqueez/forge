use forge_net::GatewayRequest;
use forge_types::Secret;
use jiff::Timestamp;

use crate::api::data_api::{YouTubeDataApi, malformed};
use crate::api::quota_state::BROADCAST_COST;
use crate::broadcast::broadcast_lookup::{BROADCASTS_PATH, LookupFailure};

const UPCOMING_PAGE_SIZE: &str = "50";

pub(crate) async fn fetch_earliest_upcoming_id(
    api: &YouTubeDataApi,
    token: &str,
) -> Result<Option<String>, LookupFailure> {
    let request = GatewayRequest::get(BROADCASTS_PATH)
        .label(BROADCASTS_PATH)
        .bearer(Secret::new(token))
        .query("part", "snippet")
        .query("broadcastStatus", "upcoming")
        .query("maxResults", UPCOMING_PAGE_SIZE);
    let body: serde_json::Value = api
        .send(BROADCAST_COST, request)
        .await
        .map_err(LookupFailure::Api)?
        .json()
        .map_err(|error| LookupFailure::Malformed(malformed(error)))?;
    Ok(earliest_scheduled_id(&body))
}

fn earliest_scheduled_id(body: &serde_json::Value) -> Option<String> {
    body.get("items")?
        .as_array()?
        .iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_str()?;
            let start = item
                .get("snippet")?
                .get("scheduledStartTime")?
                .as_str()?
                .parse::<Timestamp>()
                .ok()?;
            Some((start, id))
        })
        .min_by_key(|(start, _)| *start)
        .map(|(_, id)| id.to_owned())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::*;

    fn scheduled(id: &str, start: &str) -> Value {
        json!({ "id": id, "snippet": { "scheduledStartTime": start } })
    }

    fn listing(items: Vec<Value>) -> Value {
        json!({ "items": items })
    }

    mod earliest_scheduled_id {
        use super::*;

        #[test]
        fn picks_soonest_start_regardless_of_order() {
            let body = listing(vec![
                scheduled("late", "2026-11-20T18:00:00Z"),
                scheduled("soonest", "2026-11-08T18:00:00Z"),
                scheduled("middle", "2026-11-12T18:00:00Z"),
            ]);

            assert_eq!(earliest_scheduled_id(&body).as_deref(), Some("soonest"));
        }

        #[test]
        fn compares_starts_as_instants() {
            let body = listing(vec![
                scheduled("nine_utc", "2026-11-08T09:00:00Z"),
                scheduled("eight_utc", "2026-11-08T10:00:00+02:00"),
            ]);

            assert_eq!(earliest_scheduled_id(&body).as_deref(), Some("eight_utc"));
        }

        #[rstest]
        #[case::no_snippet(json!({ "id": "bad" }))]
        #[case::no_start(json!({ "id": "bad", "snippet": { "title": "t" } }))]
        #[case::unparseable_start(scheduled("bad", "tomorrow evening"))]
        #[case::empty_start(scheduled("bad", ""))]
        #[case::numeric_start(json!({ "id": "bad", "snippet": { "scheduledStartTime": 0 } }))]
        #[case::no_id(json!({ "snippet": { "scheduledStartTime": "2026-11-01T00:00:00Z" } }))]
        fn skips_unreadable_item(#[case] unreadable: Value) {
            let body = listing(vec![unreadable, scheduled("good", "2026-11-09T18:00:00Z")]);

            assert_eq!(earliest_scheduled_id(&body).as_deref(), Some("good"));
        }

        #[rstest]
        #[case::no_items_key(json!({}))]
        #[case::items_not_list(json!({ "items": {} }))]
        #[case::empty_items(listing(vec![]))]
        #[case::only_unscheduled(listing(vec![json!({ "id": "x" })]))]
        fn is_none_when_no_item_is_scheduled(#[case] body: Value) {
            assert_eq!(earliest_scheduled_id(&body), None);
        }
    }
}
