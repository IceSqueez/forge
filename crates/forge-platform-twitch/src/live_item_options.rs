use std::collections::BTreeMap;

use async_trait::async_trait;
use forge_platform_core::{
    BuiltinOptionSource, CollectionFailure, CollectionOutcome, CollectionRevisions, OptionEntry,
    OptionHint, OptionListId, OptionListMetadata, QuickActionFieldValue, SectionIcon,
};
use serde_json::Value;

use crate::builtin::TwitchIntegrationBundle;
use crate::custom_rewards::{
    SKIP_REQUEST_QUEUE_KEY, list_request, unfulfilled_redemptions_request,
};
use crate::helix_envelope::rows;
use crate::lifecycle::{STATUS_ACTIVE, STATUS_LOCKED, polls_request, predictions_request};
use crate::vocabulary::option_lists::{
    ACTIVE_POLL_LIST, LOCKABLE_PREDICTION_LIST, OPEN_PREDICTION_LIST, PREDICTION_OUTCOME_LIST,
    QUEUED_REWARD_LIST, UNFULFILLED_REDEMPTION_LIST,
};
use crate::vocabulary::{config_keys, messages};

const ID_FIELD: &str = "id";
const TITLE_FIELD: &str = "title";
const STATUS_FIELD: &str = "status";
const OUTCOMES_FIELD: &str = "outcomes";
const USER_NAME_FIELD: &str = "user_name";
const USER_INPUT_FIELD: &str = "user_input";

const HINT_ACTIVE: &str = "option_hint_active";
const HINT_LOCKED: &str = "option_hint_locked";

const POLL_ICON: &str = "chart-bar";
const PREDICTION_ICON: &str = "crystal-ball";
const OUTCOME_ICON: &str = "trophy";
const REWARD_ICON: &str = "diamond";
const REDEMPTION_ICON: &str = "user-check";

const ACTIVE_STATUSES: &[&str] = &[STATUS_ACTIVE];
const OPEN_STATUSES: &[&str] = &[STATUS_ACTIVE, STATUS_LOCKED];

fn text<'a>(row: &'a Value, field: &str) -> &'a str {
    row[field].as_str().unwrap_or_default()
}

fn titled_entry(row: &Value, icon: &str) -> Option<OptionEntry> {
    let id = text(row, ID_FIELD);
    (!id.is_empty())
        .then(|| OptionEntry::new(id, text(row, TITLE_FIELD)).with_icon(SectionIcon::new(icon)))
}

fn has_status(row: &Value, statuses: &[&str]) -> bool {
    statuses.contains(&text(row, STATUS_FIELD))
}

fn with_sole_preselected(mut entries: Vec<OptionEntry>) -> Vec<OptionEntry> {
    if let [only] = entries.as_mut_slice() {
        only.current = true;
    }
    entries
}

fn prediction_entry(row: &Value) -> Option<OptionEntry> {
    let hint = if text(row, STATUS_FIELD) == STATUS_LOCKED {
        HINT_LOCKED
    } else {
        HINT_ACTIVE
    };
    titled_entry(row, PREDICTION_ICON).map(|entry| entry.with_hint(OptionHint::new(hint)))
}

fn redemption_entry(row: &Value) -> Option<OptionEntry> {
    let id = text(row, ID_FIELD);
    if id.is_empty() {
        return None;
    }
    let viewer = text(row, USER_NAME_FIELD);
    let label = match text(row, USER_INPUT_FIELD) {
        "" => viewer.to_owned(),
        input => format!("{viewer}: {input}"),
    };
    Some(OptionEntry::new(id, label).with_icon(SectionIcon::new(REDEMPTION_ICON)))
}

fn selected_id<'a>(
    values: &'a BTreeMap<String, QuickActionFieldValue>,
    key: &str,
) -> Option<&'a str> {
    match values.get(key) {
        Some(QuickActionFieldValue::Text(id)) if !id.is_empty() => Some(id),
        _ => None,
    }
}

impl TwitchIntegrationBundle {
    async fn active_poll_entries(
        &self,
        broadcaster_id: &str,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        let body = self.listing_call(polls_request(broadcaster_id)).await?;
        Ok(with_sole_preselected(
            rows(&body)
                .filter(|row| has_status(row, ACTIVE_STATUSES))
                .filter_map(|row| titled_entry(row, POLL_ICON))
                .collect(),
        ))
    }

