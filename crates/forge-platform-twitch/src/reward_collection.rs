use crate::error::TwitchError;
use std::collections::{BTreeMap, HashSet};

use async_trait::async_trait;
use forge_platform_core::{
    BuiltinCollections, CollectionFailure, CollectionField, CollectionFieldAccess, CollectionId,
    CollectionItem, CollectionItemAccess, CollectionItemId, CollectionMetadata, CollectionOutcome,
    CollectionRevisions, CollectionToggle, QuickActionField, QuickActionFieldValue, SectionIcon,
};

use crate::account::identity::BroadcasterTier;
use crate::builtin::TwitchIntegrationBundle;
use crate::collection_keys::REWARDS_COLLECTION;
use crate::custom_rewards::{
    BACKGROUND_COLOR_KEY, COST_KEY, GLOBAL_COOLDOWN_SECONDS_KEY, HEX_COLOR_LEN, IS_ENABLED_KEY,
    IS_PAUSED_KEY, IS_USER_INPUT_REQUIRED_KEY, MAX_CUSTOM_REWARDS, MAX_PER_STREAM_KEY,
    MAX_PER_USER_PER_STREAM_KEY, MAX_PROMPT_CHARS, MAX_TITLE_CHARS, MIN_COST, PROMPT_KEY,
    RewardBody, TITLE_KEY, create_request, delete_request, is_valid_hex_color, list_request,
    update_request,
};
use crate::helix::HelixRequest;
use crate::helix_envelope::{first_row, rows};
use crate::vocabulary::{labels, messages};
use forge_net::status::NOT_FOUND;
use forge_types::{MessageCode, MessageRef, VerbatimText};

const ENABLED_TOGGLE: &str = "enabled";
const PAUSED_TOGGLE: &str = "paused";
const DEFAULT_REWARD_COST: i64 = 100;
const UNLIMITED: i64 = 0;

const ID_KEY: &str = "id";
const MAX_PER_STREAM_SETTING_KEY: &str = "max_per_stream_setting";
const MAX_PER_USER_PER_STREAM_SETTING_KEY: &str = "max_per_user_per_stream_setting";
const GLOBAL_COOLDOWN_SETTING_KEY: &str = "global_cooldown_setting";
const SETTING_ENABLED_KEY: &str = "is_enabled";
const ERROR_MESSAGE_KEY: &str = "message";

const CAPACITY_NEEDLES: &[&str] = &["too many", "maximum number", "max number", "reward limit"];
const AUTOMOD_NEEDLE: &str = "automod";
const DUPLICATE_NEEDLE: &str = "duplicate";

