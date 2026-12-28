use crate::error::TwitchError;
use forge_types::RecoverRwLock;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use forge_platform_core::{CollectionRevisionSignal, CollectionRevisions, QuickActionLiveness};
use tokio::time::Instant;

use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::vocabulary::topics;
use forge_net::status::FORBIDDEN;

const RAID_COUNTDOWN: Duration = Duration::from_secs(90);

const POLLS_PATH: &str = "/helix/polls";
const PREDICTIONS_PATH: &str = "/helix/predictions";
pub(crate) const STATUS_ACTIVE: &str = "ACTIVE";
pub(crate) const STATUS_LOCKED: &str = "LOCKED";
const SHIELD_MODE_PATH: &str = "/helix/moderation/shield_mode";
const LIVE_ITEM_TOPICS: &[&str] = &[
    topics::CHANNEL_POLL_BEGIN,
    topics::CHANNEL_POLL_END,
    topics::CHANNEL_PREDICTION_BEGIN,
    topics::CHANNEL_PREDICTION_LOCK,
    topics::CHANNEL_PREDICTION_END,
    topics::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_REDEMPTION_ADD,
    topics::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_REDEMPTION_UPDATE,
];
const REWARD_COLLECTION_TOPICS: &[&str] = &[
    topics::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_ADD,
    topics::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_UPDATE,
    topics::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_REMOVE,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PollPhase {
    #[default]
    Unknown,
    Absent,
    Active,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PredictionPhase {
    #[default]
    Unknown,
    Absent,
    Active,
    Locked,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ShieldPhase {
    #[default]
    Unknown,
    Inactive,
    Active,
    Unauthorized,
}

#[derive(Debug, Clone, Copy, Default)]
struct ChannelEntities {
    poll: PollPhase,
    prediction: PredictionPhase,
    shield: ShieldPhase,
    raid_until: Option<Instant>,
}

impl ChannelEntities {
    fn liveness(&self) -> (PollPhase, PredictionPhase, bool) {
        (self.poll, self.prediction, self.raid_until.is_some())
    }
}

#[derive(Clone, Default)]
pub struct TwitchLifecycle {
    entities: Arc<RwLock<ChannelEntities>>,
    rewards: Arc<CollectionRevisionSignal>,
    quick_actions: Arc<CollectionRevisionSignal>,
    live_items: Arc<CollectionRevisionSignal>,
}

impl TwitchLifecycle {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn snapshot(&self) -> LifecycleSnapshot {
        let entities = *self.entities.read_recover();
        LifecycleSnapshot {
            poll: entities.poll,
            prediction: entities.prediction,
            raid_pending: entities
                .raid_until
                .is_some_and(|until| Instant::now() < until),
        }
    }

    pub(crate) fn apply_notification(
        &self,
        subscription_type: &str,
        event: &serde_json::Value,
        self_broadcaster_id: &str,
    ) {
        if LIVE_ITEM_TOPICS.contains(&subscription_type) {
            self.live_items.bump();
        }
        if REWARD_COLLECTION_TOPICS.contains(&subscription_type) {
            self.rewards_changed();
            return;
        }
        match subscription_type {
            topics::CHANNEL_SHIELD_MODE_BEGIN => return self.set_shield(ShieldPhase::Active),
            topics::CHANNEL_SHIELD_MODE_END => return self.set_shield(ShieldPhase::Inactive),
            _ => {}
        }
        let changed = {
            let mut entities = self.entities.write_recover();
            let before = entities.liveness();
            Self::apply_phase_change(&mut entities, subscription_type, event, self_broadcaster_id);
            before != entities.liveness()
        };
        if changed {
            self.quick_actions.bump();
        }
    }

    fn apply_phase_change(
        entities: &mut ChannelEntities,
        subscription_type: &str,
        event: &serde_json::Value,
        self_broadcaster_id: &str,
    ) {
        match subscription_type {
            topics::CHANNEL_POLL_BEGIN | topics::CHANNEL_POLL_PROGRESS => {
                entities.poll = PollPhase::Active
            }
            topics::CHANNEL_POLL_END => entities.poll = PollPhase::Absent,
            topics::CHANNEL_PREDICTION_BEGIN => entities.prediction = PredictionPhase::Active,
            topics::CHANNEL_PREDICTION_PROGRESS => {
                if entities.prediction != PredictionPhase::Locked {
                    entities.prediction = PredictionPhase::Active;
                }
            }
            topics::CHANNEL_PREDICTION_LOCK => entities.prediction = PredictionPhase::Locked,
            topics::CHANNEL_PREDICTION_END => entities.prediction = PredictionPhase::Absent,
            topics::CHANNEL_RAID
                if !self_broadcaster_id.is_empty()
                    && raid_is_outgoing(event, self_broadcaster_id) =>
            {
                entities.raid_until = None;
            }
            _ => {}
        }
    }

    pub(crate) fn shield_phase(&self) -> ShieldPhase {
        self.entities.read_recover().shield
    }

    pub(crate) fn quick_action_revisions(&self) -> CollectionRevisions {
        self.quick_actions.subscribe()
    }

    fn set_shield(&self, phase: ShieldPhase) {
        let changed = {
            let mut entities = self.entities.write_recover();
            std::mem::replace(&mut entities.shield, phase) != phase
        };
        if changed {
            self.quick_actions.bump();
        }
    }

    pub(crate) fn rewards_changed(&self) {
        self.rewards.bump();
        self.live_items.bump();
    }

    pub(crate) fn live_item_revisions(&self) -> CollectionRevisions {
        self.live_items.subscribe()
    }

    pub(crate) fn reward_revisions(&self) -> CollectionRevisions {
        self.rewards.subscribe()
    }

    pub(crate) fn raid_started(&self) {
        {
            let mut entities = self.entities.write_recover();
            entities.raid_until = Some(Instant::now() + RAID_COUNTDOWN);
        }
        self.quick_actions.bump();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let quick_actions = Arc::clone(&self.quick_actions);
            runtime.spawn(async move {
                tokio::time::sleep(RAID_COUNTDOWN).await;
                quick_actions.bump();
            });
        }
    }

    pub(crate) fn raid_canceled(&self) {
        {
            let mut entities = self.entities.write_recover();
            entities.raid_until = None;
        }
        self.quick_actions.bump();
    }

    pub(crate) fn forget_phases(&self) {
        {
            let mut entities = self.entities.write_recover();
            entities.poll = PollPhase::Unknown;
            entities.prediction = PredictionPhase::Unknown;
            entities.shield = ShieldPhase::Unknown;
        }
        self.quick_actions.bump();
        self.live_items.bump();
    }

    pub(crate) async fn seed_from_helix(
        &self,
        transport: &dyn HelixTransport,
        broadcaster_id: &str,
    ) {
        let polls = transport
            .execute(polls_request(broadcaster_id))
            .await
            .inspect_err(|error| tracing::debug!(%error, "poll seed unavailable"));
        if let Ok(body) = polls
            && let Some(rows) = entity_rows(&body)
        {
            let phase = if rows_have_status(rows, STATUS_ACTIVE) {
                PollPhase::Active
            } else {
                PollPhase::Absent
            };
            let mut entities = self.entities.write_recover();
            entities.poll = phase;
            drop(entities);
            self.quick_actions.bump();
        }

        let predictions = transport
            .execute(predictions_request(broadcaster_id))
            .await
            .inspect_err(|error| tracing::debug!(%error, "prediction seed unavailable"));
        if let Ok(body) = predictions
            && let Some(rows) = entity_rows(&body)
        {
            let phase = if rows_have_status(rows, STATUS_ACTIVE) {
                PredictionPhase::Active
            } else if rows_have_status(rows, STATUS_LOCKED) {
                PredictionPhase::Locked
            } else {
                PredictionPhase::Absent
            };
            let mut entities = self.entities.write_recover();
            entities.prediction = phase;
            drop(entities);
            self.quick_actions.bump();
        }
        self.live_items.bump();
    }

    pub(crate) async fn seed_shield_from_helix(
        &self,
        transport: &dyn HelixTransport,
        broadcaster_id: &str,
    ) {
        let shield = HelixRequest::new(HelixMethod::Get, SHIELD_MODE_PATH)
            .query("broadcaster_id", broadcaster_id.to_owned())
            .query("moderator_id", broadcaster_id.to_owned());
        let shield_phase = match transport.execute(shield).await {
            Ok(body) => match entity_rows(&body)
                .and_then(|rows| rows.first())
                .and_then(|row| row.get("is_active"))
                .and_then(|active| active.as_bool())
            {
                Some(true) => Some(ShieldPhase::Active),
                Some(false) => Some(ShieldPhase::Inactive),
                None => None,
            },
            Err(TwitchError::ReauthRequired) => Some(ShieldPhase::Unauthorized),
            Err(TwitchError::Http { status, .. }) if status == FORBIDDEN => {
                Some(ShieldPhase::Unauthorized)
            }
            Err(error) => {
                tracing::debug!(%error, "shield mode seed unavailable");
                None
            }
        };
        if let Some(phase) = shield_phase {
            self.set_shield(phase);
        }
    }
}

pub(crate) fn polls_request(broadcaster_id: &str) -> HelixRequest {
    HelixRequest::new(HelixMethod::Get, POLLS_PATH)
        .query("broadcaster_id", broadcaster_id.to_owned())
}

pub(crate) fn predictions_request(broadcaster_id: &str) -> HelixRequest {
    HelixRequest::new(HelixMethod::Get, PREDICTIONS_PATH)
        .query("broadcaster_id", broadcaster_id.to_owned())
}

fn raid_is_outgoing(event: &serde_json::Value, self_broadcaster_id: &str) -> bool {
    event
        .get("from_broadcaster_user_id")
        .and_then(|v| v.as_str())
        .is_some_and(|from| from == self_broadcaster_id)
}

fn entity_rows(body: &serde_json::Value) -> Option<&Vec<serde_json::Value>> {
    body.get("data").and_then(|d| d.as_array())
}

fn rows_have_status(rows: &[serde_json::Value], wanted: &str) -> bool {
    rows.iter()
        .any(|row| row.get("status").and_then(|s| s.as_str()) == Some(wanted))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LifecycleSnapshot {
    poll: PollPhase,
    prediction: PredictionPhase,
    raid_pending: bool,
}

impl LifecycleSnapshot {
    pub(crate) fn poll_in_flight(self) -> QuickActionLiveness {
        match self.poll {
            PollPhase::Active => QuickActionLiveness::Live,
            PollPhase::Absent => QuickActionLiveness::Absent,
            PollPhase::Unknown => QuickActionLiveness::Unknown,
        }
    }

    pub(crate) fn poll_slot_free(self) -> QuickActionLiveness {
        match self.poll {
            PollPhase::Active => QuickActionLiveness::Absent,
            PollPhase::Absent | PollPhase::Unknown => QuickActionLiveness::Unknown,
        }
    }

    pub(crate) fn prediction_lockable(self) -> QuickActionLiveness {
        match self.prediction {
            PredictionPhase::Active => QuickActionLiveness::Live,
            PredictionPhase::Absent | PredictionPhase::Locked => QuickActionLiveness::Absent,
            PredictionPhase::Unknown => QuickActionLiveness::Unknown,
        }
    }

    pub(crate) fn prediction_settleable(self) -> QuickActionLiveness {
        match self.prediction {
            PredictionPhase::Active | PredictionPhase::Locked => QuickActionLiveness::Live,
            PredictionPhase::Absent => QuickActionLiveness::Absent,
            PredictionPhase::Unknown => QuickActionLiveness::Unknown,
        }
    }

    pub(crate) fn prediction_slot_free(self) -> QuickActionLiveness {
        match self.prediction {
            PredictionPhase::Active | PredictionPhase::Locked => QuickActionLiveness::Absent,
            PredictionPhase::Absent | PredictionPhase::Unknown => QuickActionLiveness::Unknown,
        }
    }

    pub(crate) fn raid_in_flight(self) -> QuickActionLiveness {
        if self.raid_pending {
            QuickActionLiveness::Live
        } else {
            QuickActionLiveness::Unknown
        }
    }

    pub(crate) fn raid_slot_free(self) -> QuickActionLiveness {
        if self.raid_pending {
            QuickActionLiveness::Absent
        } else {
            QuickActionLiveness::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::MockTransport;

    const SELF_ID: &str = "1234";

    fn rows(statuses: &[&str]) -> Value {
        json!({
            "data": statuses
                .iter()
                .map(|s| json!({ "id": "abc", "status": s }))
                .collect::<Vec<_>>(),
        })
    }

    fn after(topics: &[&str]) -> TwitchLifecycle {
        let lifecycle = TwitchLifecycle::new();
        for topic in topics {
            lifecycle.apply_notification(topic, &Value::Null, SELF_ID);
        }
        lifecycle
    }

    fn with_poll_and_locked_prediction() -> TwitchLifecycle {
        after(&["channel.poll.begin", "channel.prediction.lock"])
    }

    fn phases(lifecycle: &TwitchLifecycle) -> (PollPhase, PredictionPhase) {
        let snapshot = lifecycle.snapshot();
        (snapshot.poll, snapshot.prediction)
    }

    fn revision_moved(revisions: &mut CollectionRevisions) -> bool {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let changed = std::pin::pin!(revisions.changed());
        matches!(
            changed.poll(&mut context),
            std::task::Poll::Ready(forge_platform_core::RevisionWait::Changed)
        )
    }

    fn shield_row(is_active: Value) -> Value {
        json!({ "data": [{ "broadcaster_id": SELF_ID, "is_active": is_active }] })
    }

    fn bad_request() -> TwitchError {
        TwitchError::Http {
            status: reqwest::StatusCode::BAD_REQUEST.as_u16(),
            body: "bad request".to_owned(),
        }
    }

    mod apply_notification {
        use super::*;

        #[rstest]
        #[case::poll_begin("channel.poll.begin", PollPhase::Active, PredictionPhase::Unknown)]
        #[case::poll_progress("channel.poll.progress", PollPhase::Active, PredictionPhase::Unknown)]
        #[case::poll_end("channel.poll.end", PollPhase::Absent, PredictionPhase::Unknown)]
        #[case::prediction_begin(
            "channel.prediction.begin",
            PollPhase::Unknown,
            PredictionPhase::Active
        )]
        #[case::prediction_progress(
            "channel.prediction.progress",
            PollPhase::Unknown,
            PredictionPhase::Active
        )]
        #[case::prediction_lock(
            "channel.prediction.lock",
            PollPhase::Unknown,
            PredictionPhase::Locked
        )]
        #[case::prediction_end(
            "channel.prediction.end",
            PollPhase::Unknown,
            PredictionPhase::Absent
        )]
        #[case::chat_message("channel.chat.message", PollPhase::Unknown, PredictionPhase::Unknown)]
        #[case::shield_begin(
            "channel.shield_mode.begin",
            PollPhase::Unknown,
            PredictionPhase::Unknown
        )]
        fn moves_poll_and_prediction_phases(
            #[case] topic: &str,
            #[case] poll: PollPhase,
            #[case] prediction: PredictionPhase,
        ) {
            assert_eq!(phases(&after(&[topic])), (poll, prediction));
        }

        #[test]
        fn prediction_progress_keeps_locked_prediction() {
            let lifecycle = after(&["channel.prediction.lock", "channel.prediction.progress"]);

            assert_eq!(lifecycle.snapshot().prediction, PredictionPhase::Locked);
        }
    }

    mod raid {
        use super::*;

        #[test]
        fn starts_not_pending() {
            assert!(!TwitchLifecycle::new().snapshot().raid_pending);
        }

        #[test]
        fn stays_pending_after_start() {
            let lifecycle = TwitchLifecycle::new();

            lifecycle.raid_started();

            assert!(lifecycle.snapshot().raid_pending);
        }

        #[test]
        fn ends_pending_on_cancel() {
            let lifecycle = TwitchLifecycle::new();
            lifecycle.raid_started();

            lifecycle.raid_canceled();

            assert!(!lifecycle.snapshot().raid_pending);
        }

        #[tokio::test(start_paused = true)]
        async fn stays_pending_until_last_moment_of_countdown() {
            let lifecycle = TwitchLifecycle::new();
            lifecycle.raid_started();

            tokio::time::advance(RAID_COUNTDOWN - Duration::from_millis(1)).await;

            assert!(lifecycle.snapshot().raid_pending);
        }

        #[tokio::test(start_paused = true)]
        async fn ends_pending_when_countdown_runs_out() {
            let lifecycle = TwitchLifecycle::new();
            lifecycle.raid_started();

            tokio::time::advance(RAID_COUNTDOWN).await;

            assert!(!lifecycle.snapshot().raid_pending);
        }

        #[test]
        fn own_outgoing_notification_clears_pending() {
            let lifecycle = TwitchLifecycle::new();
            lifecycle.raid_started();

            lifecycle.apply_notification(
                "channel.raid",
                &json!({ "from_broadcaster_user_id": SELF_ID }),
                SELF_ID,
            );

            assert!(!lifecycle.snapshot().raid_pending);
        }

        #[rstest]
        #[case::incoming_from_other_channel(json!({ "from_broadcaster_user_id": "9999" }), SELF_ID)]
        #[case::payload_without_sender(json!({ "to_broadcaster_user_id": SELF_ID }), SELF_ID)]
        #[case::blank_sender_with_unresolved_self_id(json!({ "from_broadcaster_user_id": "" }), "")]
        fn foreign_notification_keeps_pending(#[case] event: Value, #[case] self_id: &str) {
            let lifecycle = TwitchLifecycle::new();
            lifecycle.raid_started();

            lifecycle.apply_notification("channel.raid", &event, self_id);

            assert!(lifecycle.snapshot().raid_pending);
        }
    }

    mod forget_phases {
        use super::*;

        #[test]
        fn resets_poll_and_prediction_phases() {
            let lifecycle = with_poll_and_locked_prediction();

            lifecycle.forget_phases();

            assert_eq!(
                phases(&lifecycle),
                (PollPhase::Unknown, PredictionPhase::Unknown)
            );
        }

        #[test]
        fn keeps_locally_recorded_pending_raid() {
            let lifecycle = TwitchLifecycle::new();
            lifecycle.raid_started();

            lifecycle.forget_phases();

            assert!(lifecycle.snapshot().raid_pending);
        }

        #[test]
        fn resets_shield_phase() {
            let lifecycle = after(&["channel.shield_mode.begin"]);

            lifecycle.forget_phases();

            assert_eq!(lifecycle.shield_phase(), ShieldPhase::Unknown);
        }

        #[test]
        fn bumps_quick_action_revision() {
            let lifecycle = after(&["channel.shield_mode.begin"]);
            let mut revisions = lifecycle.quick_action_revisions();

            lifecycle.forget_phases();

            assert!(revision_moved(&mut revisions));
        }

        #[test]
        fn bumps_live_item_revision() {
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.live_item_revisions();

            lifecycle.forget_phases();

            assert!(revision_moved(&mut revisions));
        }
    }

    mod seed {
        use super::*;

        #[tokio::test]
        async fn queries_polls_then_predictions_scoped_to_broadcaster() {
            let transport = MockTransport::returning_sequence(vec![Ok(rows(&[])), Ok(rows(&[]))]);
            let lifecycle = TwitchLifecycle::new();

            lifecycle.seed_from_helix(&transport, "4242").await;

            let scoped = vec![("broadcaster_id".to_owned(), "4242".to_owned())];
            let requests: Vec<_> = (0..transport.call_count())
                .map(|index| {
                    let request = transport.request(index);
                    (request.method, request.path, request.query)
                })
                .collect();
            assert_eq!(
                requests,
                vec![
                    (HelixMethod::Get, "/helix/polls", scoped.clone()),
                    (HelixMethod::Get, "/helix/predictions", scoped),
                ]
            );
        }

        #[rstest]
        #[case::active(rows(&["ACTIVE"]), rows(&["ACTIVE"]), PollPhase::Active, PredictionPhase::Active)]
        #[case::empty(rows(&[]), rows(&[]), PollPhase::Absent, PredictionPhase::Absent)]
        #[case::finished_and_locked(rows(&["COMPLETED"]), rows(&["RESOLVED", "LOCKED"]), PollPhase::Absent, PredictionPhase::Locked)]
        #[case::any_active_row_wins(rows(&["TERMINATED", "ACTIVE"]), rows(&["LOCKED", "ACTIVE"]), PollPhase::Active, PredictionPhase::Active)]
        #[tokio::test]
        async fn maps_helix_statuses_to_phases(
            #[case] polls: Value,
            #[case] predictions: Value,
            #[case] poll_phase: PollPhase,
            #[case] prediction_phase: PredictionPhase,
        ) {
            let transport = MockTransport::returning_sequence(vec![Ok(polls), Ok(predictions)]);
            let lifecycle = TwitchLifecycle::new();

            lifecycle.seed_from_helix(&transport, SELF_ID).await;

            assert_eq!(phases(&lifecycle), (poll_phase, prediction_phase));
        }

        #[rstest]
        #[case::failed_requests(
            Err(TwitchError::RateLimited),
            Err(TwitchError::Http {
                status: reqwest::StatusCode::UNAUTHORIZED.as_u16(),
                body: "unauthorized".to_owned(),
            })
        )]
        #[case::empty_object(Ok(json!({})), Ok(json!({})))]
        #[case::data_object_not_list(
            Ok(json!({ "data": { "id": "abc", "status": "ACTIVE" } })),
            Ok(json!({ "data": { "id": "abc", "status": "ACTIVE" } }))
        )]
        #[tokio::test]
        async fn keeps_known_phases_without_readable_rows(
            #[case] polls: Result<Value, TwitchError>,
            #[case] predictions: Result<Value, TwitchError>,
        ) {
            let lifecycle = with_poll_and_locked_prediction();
            let transport = MockTransport::returning_sequence(vec![polls, predictions]);

            lifecycle.seed_from_helix(&transport, SELF_ID).await;

            assert_eq!(
                phases(&lifecycle),
                (PollPhase::Active, PredictionPhase::Locked)
            );
        }

        #[tokio::test]
        async fn empty_row_list_retires_known_phase() {
            let lifecycle = with_poll_and_locked_prediction();
            let transport = MockTransport::returning_sequence(vec![Ok(rows(&[])), Ok(rows(&[]))]);

            lifecycle.seed_from_helix(&transport, SELF_ID).await;

            assert_eq!(
                phases(&lifecycle),
                (PollPhase::Absent, PredictionPhase::Absent)
            );
        }

        #[tokio::test]
        async fn bumps_live_item_revision() {
            let transport = MockTransport::returning_sequence(vec![Ok(rows(&[])), Ok(rows(&[]))]);
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.live_item_revisions();

            lifecycle.seed_from_helix(&transport, SELF_ID).await;

            assert!(revision_moved(&mut revisions));
        }

        #[rstest]
        #[case::poll_learned(vec![Ok(rows(&["ACTIVE"])), Err(TwitchError::RateLimited)], true)]
        #[case::prediction_learned(vec![Err(TwitchError::RateLimited), Ok(rows(&["LOCKED"]))], true)]
        #[case::nothing_learned(vec![Err(TwitchError::RateLimited), Err(TwitchError::RateLimited)], false)]
        #[tokio::test]
        async fn bumps_quick_action_revision_per_learned_phase(
            #[case] responses: Vec<Result<Value, TwitchError>>,
            #[case] bumps: bool,
        ) {
            let transport = MockTransport::returning_sequence(responses);
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.quick_action_revisions();

            lifecycle.seed_from_helix(&transport, SELF_ID).await;

            assert_eq!(revision_moved(&mut revisions), bumps);
        }
    }

    mod snapshot {
        use super::*;
        use QuickActionLiveness::{Absent, Live, Unknown};

        #[rstest]
        #[case::nothing_known(PollPhase::Unknown, PredictionPhase::Unknown, false, [Unknown, Unknown, Unknown, Unknown, Unknown, Unknown, Unknown])]
        #[case::poll_and_prediction_active(PollPhase::Active, PredictionPhase::Active, false, [Live, Absent, Live, Live, Absent, Unknown, Unknown])]
        #[case::locked_prediction_with_raid(PollPhase::Absent, PredictionPhase::Locked, true, [Absent, Unknown, Absent, Live, Absent, Live, Absent])]
        #[case::nothing_running(PollPhase::Absent, PredictionPhase::Absent, false, [Absent, Unknown, Absent, Absent, Unknown, Unknown, Unknown])]
        fn maps_phases_to_gated_action_liveness(
            #[case] poll: PollPhase,
            #[case] prediction: PredictionPhase,
            #[case] raid_pending: bool,
            #[case] expected: [QuickActionLiveness; 7],
        ) {
            let snapshot = LifecycleSnapshot {
                poll,
                prediction,
                raid_pending,
            };

            let actual = [
                snapshot.poll_in_flight(),
                snapshot.poll_slot_free(),
                snapshot.prediction_lockable(),
                snapshot.prediction_settleable(),
                snapshot.prediction_slot_free(),
                snapshot.raid_in_flight(),
                snapshot.raid_slot_free(),
            ];
            assert_eq!(actual, expected);
        }
    }

    mod reward_revision {
        use super::*;

        #[test]
        fn moves_only_on_reward_topics() {
            let topics = [
                "channel.channel_points_custom_reward.add",
                "channel.channel_points_custom_reward.update",
                "channel.channel_points_custom_reward.remove",
                "channel.channel_points_custom_reward_redemption.add",
                "channel.channel_points_custom_reward_redemption.update",
                "channel.poll.begin",
                "channel.chat.message",
            ];
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.reward_revisions();

            let bumping: Vec<_> = topics
                .into_iter()
                .filter(|topic| {
                    lifecycle.apply_notification(topic, &Value::Null, SELF_ID);
                    revision_moved(&mut revisions)
                })
                .collect();

            assert_eq!(
                bumping,
                vec![
                    "channel.channel_points_custom_reward.add",
                    "channel.channel_points_custom_reward.update",
                    "channel.channel_points_custom_reward.remove",
                ]
            );
        }
    }

    mod live_item_revision {
        use super::*;

        #[test]
        fn moves_only_when_pickable_item_changes() {
            let topics = [
                "channel.poll.begin",
                "channel.poll.end",
                "channel.prediction.begin",
                "channel.prediction.lock",
                "channel.prediction.end",
                "channel.channel_points_custom_reward.add",
                "channel.channel_points_custom_reward.update",
                "channel.channel_points_custom_reward.remove",
                "channel.channel_points_custom_reward_redemption.add",
                "channel.channel_points_custom_reward_redemption.update",
                "channel.poll.progress",
                "channel.prediction.progress",
                "channel.chat.message",
                "channel.raid",
            ];
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.live_item_revisions();

            let bumping: Vec<_> = topics
                .into_iter()
                .filter(|topic| {
                    lifecycle.apply_notification(topic, &Value::Null, SELF_ID);
                    revision_moved(&mut revisions)
                })
                .collect();

            assert_eq!(
                bumping,
                vec![
                    "channel.poll.begin",
                    "channel.poll.end",
                    "channel.prediction.begin",
                    "channel.prediction.lock",
                    "channel.prediction.end",
                    "channel.channel_points_custom_reward.add",
                    "channel.channel_points_custom_reward.update",
                    "channel.channel_points_custom_reward.remove",
                    "channel.channel_points_custom_reward_redemption.add",
                    "channel.channel_points_custom_reward_redemption.update",
                ]
            );
        }
    }

    mod shield {
        use super::*;

        #[rstest]
        #[case::begin(&["channel.shield_mode.begin"], ShieldPhase::Active)]
        #[case::end(&["channel.shield_mode.end"], ShieldPhase::Inactive)]
        #[case::begin_then_end(&["channel.shield_mode.begin", "channel.shield_mode.end"], ShieldPhase::Inactive)]
        #[case::unrelated_topics(&["channel.poll.begin", "channel.chat.message"], ShieldPhase::Unknown)]
        fn phase_follows_shield_topics(#[case] topics: &[&str], #[case] expected: ShieldPhase) {
            assert_eq!(after(topics).shield_phase(), expected);
        }

        #[test]
        fn every_transition_bumps_quick_action_revision() {
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.quick_action_revisions();
            let mut moved = Vec::new();

            for topic in ["channel.shield_mode.begin", "channel.shield_mode.end"] {
                lifecycle.apply_notification(topic, &Value::Null, SELF_ID);
                moved.push(revision_moved(&mut revisions));
            }

            assert_eq!(moved, vec![true, true]);
        }

        #[test]
        fn repeated_notification_keeps_quick_action_revision() {
            let lifecycle = after(&["channel.shield_mode.begin"]);
            let mut revisions = lifecycle.quick_action_revisions();

            lifecycle.apply_notification("channel.shield_mode.begin", &Value::Null, SELF_ID);

            assert!(!revision_moved(&mut revisions));
        }
    }

    mod shield_seed {
        use super::*;

        #[tokio::test]
        async fn queries_own_channel_as_moderator() {
            let transport = MockTransport::returning(Ok(shield_row(json!(false))));
            let lifecycle = TwitchLifecycle::new();

            lifecycle.seed_shield_from_helix(&transport, "4242").await;

            let requests: Vec<_> = (0..transport.call_count())
                .map(|index| {
                    let request = transport.request(index);
                    (request.method, request.path, request.query)
                })
                .collect();
            assert_eq!(
                requests,
                vec![(
                    HelixMethod::Get,
                    "/helix/moderation/shield_mode",
                    vec![
                        ("broadcaster_id".to_owned(), "4242".to_owned()),
                        ("moderator_id".to_owned(), "4242".to_owned()),
                    ],
                )]
            );
        }

        #[rstest]
        #[case::active(Ok(shield_row(json!(true))), ShieldPhase::Active)]
        #[case::inactive(Ok(shield_row(json!(false))), ShieldPhase::Inactive)]
        #[case::rejected_after_refresh(Err(TwitchError::ReauthRequired), ShieldPhase::Unauthorized)]
        #[case::missing_scope(
            Err(TwitchError::Http {
                status: reqwest::StatusCode::FORBIDDEN.as_u16(),
                body: "Missing scope: moderator:read:shield_mode".to_owned(),
            }),
            ShieldPhase::Unauthorized
        )]
        #[case::other_http_failure(Err(bad_request()), ShieldPhase::Unknown)]
        #[case::empty_row_list(Ok(json!({ "data": [] })), ShieldPhase::Unknown)]
        #[case::no_data_key(Ok(json!({})), ShieldPhase::Unknown)]
        #[case::row_without_is_active(Ok(json!({ "data": [{ "broadcaster_id": SELF_ID }] })), ShieldPhase::Unknown)]
        #[case::is_active_as_string(Ok(shield_row(json!("true"))), ShieldPhase::Unknown)]
        #[tokio::test]
        async fn maps_helix_answer_to_phase(
            #[case] response: Result<Value, TwitchError>,
            #[case] expected: ShieldPhase,
        ) {
            let transport = MockTransport::returning(response);
            let lifecycle = TwitchLifecycle::new();

            lifecycle.seed_shield_from_helix(&transport, SELF_ID).await;

            assert_eq!(lifecycle.shield_phase(), expected);
        }

        #[rstest]
        #[case::rate_limited(Err(TwitchError::RateLimited))]
        #[case::empty_row_list(Ok(json!({ "data": [] })))]
        #[tokio::test]
        async fn keeps_notified_phase_when_seed_is_unreadable(
            #[case] response: Result<Value, TwitchError>,
        ) {
            let lifecycle = after(&["channel.shield_mode.begin"]);
            let transport = MockTransport::returning(response);

            lifecycle.seed_shield_from_helix(&transport, SELF_ID).await;

            assert_eq!(lifecycle.shield_phase(), ShieldPhase::Active);
        }

        #[tokio::test]
        async fn learned_phase_bumps_quick_action_revision() {
            let transport = MockTransport::returning(Ok(shield_row(json!(true))));
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.quick_action_revisions();

            lifecycle.seed_shield_from_helix(&transport, SELF_ID).await;

            assert!(revision_moved(&mut revisions));
        }
    }

    mod quick_action_revision {
        use super::*;

        #[test]
        fn moves_only_on_liveness_change() {
            let sequence = [
                ("channel.poll.begin", true),
                ("channel.poll.progress", false),
                ("channel.poll.end", true),
                ("channel.prediction.begin", true),
                ("channel.prediction.progress", false),
                ("channel.prediction.lock", true),
                ("channel.prediction.progress", false),
                ("channel.prediction.end", true),
                ("channel.chat.message", false),
            ];
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.quick_action_revisions();

            let moved: Vec<_> = sequence
                .iter()
                .map(|(topic, _)| {
                    lifecycle.apply_notification(topic, &Value::Null, SELF_ID);
                    (*topic, revision_moved(&mut revisions))
                })
                .collect();

            assert_eq!(moved, sequence.to_vec());
        }

        #[test]
        fn moves_on_every_raid_transition() {
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.quick_action_revisions();
            let ours = json!({ "from_broadcaster_user_id": SELF_ID });

            lifecycle.raid_started();
            let started = revision_moved(&mut revisions);
            lifecycle.apply_notification("channel.raid", &ours, SELF_ID);
            let landed = revision_moved(&mut revisions);
            lifecycle.raid_started();
            let restarted = revision_moved(&mut revisions);
            lifecycle.raid_canceled();
            let canceled = revision_moved(&mut revisions);

            assert_eq!(
                (started, landed, restarted, canceled),
                (true, true, true, true)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn moves_at_end_of_raid_countdown() {
            let lifecycle = TwitchLifecycle::new();
            let mut revisions = lifecycle.quick_action_revisions();
            let started = tokio::time::Instant::now();
            lifecycle.raid_started();
            assert!(revision_moved(&mut revisions));

            let wait = revisions.changed().await;

            assert_eq!(
                (
                    matches!(wait, forge_platform_core::RevisionWait::Changed),
                    started.elapsed()
                ),
                (true, RAID_COUNTDOWN)
            );
        }
    }
}