    async fn prediction_entries(
        &self,
        broadcaster_id: &str,
        statuses: &[&str],
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        let body = self
            .listing_call(predictions_request(broadcaster_id))
            .await?;
        Ok(with_sole_preselected(
            rows(&body)
                .filter(|row| has_status(row, statuses))
                .filter_map(prediction_entry)
                .collect(),
        ))
    }

    async fn outcome_entries(
        &self,
        broadcaster_id: &str,
        prediction_id: Option<&str>,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        let Some(prediction_id) = prediction_id else {
            return Ok(Vec::new());
        };
        let body = self
            .listing_call(predictions_request(broadcaster_id))
            .await?;
        Ok(rows(&body)
            .find(|row| text(row, ID_FIELD) == prediction_id)
            .and_then(|row| row[OUTCOMES_FIELD].as_array())
            .into_iter()
            .flatten()
            .filter_map(|outcome| titled_entry(outcome, OUTCOME_ICON))
            .collect())
    }

    async fn queued_reward_entries(
        &self,
        broadcaster_id: &str,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        let manageable = self
            .listing_call(list_request(broadcaster_id, true))
            .await?;
        Ok(with_sole_preselected(
            rows(&manageable)
                .filter(|reward| !reward[SKIP_REQUEST_QUEUE_KEY].as_bool().unwrap_or_default())
                .filter_map(|reward| titled_entry(reward, REWARD_ICON))
                .collect(),
        ))
    }

    async fn redemption_entries(
        &self,
        broadcaster_id: &str,
        reward_id: Option<&str>,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        let Some(reward_id) = reward_id else {
            return Ok(Vec::new());
        };
        let body = self
            .listing_call(unfulfilled_redemptions_request(broadcaster_id, reward_id))
            .await?;
        Ok(rows(&body).filter_map(redemption_entry).collect())
    }
}

#[async_trait]
impl BuiltinOptionSource for TwitchIntegrationBundle {
    fn option_lists(&self) -> Vec<OptionListMetadata> {
        vec![
            OptionListMetadata::new(OptionListId::new(ACTIVE_POLL_LIST)),
            OptionListMetadata::new(OptionListId::new(LOCKABLE_PREDICTION_LIST)),
            OptionListMetadata::new(OptionListId::new(OPEN_PREDICTION_LIST)),
            OptionListMetadata::new(OptionListId::new(PREDICTION_OUTCOME_LIST))
                .depending_on(config_keys::PREDICTION_ID),
            OptionListMetadata::new(OptionListId::new(QUEUED_REWARD_LIST)),
            OptionListMetadata::new(OptionListId::new(UNFULFILLED_REDEMPTION_LIST))
                .depending_on(config_keys::REWARD_ID),
        ]
    }

    fn revisions(&self) -> CollectionRevisions {
        self.lifecycle().live_item_revisions()
    }