const FIELD_NEEDLES: &[(&str, &str, MessageCode)] = &[
    (
        "max per user",
        MAX_PER_USER_PER_STREAM_KEY,
        messages::REWARD_REJECTED_PER_VIEWER,
    ),
    (
        "max per stream",
        MAX_PER_STREAM_KEY,
        messages::REWARD_REJECTED_PER_STREAM,
    ),
    (
        "cooldown",
        GLOBAL_COOLDOWN_SECONDS_KEY,
        messages::REWARD_REJECTED_COOLDOWN,
    ),
    (
        "color",
        BACKGROUND_COLOR_KEY,
        messages::REWARD_REJECTED_COLOR,
    ),
    ("prompt", PROMPT_KEY, messages::REWARD_REJECTED_PROMPT),
    ("cost", COST_KEY, messages::REWARD_REJECTED_COST),
    ("title", TITLE_KEY, messages::REWARD_REJECTED_TITLE),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RewardCall {
    List,
    Create,
    Modify,
}

struct RewardDraft {
    title: String,
    cost: i64,
    prompt: String,
    user_input_required: bool,
    background_color: String,
    max_per_stream: i64,
    max_per_user_per_stream: i64,
    global_cooldown_seconds: i64,
}

impl RewardDraft {
    fn from_values(values: &BTreeMap<String, QuickActionFieldValue>) -> CollectionOutcome<Self> {
        let title = text_value(values, TITLE_KEY).trim().to_owned();
        if title.is_empty() {
            return Err(invalid(TITLE_KEY, messages::REWARD_TITLE_REQUIRED));
        }
        if title.chars().count() > MAX_TITLE_CHARS {
            return Err(invalid(
                TITLE_KEY,
                messages::reward_title_max(MAX_TITLE_CHARS),
            ));
        }

        let cost = int_value(values, COST_KEY).unwrap_or(DEFAULT_REWARD_COST);
        if cost < MIN_COST {
            return Err(invalid(COST_KEY, messages::reward_cost_min(MIN_COST)));
        }

        let prompt = text_value(values, PROMPT_KEY);
        if prompt.chars().count() > MAX_PROMPT_CHARS {
            return Err(invalid(
                PROMPT_KEY,
                messages::reward_prompt_max(MAX_PROMPT_CHARS),
            ));
        }

        let background_color = text_value(values, BACKGROUND_COLOR_KEY).trim().to_owned();
        if !background_color.is_empty() && !is_valid_hex_color(&background_color) {
            return Err(invalid(BACKGROUND_COLOR_KEY, messages::REWARD_COLOR_FORMAT));
        }

        Ok(Self {
            title,
            cost,
            prompt,
            user_input_required: toggle_value(values, IS_USER_INPUT_REQUIRED_KEY),
            background_color,
            max_per_stream: limit_value(values, MAX_PER_STREAM_KEY)?,
            max_per_user_per_stream: limit_value(values, MAX_PER_USER_PER_STREAM_KEY)?,
            global_cooldown_seconds: limit_value(values, GLOBAL_COOLDOWN_SECONDS_KEY)?,
        })
    }

    fn into_body(self, call: RewardCall) -> RewardBody {
        let mut body = RewardBody::new()
            .title(self.title)
            .cost(self.cost)
            .user_input_required(self.user_input_required)
            .max_per_stream(self.max_per_stream)
            .max_per_user_per_stream(self.max_per_user_per_stream)
            .global_cooldown_seconds(self.global_cooldown_seconds);
        if call != RewardCall::Create || !self.prompt.is_empty() {
            body = body.prompt(self.prompt);
        }
        if !self.background_color.is_empty() {
            body = body.background_color(self.background_color);
        }
        body
    }
}

fn invalid(field: &str, message: impl Into<MessageRef>) -> CollectionFailure {
    CollectionFailure::InvalidInput {
        field: Some(field.to_owned()),
        message: message.into(),
    }
}

fn text_value(values: &BTreeMap<String, QuickActionFieldValue>, key: &str) -> String {
    match values.get(key) {
        Some(QuickActionFieldValue::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

fn int_value(values: &BTreeMap<String, QuickActionFieldValue>, key: &str) -> Option<i64> {
    match values.get(key) {
        Some(QuickActionFieldValue::Int(n)) => Some(*n),
        _ => None,
    }
}

fn toggle_value(values: &BTreeMap<String, QuickActionFieldValue>, key: &str) -> bool {
    matches!(values.get(key), Some(QuickActionFieldValue::Toggle(true)))
}

fn limit_value(
    values: &BTreeMap<String, QuickActionFieldValue>,
    key: &str,
) -> CollectionOutcome<i64> {
    let value = int_value(values, key).unwrap_or(UNLIMITED);
    if value < UNLIMITED {
        return Err(invalid(key, messages::REWARD_ZERO_OR_MORE));
    }
    Ok(value)
}

fn row_id(row: &serde_json::Value) -> Option<&str> {
    row[ID_KEY].as_str()
}

fn row_text(row: &serde_json::Value, key: &str) -> QuickActionFieldValue {
    QuickActionFieldValue::Text(row[key].as_str().unwrap_or_default().to_owned())
}

fn row_flag(row: &serde_json::Value, key: &str) -> bool {
    row[key].as_bool().unwrap_or(false)
}

fn row_limit(row: &serde_json::Value, setting_key: &str, value_key: &str) -> QuickActionFieldValue {
    let setting = &row[setting_key];
    let limit = if row_flag(setting, SETTING_ENABLED_KEY) {
        setting[value_key].as_i64().unwrap_or(UNLIMITED)
    } else {
        UNLIMITED
    };
    QuickActionFieldValue::Int(limit)
}

fn item_from_row(row: &serde_json::Value, manageable: bool) -> Option<CollectionItem> {
    let id = row_id(row)?;
    let title = row[TITLE_KEY].as_str().unwrap_or_default().to_owned();
    let values = BTreeMap::from([
        (TITLE_KEY.to_owned(), row_text(row, TITLE_KEY)),
        (
            COST_KEY.to_owned(),
            QuickActionFieldValue::Int(row[COST_KEY].as_i64().unwrap_or(MIN_COST)),
        ),
        (PROMPT_KEY.to_owned(), row_text(row, PROMPT_KEY)),
        (
            IS_USER_INPUT_REQUIRED_KEY.to_owned(),
            QuickActionFieldValue::Toggle(row_flag(row, IS_USER_INPUT_REQUIRED_KEY)),
        ),
        (
            BACKGROUND_COLOR_KEY.to_owned(),
            row_text(row, BACKGROUND_COLOR_KEY),
        ),
        (
            MAX_PER_STREAM_KEY.to_owned(),
            row_limit(row, MAX_PER_STREAM_SETTING_KEY, MAX_PER_STREAM_KEY),
        ),
        (
            MAX_PER_USER_PER_STREAM_KEY.to_owned(),
            row_limit(
                row,
                MAX_PER_USER_PER_STREAM_SETTING_KEY,
                MAX_PER_USER_PER_STREAM_KEY,
            ),
        ),
        (
            GLOBAL_COOLDOWN_SECONDS_KEY.to_owned(),
            row_limit(
                row,
                GLOBAL_COOLDOWN_SETTING_KEY,
                GLOBAL_COOLDOWN_SECONDS_KEY,
            ),
        ),
    ]);
    let toggles = BTreeMap::from([
        (ENABLED_TOGGLE.to_owned(), row_flag(row, IS_ENABLED_KEY)),
        (PAUSED_TOGGLE.to_owned(), row_flag(row, IS_PAUSED_KEY)),
    ]);
    let access = if manageable {
        CollectionItemAccess::Manageable
    } else {
        CollectionItemAccess::ReadOnly {
            reason: labels::CREATED_OUTSIDE_FORGE.into(),
        }
    };
    Some(CollectionItem {
        id: CollectionItemId::new(id),
        title,
        values,
        toggles,
        access,
    })
}

fn normalized_error_message(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|parsed| parsed[ERROR_MESSAGE_KEY].as_str().map(str::to_owned))
        .unwrap_or_default()
        .to_lowercase()
        .replace('_', " ")
}

fn mentions_capacity(message: &str) -> bool {
    CAPACITY_NEEDLES
        .iter()
        .any(|needle| message.contains(needle))
}

fn bad_request_failure(body: &str) -> CollectionFailure {
    let message = normalized_error_message(body);
    if mentions_capacity(&message) {
        return CollectionFailure::CapacityReached;
    }
    if message.contains(DUPLICATE_NEEDLE) {
        return invalid(TITLE_KEY, messages::REWARD_DUPLICATE_TITLE);
    }
    if message.contains(AUTOMOD_NEEDLE) {
        return CollectionFailure::InvalidInput {
            field: None,
            message: messages::REWARD_AUTOMOD_REJECTED.into(),
        };
    }
    FIELD_NEEDLES
        .iter()
        .find(|(needle, _, _)| message.contains(needle))
        .map(|(_, field, message)| invalid(field, message.clone()))
        .unwrap_or_else(|| CollectionFailure::InvalidInput {
            field: None,
            message: messages::REWARD_SETTINGS_REJECTED.into(),
        })
}

fn forbidden_failure(body: &str, call: RewardCall, tier: BroadcasterTier) -> CollectionFailure {
    match call {
        RewardCall::List => CollectionFailure::NotEligible,
        RewardCall::Create if mentions_capacity(&normalized_error_message(body)) => {
            CollectionFailure::CapacityReached
        }
        RewardCall::Create => CollectionFailure::NotEligible,
        RewardCall::Modify if tier == BroadcasterTier::Standard => CollectionFailure::NotEligible,
        RewardCall::Modify => CollectionFailure::NotOwned,
    }
}

fn unknown_collection() -> CollectionFailure {
    CollectionFailure::InvalidInput {
        field: None,
        message: messages::REWARD_UNKNOWN_COLLECTION.into(),
    }
}

fn unknown_toggle(toggle: &str) -> CollectionFailure {
    CollectionFailure::InvalidInput {
        field: Some(toggle.to_owned()),
        message: messages::REWARD_UNKNOWN_TOGGLE.into(),
    }
}

fn reward_gone() -> CollectionFailure {
    CollectionFailure::InvalidInput {
        field: None,
        message: messages::REWARD_GONE.into(),
    }
}

fn rewards_metadata() -> CollectionMetadata {
    CollectionMetadata {
        id: CollectionId::new(REWARDS_COLLECTION),
        label: labels::CHANNEL_POINT_REWARDS.into(),
        icon: SectionIcon::new("diamond"),
        capacity: Some(MAX_CUSTOM_REWARDS),
        fields: vec![
            CollectionField {
                field: QuickActionField::text(TITLE_KEY, labels::TITLE)
                    .with_placeholder(labels::REWARD_TITLE_PLACEHOLDER)
                    .required(),
                max_chars: Some(MAX_TITLE_CHARS),
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
            CollectionField {
                field: QuickActionField::int(
                    COST_KEY,
                    labels::REWARD_COST,
                    DEFAULT_REWARD_COST,
                    MIN_COST,
                    i64::MAX,
                )
                .required(),
                max_chars: None,
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
            CollectionField {
                field: QuickActionField::text(PROMPT_KEY, labels::PROMPT)
                    .with_placeholder(labels::OPTIONAL),
                max_chars: Some(MAX_PROMPT_CHARS),
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
            CollectionField {
                field: QuickActionField::toggle(
                    IS_USER_INPUT_REQUIRED_KEY,
                    labels::REQUIRE_VIEWER_INPUT,
                    false,
                ),
                max_chars: None,
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
            CollectionField {
                field: QuickActionField::text(BACKGROUND_COLOR_KEY, labels::BACKGROUND_COLOR)
                    .with_placeholder(VerbatimText::new("#9147FF")),
                max_chars: Some(HEX_COLOR_LEN),
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
            CollectionField {
                field: QuickActionField::int(
                    MAX_PER_STREAM_KEY,
                    labels::MAX_PER_STREAM,
                    UNLIMITED,
                    UNLIMITED,
                    i64::MAX,
                ),
                max_chars: None,
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
            CollectionField {
                field: QuickActionField::int(
                    MAX_PER_USER_PER_STREAM_KEY,
                    labels::MAX_PER_VIEWER,
                    UNLIMITED,
                    UNLIMITED,
                    i64::MAX,
                ),
                max_chars: None,
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
            CollectionField {
                field: QuickActionField::int(
                    GLOBAL_COOLDOWN_SECONDS_KEY,
                    labels::GLOBAL_COOLDOWN,
                    UNLIMITED,
                    UNLIMITED,
                    i64::MAX,
                ),
                max_chars: None,
                secret: None,
                access: CollectionFieldAccess::Editable,
            },
        ],
        toggles: vec![
            CollectionToggle {
                key: ENABLED_TOGGLE.to_owned(),
                label: labels::ENABLED.into(),
            },
            CollectionToggle {
                key: PAUSED_TOGGLE.to_owned(),
                label: labels::PAUSED.into(),
            },
        ],
        operations: Vec::new(),
        texts: None,
        item_choices: None,
    }
}

impl TwitchIntegrationBundle {
    fn rewards_broadcaster(&self, collection: &CollectionId) -> CollectionOutcome<String> {
        if collection.as_str() != REWARDS_COLLECTION {
            return Err(unknown_collection());
        }
        let broadcaster_id = self.broadcaster_id();
        Ok(broadcaster_id.to_owned())
    }

    pub(crate) async fn listing_call(
        &self,
        request: HelixRequest,
    ) -> CollectionOutcome<serde_json::Value> {
        self.reward_call(request, RewardCall::List).await
    }

    async fn reward_call(
        &self,
        request: HelixRequest,
        call: RewardCall,
    ) -> CollectionOutcome<serde_json::Value> {
        self.helix().execute(request).await.map_err(|error| {
            if call == RewardCall::Modify && error.is_not_found() {
                self.lifecycle().rewards_changed();
            }
            self.reward_failure(error, call)
        })
    }

    fn reward_failure(&self, error: TwitchError, call: RewardCall) -> CollectionFailure {
        match error {
            TwitchError::RateLimited => CollectionFailure::RateLimited,
            TwitchError::ReauthRequired => CollectionFailure::Unauthorized,
            TwitchError::Credentials(_) => CollectionFailure::NotConnected,
            TwitchError::Http { status, body } => match status {
                forge_net::status::BAD_REQUEST => bad_request_failure(&body),
                forge_net::status::FORBIDDEN => forbidden_failure(&body, call, self.tier()),
                NOT_FOUND if call == RewardCall::Modify => reward_gone(),
                _ => CollectionFailure::Transport,
            },
            _ => CollectionFailure::Transport,
        }
    }

    async fn write_reward(
        &self,
        request: HelixRequest,
        call: RewardCall,
    ) -> CollectionOutcome<CollectionItem> {
        let response = self.reward_call(request, call).await?;
        first_row(&response)
            .and_then(|row| item_from_row(row, true))
            .ok_or(CollectionFailure::Transport)
    }
}

#[async_trait]
impl BuiltinCollections for TwitchIntegrationBundle {
    fn collections(&self) -> Vec<CollectionMetadata> {
        vec![rewards_metadata()]
    }

    fn revisions(&self) -> CollectionRevisions {
        self.lifecycle().reward_revisions()
    }

    async fn list(&self, collection: &CollectionId) -> CollectionOutcome<Vec<CollectionItem>> {
        let broadcaster_id = self.rewards_broadcaster(collection)?;
        let (all, manageable) = tokio::try_join!(
            self.reward_call(
                list_request(broadcaster_id.clone(), false),
                RewardCall::List,
            ),
            self.reward_call(list_request(broadcaster_id, true), RewardCall::List),
        )?;
        let owned: HashSet<&str> = rows(&manageable).filter_map(row_id).collect();
        Ok(rows(&all)
            .filter_map(|row| {
                let is_owned = row_id(row).is_some_and(|id| owned.contains(id));
                item_from_row(row, is_owned)
            })
            .collect())
    }

    async fn create(
        &self,
        collection: &CollectionId,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem> {
        let broadcaster_id = self.rewards_broadcaster(collection)?;
        let body = RewardDraft::from_values(values)?.into_body(RewardCall::Create);
        self.write_reward(create_request(broadcaster_id, body), RewardCall::Create)
            .await
    }

    async fn update(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem> {
        let broadcaster_id = self.rewards_broadcaster(collection)?;
        let body = RewardDraft::from_values(values)?.into_body(RewardCall::Modify);
        self.write_reward(
            update_request(broadcaster_id, item.as_str(), body).expect_status(NOT_FOUND),
            RewardCall::Modify,
        )
        .await
    }

    async fn delete(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
    ) -> CollectionOutcome<()> {
        let broadcaster_id = self.rewards_broadcaster(collection)?;
        self.reward_call(
            delete_request(broadcaster_id, item.as_str()).expect_status(NOT_FOUND),
            RewardCall::Modify,
        )
        .await
        .map(|_| ())
    }

    async fn set_toggle(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
        toggle: &str,
        on: bool,
    ) -> CollectionOutcome<CollectionItem> {
        let broadcaster_id = self.rewards_broadcaster(collection)?;
        let body = match toggle {
            ENABLED_TOGGLE => RewardBody::new().enabled(on),
            PAUSED_TOGGLE => RewardBody::new().paused(on),
            other => return Err(unknown_toggle(other)),
        };
        self.write_reward(
            update_request(broadcaster_id, item.as_str(), body).expect_status(NOT_FOUND),
            RewardCall::Modify,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;
    use std::sync::Arc;

    use forge_registry::SubActionRunner;
    use forge_types::{ArgStack, Variant};
    use serde_json::{Value, json};

    use super::*;
    use crate::account::identity::SelfIdentity;
    use crate::helix::{HelixMethod, HelixTransport};
    use crate::sub_actions::{DeleteRewardRunner, RewardToggleRunner, UpdateRewardRunner};
    use crate::test_support::bot_account::RecordingBus;
    use crate::test_support::{
        LiveSetup, MockTransport, Reply, SELF_USER_ID, ScriptedHelix, SeenRequest, TOKEN_SENTINEL,
        live_bundle, make_ctx, reply_template,
    };
    use crate::test_support::{REQUEST_FAIL_KIND, observed_helix_at};
    use forge_types::SubActionOutcome;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const CUSTOM_REWARDS_ROUTE: &str = "/helix/channel_points/custom_rewards";

    const LEAKY_URL: &str = "https://api.twitch.tv/helix/channel_points/custom_rewards";

    async fn bundle_with(
        replies: Vec<Reply>,
        tier: BroadcasterTier,
    ) -> (ScriptedHelix, Arc<TwitchIntegrationBundle>) {
        live_bundle(LiveSetup::connected_as(tier, SELF_USER_ID).answering(replies)).await
    }

    async fn bundle_answering(
        replies: Vec<Reply>,
    ) -> (ScriptedHelix, Arc<TwitchIntegrationBundle>) {
        live_bundle(LiveSetup {
            broadcaster_id: SELF_USER_ID.to_owned(),
            replies,
            ..LiveSetup::default()
        })
        .await
    }

    async fn listing(
        all: Reply,
        manageable: Reply,
    ) -> (ScriptedHelix, Arc<TwitchIntegrationBundle>) {
        let (helix, bundle) = bundle_answering(Vec::new()).await;
        Mock::given(path(CUSTOM_REWARDS_ROUTE))
            .and(query_param("only_manageable_rewards", "true"))
            .respond_with(reply_template(manageable))
            .with_priority(1)
            .mount(helix.server())
            .await;
        Mock::given(path(CUSTOM_REWARDS_ROUTE))
            .respond_with(reply_template(all))
            .with_priority(2)
            .mount(helix.server())
            .await;
        (helix, bundle)
    }

    fn manageable_only(request: &SeenRequest) -> bool {
        request
            .query
            .iter()
            .any(|(key, value)| key == "only_manageable_rewards" && value == "true")
    }

    fn rewards() -> CollectionId {
        CollectionId::new(REWARDS_COLLECTION)
    }

    fn reward_row(id: &str, title: &str) -> Value {
        json!({
            "id": id,
            "title": title,
            "cost": 250,
            "prompt": "say hi",
            "is_enabled": true,
            "is_paused": false,
            "is_user_input_required": true,
            "background_color": "#9147FF",
            "max_per_stream_setting": { "is_enabled": true, "max_per_stream": 3 },
            "max_per_user_per_stream_setting": { "is_enabled": false, "max_per_user_per_stream": 9 },
            "global_cooldown_setting": { "is_enabled": true, "global_cooldown_seconds": 60 },
        })
    }

    fn rows_of(rows: Vec<Value>) -> Result<Value, TwitchError> {
        Ok(json!({ "data": rows }))
    }

    fn http(status: StatusCode, message: &str) -> Result<Value, TwitchError> {
        Err(TwitchError::Http {
            status: status.as_u16(),
            body: json!({ "error": "x", "status": status.as_u16(), "message": message })
                .to_string(),
        })
    }

    fn draft() -> BTreeMap<String, QuickActionFieldValue> {
        BTreeMap::from([
            (
                TITLE_KEY.to_owned(),
                QuickActionFieldValue::Text("  Hydrate!  ".to_owned()),
            ),
            (COST_KEY.to_owned(), QuickActionFieldValue::Int(500)),
            (
                PROMPT_KEY.to_owned(),
                QuickActionFieldValue::Text(String::new()),
            ),
            (
                IS_USER_INPUT_REQUIRED_KEY.to_owned(),
                QuickActionFieldValue::Toggle(true),
            ),
            (
                BACKGROUND_COLOR_KEY.to_owned(),
                QuickActionFieldValue::Text("#00FFaa".to_owned()),
            ),
            (MAX_PER_STREAM_KEY.to_owned(), QuickActionFieldValue::Int(5)),
            (
                MAX_PER_USER_PER_STREAM_KEY.to_owned(),
                QuickActionFieldValue::Int(0),
            ),
            (
                GLOBAL_COOLDOWN_SECONDS_KEY.to_owned(),
                QuickActionFieldValue::Int(30),
            ),
        ])
    }

    fn with(key: &str, value: QuickActionFieldValue) -> BTreeMap<String, QuickActionFieldValue> {
        let mut values = draft();
        values.insert(key.to_owned(), value);
        values
    }

    fn text(s: &str) -> QuickActionFieldValue {
        QuickActionFieldValue::Text(s.to_owned())
    }

    fn query(request: &SeenRequest) -> Vec<(String, String)> {
        request.query.clone()
    }

    fn pair(key: &str, value: &str) -> (String, String) {
        (key.to_owned(), value.to_owned())
    }

    fn invalid_unfielded(message: forge_types::MessageCode) -> CollectionFailure {
        CollectionFailure::InvalidInput {
            field: None,
            message: message.into(),
        }
    }

    type RunnerFactory = fn(Arc<dyn HelixTransport>, Arc<SelfIdentity>) -> Box<dyn SubActionRunner>;

    #[derive(Debug, Clone, Copy)]
    enum ManagerWrite {
        Update,
        Toggle,
        Delete,
    }

    async fn observed_bundle(
        reply: ResponseTemplate,
    ) -> (
        ScriptedHelix,
        Arc<RecordingBus>,
        Arc<TwitchIntegrationBundle>,
    ) {
        let bus = Arc::new(RecordingBus::default());
        let (helix, bundle) = live_bundle(LiveSetup {
            helix_failures: Some(Arc::clone(&bus) as Arc<dyn forge_events::EventPublisher>),
            ..LiveSetup::connected_as(BroadcasterTier::Affiliate, SELF_USER_ID)
        })
        .await;
        Mock::given(path(CUSTOM_REWARDS_ROUTE))
            .respond_with(reply)
            .mount(helix.server())
            .await;
        (helix, bus, bundle)
    }

    async fn manager_write(
        bundle: &TwitchIntegrationBundle,
        write: ManagerWrite,
    ) -> CollectionOutcome<()> {
        let item = CollectionItemId::new("rw1");
        match write {
            ManagerWrite::Update => bundle.update(&rewards(), &item, &draft()).await.map(|_| ()),
            ManagerWrite::Toggle => bundle
                .set_toggle(&rewards(), &item, PAUSED_TOGGLE, true)
                .await
                .map(|_| ()),
            ManagerWrite::Delete => bundle.delete(&rewards(), &item).await,
        }
    }

    fn twitch_refusal(status: StatusCode, message: &str) -> ResponseTemplate {
        ResponseTemplate::new(status.as_u16())
            .set_body_json(json!({ "error": "x", "status": status.as_u16(), "message": message }))
    }

    mod list {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn marks_unmanageable_rewards_read_only_with_reason() {
            let (_helix, bundle) = listing(
                rows_of(vec![
                    reward_row("owned", "Hydrate"),
                    reward_row("dash", "Stretch"),
                ]),
                rows_of(vec![reward_row("owned", "Hydrate")]),
            )
            .await;

            let items = bundle.list(&rewards()).await.unwrap();

            let access: Vec<(&str, &CollectionItemAccess)> = items
                .iter()
                .map(|item| (item.id.as_str(), &item.access))
                .collect();
            assert_eq!(
                access,
                vec![
                    ("owned", &CollectionItemAccess::Manageable),
                    (
                        "dash",
                        &CollectionItemAccess::ReadOnly {
                            reason: labels::CREATED_OUTSIDE_FORGE.into()
                        }
                    ),
                ]
            );
        }

        #[tokio::test]
        async fn requests_every_reward_of_broadcaster() {
            let (helix, bundle) = listing(rows_of(vec![]), rows_of(vec![])).await;

            bundle.list(&rewards()).await.unwrap();

            let all = helix
                .requests()
                .await
                .into_iter()
                .find(|request| !manageable_only(request))
                .expect("every-reward request sent");
            assert_eq!(
                (all.method, all.path.as_str(), query(&all)),
                (
                    HelixMethod::Get,
                    "/helix/channel_points/custom_rewards",
                    vec![pair("broadcaster_id", SELF_USER_ID)]
                )
            );
        }

        #[tokio::test]
        async fn requests_only_manageable_rewards() {
            let (helix, bundle) = listing(rows_of(vec![]), rows_of(vec![])).await;

            bundle.list(&rewards()).await.unwrap();

            let manageable = helix
                .requests()
                .await
                .into_iter()
                .find(manageable_only)
                .expect("manageable-reward request sent");
            assert_eq!(
                query(&manageable),
                vec![
                    pair("broadcaster_id", SELF_USER_ID),
                    pair("only_manageable_rewards", "true"),
                ]
            );
        }

        #[tokio::test]
        async fn fails_when_manageable_lookup_fails() {
            let (_helix, bundle) = listing(
                rows_of(vec![reward_row("owned", "Hydrate")]),
                http(StatusCode::INTERNAL_SERVER_ERROR, "boom"),
            )
            .await;

            let outcome = bundle.list(&rewards()).await;

            assert_eq!(outcome, Err(CollectionFailure::Transport));
        }

        #[tokio::test]
        async fn skips_rows_without_id() {
            let (_helix, bundle) = listing(
                rows_of(vec![
                    json!({ "title": "ghost" }),
                    reward_row("a", "Hydrate"),
                ]),
                rows_of(vec![]),
            )
            .await;

            let items = bundle.list(&rewards()).await.unwrap();

            let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
            assert_eq!(ids, vec!["a"]);
        }

        #[rstest]
        #[case::enabled_max_per_stream(MAX_PER_STREAM_KEY, 3)]
        #[case::disabled_max_per_user(MAX_PER_USER_PER_STREAM_KEY, 0)]
        #[case::enabled_global_cooldown(GLOBAL_COOLDOWN_SECONDS_KEY, 60)]
        #[tokio::test]
        async fn reads_limit_as_zero_only_when_disabled(#[case] key: &str, #[case] expected: i64) {
            let (_helix, bundle) =
                listing(rows_of(vec![reward_row("a", "Hydrate")]), rows_of(vec![])).await;

            let items = bundle.list(&rewards()).await.unwrap();

            assert_eq!(
                items[0].values.get(key),
                Some(&QuickActionFieldValue::Int(expected))
            );
        }

        #[tokio::test]
        async fn toggles_carry_enabled_and_paused_flags() {
            let mut row = reward_row("a", "Hydrate");
            row["is_enabled"] = json!(false);
            row["is_paused"] = json!(true);
            let (_helix, bundle) = listing(rows_of(vec![row]), rows_of(vec![])).await;

            let items = bundle.list(&rewards()).await.unwrap();

            assert_eq!(
                items[0].toggles,
                BTreeMap::from([
                    (ENABLED_TOGGLE.to_owned(), false),
                    (PAUSED_TOGGLE.to_owned(), true),
                ])
            );
        }

        #[tokio::test]
        async fn refuses_unknown_collection_without_request() {
            let (helix, bundle) = bundle_answering(vec![]).await;

            let outcome = bundle.list(&CollectionId::new("scenes")).await;

            assert_eq!(
                (
                    matches!(
                        outcome,
                        Err(CollectionFailure::InvalidInput { field: None, .. })
                    ),
                    helix.call_count().await
                ),
                (true, 0)
            );
        }

        #[tokio::test]
        async fn reports_forbidden_as_not_eligible() {
            let (_helix, bundle) = bundle_answering(vec![http(StatusCode::FORBIDDEN, "")]).await;

            let outcome = bundle.list(&rewards()).await;

            assert_eq!(outcome, Err(CollectionFailure::NotEligible));
        }

        #[tokio::test]
        async fn reports_not_found_as_transport() {
            let (_helix, bundle) = bundle_answering(vec![http(StatusCode::NOT_FOUND, "")]).await;

            let outcome = bundle.list(&rewards()).await;

            assert_eq!(outcome, Err(CollectionFailure::Transport));
        }

        #[rstest]
        #[case::rate_limited(TwitchError::RateLimited, CollectionFailure::RateLimited)]
        #[case::reauth_required(TwitchError::ReauthRequired, CollectionFailure::Unauthorized)]
        #[case::credentials(TwitchError::Credentials("no token".to_owned()), CollectionFailure::NotConnected)]
        #[case::transport(TwitchError::Transport("timed out".to_owned()), CollectionFailure::Transport)]
        #[case::server_error(
            TwitchError::Http { status: StatusCode::INTERNAL_SERVER_ERROR.as_u16(), body: String::new() },
            CollectionFailure::Transport
        )]
        #[tokio::test]
        async fn maps_transport_level_error_to_coarse_failure(
            #[case] error: TwitchError,
            #[case] expected: CollectionFailure,
        ) {
            let (_helix, bundle) = bundle_answering(Vec::new()).await;

            assert_eq!(bundle.reward_failure(error, RewardCall::List), expected);
        }
    }

    mod create {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn posts_trimmed_draft() {
            let (helix, bundle) =
                bundle_answering(vec![rows_of(vec![reward_row("new", "Hydrate!")])]).await;

            bundle.create(&rewards(), &draft()).await.unwrap();

            let request = helix.request(0).await;
            assert_eq!(
                (
                    request.method,
                    request.path.as_str(),
                    query(&request),
                    request.body
                ),
                (
                    HelixMethod::Post,
                    "/helix/channel_points/custom_rewards",
                    vec![pair("broadcaster_id", SELF_USER_ID)],
                    Some(json!({
                        "title": "Hydrate!",
                        "cost": 500,
                        "is_user_input_required": true,
                        "background_color": "#00FFaa",
                        "is_max_per_stream_enabled": true,
                        "max_per_stream": 5,
                        "is_max_per_user_per_stream_enabled": false,
                        "is_global_cooldown_enabled": true,
                        "global_cooldown_seconds": 30,
                    })),
                )
            );
        }

        #[tokio::test]
        async fn returns_manageable_item() {
            let (_helix, bundle) =
                bundle_answering(vec![rows_of(vec![reward_row("new", "Hydrate!")])]).await;

            let item = bundle.create(&rewards(), &draft()).await.unwrap();

            assert_eq!(
                (item.id.as_str(), item.access),
                ("new", CollectionItemAccess::Manageable)
            );
        }

        #[tokio::test]
        async fn omits_empty_prompt() {
            let (helix, bundle) =
                bundle_answering(vec![rows_of(vec![reward_row("a", "Hydrate")])]).await;

            bundle.create(&rewards(), &draft()).await.unwrap();

            assert_eq!(helix.request(0).await.body.unwrap().get(PROMPT_KEY), None);
        }

        #[tokio::test]
        async fn defaults_missing_cost() {
            let mut values = draft();
            values.remove(COST_KEY);
            let (helix, bundle) = bundle_answering(vec![rows_of(vec![reward_row("a", "x")])]).await;

            bundle.create(&rewards(), &values).await.unwrap();

            assert_eq!(
                helix.request(0).await.body.unwrap()[COST_KEY],
                json!(DEFAULT_REWARD_COST)
            );
        }

        #[tokio::test]
        async fn reports_transport_when_answer_has_no_reward_row() {
            let (_helix, bundle) = bundle_answering(vec![Ok(json!({ "data": [] }))]).await;

            let outcome = bundle.create(&rewards(), &draft()).await;

            assert_eq!(outcome, Err(CollectionFailure::Transport));
        }

        #[tokio::test]
        async fn reports_not_found_as_transport() {
            let (_helix, bundle) = bundle_answering(vec![http(StatusCode::NOT_FOUND, "")]).await;

            let outcome = bundle.create(&rewards(), &draft()).await;

            assert_eq!(outcome, Err(CollectionFailure::Transport));
        }

        #[rstest]
        #[case::blank_title(with(TITLE_KEY, text("   ")), TITLE_KEY)]
        #[case::title_one_over_limit(with(TITLE_KEY, text(&"a".repeat(46))), TITLE_KEY)]
        #[case::cyrillic_title_one_over_limit(with(TITLE_KEY, text(&"ї".repeat(46))), TITLE_KEY)]
        #[case::zero_cost(with(COST_KEY, QuickActionFieldValue::Int(0)), COST_KEY)]
        #[case::negative_cost(with(COST_KEY, QuickActionFieldValue::Int(-1)), COST_KEY)]
        #[case::prompt_one_over_limit(with(PROMPT_KEY, text(&"p".repeat(201))), PROMPT_KEY)]
        #[case::color_without_hash(
            with(BACKGROUND_COLOR_KEY, text("9147FF")),
            BACKGROUND_COLOR_KEY
        )]
        #[case::color_too_short(with(BACKGROUND_COLOR_KEY, text("#9147F")), BACKGROUND_COLOR_KEY)]
        #[case::color_not_hex(with(BACKGROUND_COLOR_KEY, text("#GG47FF")), BACKGROUND_COLOR_KEY)]
        #[case::negative_max_per_stream(with(MAX_PER_STREAM_KEY, QuickActionFieldValue::Int(-1)), MAX_PER_STREAM_KEY)]
        #[case::negative_max_per_user(with(MAX_PER_USER_PER_STREAM_KEY, QuickActionFieldValue::Int(-1)), MAX_PER_USER_PER_STREAM_KEY)]
        #[case::negative_cooldown(with(GLOBAL_COOLDOWN_SECONDS_KEY, QuickActionFieldValue::Int(-1)), GLOBAL_COOLDOWN_SECONDS_KEY)]
        #[tokio::test]
        async fn rejects_offending_field_before_any_request(
            #[case] values: BTreeMap<String, QuickActionFieldValue>,
            #[case] expected_field: &str,
        ) {
            let (helix, bundle) = bundle_answering(vec![]).await;

            let outcome = bundle.create(&rewards(), &values).await;

            assert_eq!(
                (
                    matches!(
                        &outcome,
                        Err(CollectionFailure::InvalidInput { field: Some(field), .. })
                            if field == expected_field
                    ),
                    helix.call_count().await
                ),
                (true, 0),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::title_at_limit(with(TITLE_KEY, text(&"a".repeat(45))))]
        #[case::cyrillic_title_at_limit(with(TITLE_KEY, text(&"ї".repeat(45))))]
        #[case::minimum_cost(with(COST_KEY, QuickActionFieldValue::Int(1)))]
        #[case::prompt_at_limit(with(PROMPT_KEY, text(&"p".repeat(200))))]
        #[case::empty_color(with(BACKGROUND_COLOR_KEY, text("")))]
        #[case::zero_max_per_stream(with(MAX_PER_STREAM_KEY, QuickActionFieldValue::Int(0)))]
        #[case::zero_cooldown(with(GLOBAL_COOLDOWN_SECONDS_KEY, QuickActionFieldValue::Int(0)))]
        #[tokio::test]
        async fn sends_draft_on_limit_boundary(
            #[case] values: BTreeMap<String, QuickActionFieldValue>,
        ) {
            let (helix, bundle) = bundle_answering(vec![rows_of(vec![reward_row("a", "x")])]).await;

            let outcome = bundle.create(&rewards(), &values).await;

            assert_eq!(
                (outcome.is_ok(), helix.call_count().await),
                (true, 1),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::duplicate_title(
            http(StatusCode::BAD_REQUEST, "CREATE_CUSTOM_REWARD_DUPLICATE_REWARD"),
            invalid(TITLE_KEY, messages::REWARD_DUPLICATE_TITLE)
        )]
        #[case::automod_rejected(
            http(StatusCode::BAD_REQUEST, "The title failed AutoMod checks"),
            invalid_unfielded(messages::REWARD_AUTOMOD_REJECTED)
        )]
        #[case::too_many_rewards(
            http(StatusCode::BAD_REQUEST, "CREATE_CUSTOM_REWARD_TOO_MANY_REWARDS"),
            CollectionFailure::CapacityReached
        )]
        #[case::per_viewer_limit(
            http(
                StatusCode::BAD_REQUEST,
                "The parameter max_per_user_per_stream is invalid"
            ),
            invalid(MAX_PER_USER_PER_STREAM_KEY, messages::REWARD_REJECTED_PER_VIEWER)
        )]
        #[case::background_color(
            http(StatusCode::BAD_REQUEST, "background_color is malformed"),
            invalid(BACKGROUND_COLOR_KEY, messages::REWARD_REJECTED_COLOR)
        )]
        #[case::unrecognised_message(
            http(StatusCode::BAD_REQUEST, "Something unexpected"),
            invalid_unfielded(messages::REWARD_SETTINGS_REJECTED)
        )]
        #[case::empty_message(
            http(StatusCode::BAD_REQUEST, ""),
            invalid_unfielded(messages::REWARD_SETTINGS_REJECTED)
        )]
        #[case::non_json_body(
            Err(TwitchError::Http { status: StatusCode::BAD_REQUEST.as_u16(), body: "<html>duplicate</html>".to_owned() }),
            invalid_unfielded(messages::REWARD_SETTINGS_REJECTED)
        )]
        #[tokio::test]
        async fn maps_bad_request_to_invalid_input(
            #[case] answer: Result<Value, TwitchError>,
            #[case] expected: CollectionFailure,
        ) {
            let (_helix, bundle) = bundle_answering(vec![answer]).await;

            let outcome = bundle.create(&rewards(), &draft()).await;

            assert_eq!(outcome, Err(expected));
        }

        fn leaky() -> String {
            format!("{LEAKY_URL}?token={TOKEN_SENTINEL}")
        }

        fn http_error(status: StatusCode, body: String) -> TwitchError {
            TwitchError::Http {
                status: status.as_u16(),
                body,
            }
        }

        #[rstest]
        #[case::transport(TwitchError::Transport(leaky()))]
        #[case::credentials(TwitchError::Credentials(leaky()))]
        #[case::duplicate_message(http_error(StatusCode::BAD_REQUEST, json!({ "message": format!("duplicate {}", leaky()) }).to_string()))]
        #[case::title_message(http_error(StatusCode::BAD_REQUEST, json!({ "message": format!("title {}", leaky()) }).to_string()))]
        #[case::bare_message(http_error(StatusCode::BAD_REQUEST, json!({ "message": leaky() }).to_string()))]
        #[case::forbidden_body(http_error(StatusCode::FORBIDDEN, leaky()))]
        #[case::bad_gateway_body(http_error(StatusCode::BAD_GATEWAY, leaky()))]
        #[tokio::test]
        async fn failure_message_omits_token_and_url(#[case] error: TwitchError) {
            let (_helix, bundle) = bundle_answering(Vec::new()).await;

            let shown = bundle.reward_failure(error, RewardCall::Create).to_string();

            assert!(
                !shown.contains(TOKEN_SENTINEL) && !shown.contains("api.twitch.tv"),
                "leaked: {shown}"
            );
        }
    }

    mod update {
        use super::*;

        #[tokio::test]
        async fn patches_reward_named_by_id() {
            let (helix, bundle) =
                bundle_answering(vec![rows_of(vec![reward_row("rw1", "x")])]).await;

            bundle
                .update(&rewards(), &CollectionItemId::new("rw1"), &draft())
                .await
                .unwrap();

            let request = helix.request(0).await;
            assert_eq!(
                (request.method, query(&request)),
                (
                    HelixMethod::Patch,
                    vec![pair("broadcaster_id", SELF_USER_ID), pair("id", "rw1")]
                )
            );
        }

        #[tokio::test]
        async fn sends_empty_prompt_to_clear_it() {
            let (helix, bundle) =
                bundle_answering(vec![rows_of(vec![reward_row("a", "Hydrate")])]).await;

            bundle
                .update(&rewards(), &CollectionItemId::new("a"), &draft())
                .await
                .unwrap();

            assert_eq!(
                helix
                    .request(0)
                    .await
                    .body
                    .unwrap()
                    .get(PROMPT_KEY)
                    .cloned(),
                Some(json!(""))
            );
        }
    }

    mod delete {
        use super::*;

        #[tokio::test]
        async fn sends_bodyless_delete_for_reward() {
            let (helix, bundle) = bundle_answering(vec![Ok(Value::Null)]).await;

            bundle
                .delete(&rewards(), &CollectionItemId::new("rw1"))
                .await
                .unwrap();

            let request = helix.request(0).await;
            assert_eq!(
                (request.method, query(&request), request.body),
                (
                    HelixMethod::Delete,
                    vec![pair("broadcaster_id", SELF_USER_ID), pair("id", "rw1")],
                    None
                )
            );
        }
    }

    mod set_toggle {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::enable(ENABLED_TOGGLE, true, json!({ "is_enabled": true }))]
        #[case::disable(ENABLED_TOGGLE, false, json!({ "is_enabled": false }))]
        #[case::pause(PAUSED_TOGGLE, true, json!({ "is_paused": true }))]
        #[case::resume(PAUSED_TOGGLE, false, json!({ "is_paused": false }))]
        #[tokio::test]
        async fn patches_only_named_flag(
            #[case] toggle: &str,
            #[case] on: bool,
            #[case] expected: Value,
        ) {
            let (helix, bundle) =
                bundle_answering(vec![rows_of(vec![reward_row("rw1", "x")])]).await;

            bundle
                .set_toggle(&rewards(), &CollectionItemId::new("rw1"), toggle, on)
                .await
                .unwrap();

            assert_eq!(helix.request(0).await.body, Some(expected));
        }

        #[tokio::test]
        async fn refuses_unknown_toggle_without_request() {
            let (helix, bundle) = bundle_answering(vec![]).await;

            let outcome = bundle
                .set_toggle(&rewards(), &CollectionItemId::new("rw1"), "in_stock", true)
                .await;

            assert_eq!(
                (
                    matches!(
                        outcome,
                        Err(CollectionFailure::InvalidInput { field: Some(ref key), .. }) if key == "in_stock"
                    ),
                    helix.call_count().await
                ),
                (true, 0)
            );
        }
    }

    mod forbidden {
        use rstest::rstest;

        use super::*;

        async fn forbidding(
            tier: BroadcasterTier,
            message: &str,
        ) -> (ScriptedHelix, Arc<TwitchIntegrationBundle>) {
            bundle_with(
                (0..3)
                    .map(|_| http(StatusCode::FORBIDDEN, message))
                    .collect(),
                tier,
            )
            .await
        }

        #[rstest]
        #[case::affiliate(BroadcasterTier::Affiliate, "", CollectionFailure::NotEligible)]
        #[case::partner(BroadcasterTier::Partner, "", CollectionFailure::NotEligible)]
        #[case::standard(BroadcasterTier::Standard, "", CollectionFailure::NotEligible)]
        #[case::capacity_message(
            BroadcasterTier::Affiliate,
            "maximum number of rewards reached",
            CollectionFailure::CapacityReached
        )]
        #[tokio::test]
        async fn create_maps_by_tier_and_message(
            #[case] tier: BroadcasterTier,
            #[case] message: &str,
            #[case] expected: CollectionFailure,
        ) {
            let (_helix, bundle) = forbidding(tier, message).await;

            let outcome = bundle.create(&rewards(), &draft()).await;

            assert_eq!(outcome, Err(expected));
        }

        #[rstest]
        #[case::affiliate(BroadcasterTier::Affiliate, "", CollectionFailure::NotOwned)]
        #[case::partner(BroadcasterTier::Partner, "", CollectionFailure::NotOwned)]
        #[case::standard(BroadcasterTier::Standard, "", CollectionFailure::NotEligible)]
        #[case::capacity_message(
            BroadcasterTier::Affiliate,
            "maximum number of rewards reached",
            CollectionFailure::NotOwned
        )]
        #[tokio::test]
        async fn modify_maps_by_tier(
            #[case] tier: BroadcasterTier,
            #[case] message: &str,
            #[case] expected: CollectionFailure,
        ) {
            let (_helix, bundle) = forbidding(tier, message).await;
            let item = CollectionItemId::new("rw1");

            let update = bundle.update(&rewards(), &item, &draft()).await;
            let delete = bundle.delete(&rewards(), &item).await;
            let toggle = bundle
                .set_toggle(&rewards(), &item, ENABLED_TOGGLE, false)
                .await;

            assert_eq!(
                (update.map(|_| ()), delete, toggle.map(|_| ())),
                (Err(expected.clone()), Err(expected.clone()), Err(expected))
            );
        }
    }

    mod not_found_on_modify {
        use super::*;

        async fn toggled_gone_reward() -> (Arc<TwitchIntegrationBundle>, CollectionOutcome<()>) {
            let (_helix, bundle) = bundle_answering(vec![http(StatusCode::NOT_FOUND, "")]).await;
            let outcome = bundle
                .set_toggle(
                    &rewards(),
                    &CollectionItemId::new("rw1"),
                    PAUSED_TOGGLE,
                    true,
                )
                .await
                .map(|_| ());
            (bundle, outcome)
        }

        #[tokio::test]
        async fn reports_reward_gone() {
            let (_, outcome) = toggled_gone_reward().await;

            assert_eq!(outcome, Err(reward_gone()));
        }

        #[tokio::test]
        async fn bumps_revision() {
            let (_helix, bundle) = bundle_answering(vec![http(StatusCode::NOT_FOUND, "")]).await;
            let mut revisions = bundle.revisions();

            let _gone = bundle
                .set_toggle(
                    &rewards(),
                    &CollectionItemId::new("rw1"),
                    PAUSED_TOGGLE,
                    true,
                )
                .await;

            assert_eq!(
                tokio::time::timeout(std::time::Duration::ZERO, revisions.changed()).await,
                Ok(forge_platform_core::RevisionWait::Changed)
            );
        }
    }

    mod request_fail {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::update(ManagerWrite::Update)]
        #[case::toggle(ManagerWrite::Toggle)]
        #[case::delete(ManagerWrite::Delete)]
        #[tokio::test]
        async fn skipped_when_reward_already_gone(#[case] write: ManagerWrite) {
            let (_helix, bus, bundle) =
                observed_bundle(twitch_refusal(StatusCode::NOT_FOUND, "Not Found")).await;

            let outcome = manager_write(&bundle, write).await;

            assert_eq!(
                (outcome, bus.of_kind(REQUEST_FAIL_KIND).len()),
                (Err(reward_gone()), 0)
            );
        }

        #[rstest]
        #[case::update(ManagerWrite::Update)]
        #[case::toggle(ManagerWrite::Toggle)]
        #[case::delete(ManagerWrite::Delete)]
        #[tokio::test]
        async fn published_for_other_refusal(#[case] write: ManagerWrite) {
            let (_helix, bus, bundle) =
                observed_bundle(twitch_refusal(StatusCode::FORBIDDEN, "not owned")).await;

            let outcome = manager_write(&bundle, write).await;

            assert_eq!(
                (outcome, bus.of_kind(REQUEST_FAIL_KIND).len()),
                (Err(CollectionFailure::NotOwned), 1)
            );
        }

        #[rstest]
        #[case::update(|t, i| -> Box<dyn SubActionRunner> { Box::new(UpdateRewardRunner::new(t, i)) })]
        #[case::enable(|t, i| -> Box<dyn SubActionRunner> { Box::new(RewardToggleRunner::enable(t, i)) })]
        #[case::delete(|t, i| -> Box<dyn SubActionRunner> { Box::new(DeleteRewardRunner::new(t, i)) })]
        #[tokio::test]
        async fn published_when_sub_action_hits_missing_reward(#[case] runner: RunnerFactory) {
            let config = BTreeMap::from([
                ("reward_id".to_owned(), Variant::String("rw1".to_owned())),
                ("title".to_owned(), Variant::String("Hi".to_owned())),
            ]);
            let stack = ArgStack::new();
            let server = MockServer::start().await;
            Mock::given(path(CUSTOM_REWARDS_ROUTE))
                .respond_with(twitch_refusal(StatusCode::NOT_FOUND, "Not Found"))
                .mount(&server)
                .await;
            let (transport, bus) = observed_helix_at(&server.uri());
            let runner = runner(transport, crate::test_support::self_identity());

            let (telemetry, _) = runner.execute(&config, &make_ctx(&stack)).await;

            assert_eq!(
                (
                    matches!(telemetry.outcome, SubActionOutcome::Failed(_)),
                    bus.of_kind(REQUEST_FAIL_KIND).len()
                ),
                (true, 1),
                "{:?}",
                telemetry.outcome
            );
        }
    }

    mod sub_action_parity {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::enable(Some((ENABLED_TOGGLE, true)), |t, i| -> Box<dyn SubActionRunner> { Box::new(RewardToggleRunner::enable(t, i)) })]
        #[case::disable(Some((ENABLED_TOGGLE, false)), |t, i| -> Box<dyn SubActionRunner> { Box::new(RewardToggleRunner::disable(t, i)) })]
        #[case::pause(Some((PAUSED_TOGGLE, true)), |t, i| -> Box<dyn SubActionRunner> { Box::new(RewardToggleRunner::pause(t, i)) })]
        #[case::resume(Some((PAUSED_TOGGLE, false)), |t, i| -> Box<dyn SubActionRunner> { Box::new(RewardToggleRunner::resume(t, i)) })]
        #[case::delete(None, |t, i| -> Box<dyn SubActionRunner> { Box::new(DeleteRewardRunner::new(t, i)) })]
        #[tokio::test]
        async fn manager_write_sends_same_request_as_sub_action(
            #[case] toggle: Option<(&str, bool)>,
            #[case] runner: RunnerFactory,
        ) {
            let item = CollectionItemId::new("rw1");
            let config =
                BTreeMap::from([("reward_id".to_owned(), Variant::String("rw1".to_owned()))]);
            let stack = ArgStack::new();
            let runner_transport = Arc::new(MockTransport::returning(Ok(Value::Null)));
            let runner = runner(
                Arc::clone(&runner_transport) as Arc<dyn HelixTransport>,
                crate::test_support::self_identity(),
            );
            runner.execute(&config, &make_ctx(&stack)).await;
            let (helix, bundle) =
                bundle_answering(vec![rows_of(vec![reward_row("rw1", "x")])]).await;
            match toggle {
                Some((key, on)) => {
                    bundle.set_toggle(&rewards(), &item, key, on).await.unwrap();
                }
                None => bundle.delete(&rewards(), &item).await.unwrap(),
            }

            let manager = helix.request(0).await;
            let runner = runner_transport.request(0);
            assert_eq!(
                (
                    manager.method,
                    manager.path.as_str(),
                    manager.query,
                    manager.body
                ),
                (runner.method, runner.path, runner.query, runner.body)
            );
        }
    }

    mod catalog {
        use super::*;

        #[test]
        fn reward_form_codes_are_catalogued() {
            use crate::vocabulary::messages::TWITCH_MESSAGES;
            use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

            let metadata = rewards_metadata();
            let fields: Vec<_> = metadata.fields.iter().map(|field| &field.field).collect();
            let toggles: Vec<_> = metadata
                .toggles
                .iter()
                .map(|toggle| &toggle.label)
                .collect();
            let emitted = emitted_codes(&serde_json::json!((&metadata.label, fields, toggles)));

            assert_eq!(
                (
                    emitted.contains(&labels::REWARD_TITLE_PLACEHOLDER.to_string()),
                    uncatalogued(&emitted, &[TWITCH_MESSAGES])
                ),
                (true, Vec::<String>::new())
            );
        }
    }
}