    async fn resolve(
        &self,
        list: &OptionListId,
        depends_on_values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        let broadcaster_id = self.broadcaster_id();
        match list.as_str() {
            ACTIVE_POLL_LIST => self.active_poll_entries(broadcaster_id).await,
            LOCKABLE_PREDICTION_LIST => {
                self.prediction_entries(broadcaster_id, ACTIVE_STATUSES)
                    .await
            }
            OPEN_PREDICTION_LIST => self.prediction_entries(broadcaster_id, OPEN_STATUSES).await,
            PREDICTION_OUTCOME_LIST => {
                let prediction_id = selected_id(depends_on_values, config_keys::PREDICTION_ID);
                self.outcome_entries(broadcaster_id, prediction_id).await
            }
            QUEUED_REWARD_LIST => self.queued_reward_entries(broadcaster_id).await,
            UNFULFILLED_REDEMPTION_LIST => {
                let reward_id = selected_id(depends_on_values, config_keys::REWARD_ID);
                self.redemption_entries(broadcaster_id, reward_id).await
            }
            unknown => Err(CollectionFailure::InvalidInput {
                field: None,
                message: messages::unknown_option_list(unknown),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;
    use crate::account::identity::BroadcasterTier;
    use crate::chat::ChatSessionState;
    use crate::custom_rewards::{CUSTOM_REWARD_REDEMPTIONS_PATH, CUSTOM_REWARDS_PATH};
    use crate::error::TwitchError;
    use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
    use crate::test_support::{MockCreds, MockTransport, SELF_USER_ID};
    use rstest::rstest;

    type Reply = Result<Value, TwitchError>;

    fn bundle_answering(
        replies: Vec<Reply>,
        broadcaster_id: &str,
    ) -> (Arc<MockTransport>, Arc<TwitchIntegrationBundle>) {
        let transport = Arc::new(MockTransport::returning_sequence(replies));
        let bundle = TwitchIntegrationBundle::for_test(crate::test_support::TestBundle {
            state: ChatSessionState::Connected,
            creds: Arc::new(MockCreds::with_identity()),
            tier: BroadcasterTier::Affiliate,
            transport: Arc::clone(&transport) as Arc<dyn HelixTransport>,
            broadcaster_id: broadcaster_id.to_owned(),
            ..crate::test_support::TestBundle::default()
        });
        (transport, bundle)
    }

    fn rows_of(rows: Vec<Value>) -> Reply {
        Ok(json!({ "data": rows }))
    }

    fn status_row(status: &str) -> Value {
        json!({ "id": status.to_lowercase(), "title": status, "status": status })
    }

    fn chose(key: &str, id: &str) -> BTreeMap<String, QuickActionFieldValue> {
        BTreeMap::from([(key.to_owned(), QuickActionFieldValue::Text(id.to_owned()))])
    }

    fn nothing_chosen() -> BTreeMap<String, QuickActionFieldValue> {
        BTreeMap::new()
    }

    async fn resolved(
        bundle: &TwitchIntegrationBundle,
        list: &str,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        bundle.resolve(&OptionListId::new(list), values).await
    }

    fn ids(entries: &[OptionEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.value.as_str()).collect()
    }

    fn preselected(entries: &[OptionEntry]) -> Vec<&str> {
        entries
            .iter()
            .filter(|entry| entry.current)
            .map(|entry| entry.value.as_str())
            .collect()
    }

    fn query_of(request: &HelixRequest) -> Vec<(&str, &str)> {
        let mut query: Vec<(&str, &str)> = request
            .query
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        query.sort_unstable();
        query
    }

    fn poll_rows() -> Vec<Value> {
        [
            "ACTIVE",
            "COMPLETED",
            "TERMINATED",
            "ARCHIVED",
            "MODERATED",
            "INVALID",
        ]
        .iter()
        .map(|status| status_row(status))
        .collect()
    }

    fn prediction_rows() -> Vec<Value> {
        ["ACTIVE", "LOCKED", "RESOLVED", "CANCELED"]
            .iter()
            .map(|status| status_row(status))
            .collect()
    }

    fn reward(id: &str, skips: bool) -> Value {
        json!({ "id": id, "title": id, SKIP_REQUEST_QUEUE_KEY: skips })
    }

    mod resolve {
        use super::*;

        #[rstest]
        #[case::active_poll(ACTIVE_POLL_LIST, poll_rows(), vec!["active"])]
        #[case::lockable_prediction(LOCKABLE_PREDICTION_LIST, prediction_rows(), vec!["active"])]
        #[case::open_prediction(OPEN_PREDICTION_LIST, prediction_rows(), vec!["active", "locked"])]
        #[tokio::test]
        async fn offers_only_statuses_list_action_can_act_on(
            #[case] list: &str,
            #[case] rows: Vec<Value>,
            #[case] expected: Vec<&str>,
        ) {
            let (_, bundle) = bundle_answering(vec![rows_of(rows)], SELF_USER_ID);

            let entries = resolved(&bundle, list, &nothing_chosen()).await.unwrap();

            assert_eq!(ids(&entries), expected);
        }

        #[tokio::test]
        async fn open_prediction_hints_locked_apart_from_active() {
            let (_, bundle) = bundle_answering(
                vec![rows_of(vec![status_row("ACTIVE"), status_row("LOCKED")])],
                SELF_USER_ID,
            );

            let entries = resolved(&bundle, OPEN_PREDICTION_LIST, &nothing_chosen())
                .await
                .unwrap();

            assert_eq!(
                entries
                    .iter()
                    .map(|entry| entry.hint.as_ref().map(|hint| hint.key))
                    .collect::<Vec<_>>(),
                vec![Some(HINT_ACTIVE), Some(HINT_LOCKED)]
            );
        }

        #[rstest]
        #[case::sole_active_poll(ACTIVE_POLL_LIST, vec![status_row("ACTIVE"), status_row("COMPLETED")], vec!["active"])]
        #[case::two_active_polls(ACTIVE_POLL_LIST, vec![json!({ "id": "a", "status": "ACTIVE" }), json!({ "id": "b", "status": "ACTIVE" })], vec![])]
        #[case::sole_lockable_prediction(LOCKABLE_PREDICTION_LIST, vec![status_row("ACTIVE"), status_row("LOCKED")], vec!["active"])]
        #[case::two_open_predictions(OPEN_PREDICTION_LIST, vec![status_row("ACTIVE"), status_row("LOCKED")], vec![])]
        #[case::sole_queued_reward(QUEUED_REWARD_LIST, vec![reward("queued", false), reward("instant", true)], vec!["queued"])]
        #[case::two_queued_rewards(QUEUED_REWARD_LIST, vec![reward("a", false), reward("b", false)], vec![])]
        #[tokio::test]
        async fn preselects_only_sole_surviving_item(
            #[case] list: &str,
            #[case] rows: Vec<Value>,
            #[case] expected: Vec<&str>,
        ) {
            let (_, bundle) = bundle_answering(vec![rows_of(rows)], SELF_USER_ID);

            let entries = resolved(&bundle, list, &nothing_chosen()).await.unwrap();

            assert_eq!(preselected(&entries), expected);
        }

        #[rstest]
        #[case::outcome(
            PREDICTION_OUTCOME_LIST,
            json!({ "id": "p1", "outcomes": [{ "id": "o1", "title": "Yes" }] }),
            chose(config_keys::PREDICTION_ID, "p1")
        )]
        #[case::redemption(
            UNFULFILLED_REDEMPTION_LIST,
            json!({ "id": "r1", "user_name": "Nova" }),
            chose(config_keys::REWARD_ID, "reward-1")
        )]
        #[tokio::test]
        async fn sole_dependent_item_waits_for_explicit_choice(
            #[case] list: &str,
            #[case] row: Value,
            #[case] values: BTreeMap<String, QuickActionFieldValue>,
        ) {
            let (_, bundle) = bundle_answering(vec![rows_of(vec![row])], SELF_USER_ID);

            let entries = resolved(&bundle, list, &values).await.unwrap();

            assert_eq!((entries.len(), preselected(&entries).len()), (1, 0));
        }

        #[rstest]
        #[case::outcome_nothing_chosen(PREDICTION_OUTCOME_LIST, nothing_chosen())]
        #[case::outcome_blank_choice(
            PREDICTION_OUTCOME_LIST,
            chose(config_keys::PREDICTION_ID, "")
        )]
        #[case::outcome_non_text_choice(PREDICTION_OUTCOME_LIST, BTreeMap::from([(config_keys::PREDICTION_ID.to_owned(), QuickActionFieldValue::Toggle(true))]))]
        #[case::redemption_nothing_chosen(UNFULFILLED_REDEMPTION_LIST, nothing_chosen())]
        #[case::redemption_blank_choice(
            UNFULFILLED_REDEMPTION_LIST,
            chose(config_keys::REWARD_ID, "")
        )]
        #[case::redemption_non_text_choice(UNFULFILLED_REDEMPTION_LIST, BTreeMap::from([(config_keys::REWARD_ID.to_owned(), QuickActionFieldValue::Toggle(true))]))]
        #[tokio::test]
        async fn dependent_list_without_chosen_parent_stays_empty_without_helix_call(
            #[case] list: &str,
            #[case] values: BTreeMap<String, QuickActionFieldValue>,
        ) {
            let (transport, bundle) = bundle_answering(Vec::new(), SELF_USER_ID);

            let entries = resolved(&bundle, list, &values).await.unwrap();

            assert_eq!((entries.len(), transport.call_count()), (0, 0));
        }

        #[tokio::test]
        async fn offers_outcomes_of_chosen_prediction_only() {
            let (_, bundle) = bundle_answering(
                vec![rows_of(vec![
                    json!({ "id": "other", "outcomes": [{ "id": "x", "title": "No" }] }),
                    json!({ "id": "chosen", "outcomes": [
                        { "id": "o1", "title": "Blue" },
                        { "id": "o2", "title": "Pink" },
                    ] }),
                ])],
                SELF_USER_ID,
            );

            let entries = resolved(
                &bundle,
                PREDICTION_OUTCOME_LIST,
                &chose(config_keys::PREDICTION_ID, "chosen"),
            )
            .await
            .unwrap();

            assert_eq!(ids(&entries), vec!["o1", "o2"]);
        }

        #[rstest]
        #[case::no_predictions(vec![])]
        #[case::prediction_vanished(vec![status_row("ACTIVE")])]
        #[case::outcomes_missing(vec![json!({ "id": "chosen" })])]
        #[case::outcomes_corrupt(vec![json!({ "id": "chosen", "outcomes": "corrupt" })])]
        #[tokio::test]
        async fn offers_no_outcomes_without_chosen_prediction_outcomes(#[case] rows: Vec<Value>) {
            let (_, bundle) = bundle_answering(vec![rows_of(rows)], SELF_USER_ID);

            let entries = resolved(
                &bundle,
                PREDICTION_OUTCOME_LIST,
                &chose(config_keys::PREDICTION_ID, "chosen"),
            )
            .await
            .unwrap();

            assert!(entries.is_empty());
        }

        #[tokio::test]
        async fn hides_rewards_skipping_request_queue() {
            let (_, bundle) = bundle_answering(
                vec![rows_of(vec![
                    json!({ "id": "queued", SKIP_REQUEST_QUEUE_KEY: false }),
                    json!({ "id": "instant", SKIP_REQUEST_QUEUE_KEY: true }),
                    json!({ "id": "unstated" }),
                ])],
                SELF_USER_ID,
            );

            let entries = resolved(&bundle, QUEUED_REWARD_LIST, &nothing_chosen())
                .await
                .unwrap();

            assert_eq!(ids(&entries), vec!["queued", "unstated"]);
        }

        #[tokio::test]
        async fn reward_list_sends_single_manageable_rewards_request() {
            let (transport, bundle) =
                bundle_answering(vec![rows_of(vec![json!({ "id": "queued" })])], SELF_USER_ID);

            resolved(&bundle, QUEUED_REWARD_LIST, &nothing_chosen())
                .await
                .unwrap();

            let request = transport.last_request();
            assert_eq!(
                (
                    transport.call_count(),
                    request.method,
                    request.path,
                    query_of(&request),
                ),
                (
                    1,
                    HelixMethod::Get,
                    CUSTOM_REWARDS_PATH,
                    vec![
                        ("broadcaster_id", SELF_USER_ID),
                        ("only_manageable_rewards", "true"),
                    ],
                )
            );
        }

        #[tokio::test]
        async fn redemption_list_reads_redemptions_of_chosen_reward() {
            let (transport, bundle) = bundle_answering(vec![rows_of(Vec::new())], SELF_USER_ID);

            resolved(
                &bundle,
                UNFULFILLED_REDEMPTION_LIST,
                &chose(config_keys::REWARD_ID, "reward-7"),
            )
            .await
            .unwrap();

            let request = transport.last_request();
            assert_eq!(
                (
                    transport.call_count(),
                    request.path,
                    query_of(&request)
                        .into_iter()
                        .find(|(key, _)| *key == "reward_id"),
                ),
                (
                    1,
                    CUSTOM_REWARD_REDEMPTIONS_PATH,
                    Some(("reward_id", "reward-7")),
                )
            );
        }

        #[tokio::test]
        async fn labels_redemption_by_viewer_with_input() {
            let (_, bundle) = bundle_answering(
                vec![rows_of(vec![
                    json!({ "id": "r1", "user_name": "Nova", "user_input": "play <b>%song%</b>" }),
                    json!({ "id": "r2", "user_name": "Вітер", "user_input": "" }),
                    json!({ "id": "r3", "user_name": "Mira" }),
                ])],
                SELF_USER_ID,
            );

            let entries = resolved(
                &bundle,
                UNFULFILLED_REDEMPTION_LIST,
                &chose(config_keys::REWARD_ID, "reward-1"),
            )
            .await
            .unwrap();

            assert_eq!(
                entries
                    .iter()
                    .map(|entry| entry.label.as_str())
                    .collect::<Vec<_>>(),
                vec!["Nova: play <b>%song%</b>", "Вітер", "Mira"]
            );
        }

        #[rstest]
        #[case::poll(ACTIVE_POLL_LIST, json!({ "title": "t", "status": "ACTIVE" }), nothing_chosen())]
        #[case::prediction(OPEN_PREDICTION_LIST, json!({ "id": "", "title": "t", "status": "LOCKED" }), nothing_chosen())]
        #[case::reward(QUEUED_REWARD_LIST, json!({ "id": 7 }), nothing_chosen())]
        #[case::outcome(PREDICTION_OUTCOME_LIST, json!({ "id": "p", "outcomes": [{ "title": "t" }] }), chose(config_keys::PREDICTION_ID, "p"))]
        #[case::redemption(UNFULFILLED_REDEMPTION_LIST, json!({ "user_name": "Nova" }), chose(config_keys::REWARD_ID, "reward-1"))]
        #[tokio::test]
        async fn never_offers_row_without_id(
            #[case] list: &str,
            #[case] row: Value,
            #[case] values: BTreeMap<String, QuickActionFieldValue>,
        ) {
            let (_, bundle) = bundle_answering(vec![rows_of(vec![row])], SELF_USER_ID);

            let entries = resolved(&bundle, list, &values).await.unwrap();

            assert!(entries.is_empty());
        }

        #[rstest]
        #[case::active_poll(ACTIVE_POLL_LIST, nothing_chosen())]
        #[case::lockable_prediction(LOCKABLE_PREDICTION_LIST, nothing_chosen())]
        #[case::open_prediction(OPEN_PREDICTION_LIST, nothing_chosen())]
        #[case::outcome(PREDICTION_OUTCOME_LIST, chose(config_keys::PREDICTION_ID, "p"))]
        #[case::queued_reward(QUEUED_REWARD_LIST, nothing_chosen())]
        #[case::redemption(UNFULFILLED_REDEMPTION_LIST, chose(config_keys::REWARD_ID, "reward-1"))]
        #[tokio::test]
        async fn list_passes_helix_refusal_through_as_typed_failure(
            #[case] list: &str,
            #[case] values: BTreeMap<String, QuickActionFieldValue>,
        ) {
            let (_, bundle) =
                bundle_answering(vec![Err(TwitchError::ReauthRequired)], SELF_USER_ID);

            assert_eq!(
                resolved(&bundle, list, &values).await,
                Err(CollectionFailure::Unauthorized)
            );
        }

        #[tokio::test]
        async fn refuses_unknown_list_by_name_without_helix_call() {
            let (transport, bundle) = bundle_answering(Vec::new(), SELF_USER_ID);

            let failure = resolved(&bundle, "twitch.no_such_list", &nothing_chosen()).await;

            assert_eq!(
                (failure, transport.call_count()),
                (
                    Err(CollectionFailure::InvalidInput {
                        field: None,
                        message: crate::vocabulary::messages::unknown_option_list(
                            "twitch.no_such_list"
                        ),
                    }),
                    0
                )
            );
        }
    }

    #[test]
    fn revisions_follow_live_item_changes() {
        let (_, bundle) = bundle_answering(Vec::new(), SELF_USER_ID);
        let mut revisions = BuiltinOptionSource::revisions(bundle.as_ref());

        bundle
            .lifecycle()
            .apply_notification("channel.poll.begin", &Value::Null, SELF_USER_ID);

        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let changed = std::pin::pin!(revisions.changed());
        assert!(matches!(
            changed.poll(&mut context),
            std::task::Poll::Ready(forge_platform_core::RevisionWait::Changed)
        ));
    }
}
