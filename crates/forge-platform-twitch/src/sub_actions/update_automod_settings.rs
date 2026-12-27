use crate::error::TwitchError;
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const PATH: &str = "/helix/moderation/automod/settings";
const MAX_LEVEL: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutomodLevel {
    Unchanged,
    Level0,
    Level1,
    Level2,
    Level3,
    Level4,
}

impl AutomodLevel {
    fn level(self) -> Option<u8> {
        match self {
            Self::Unchanged => None,
            Self::Level0 => Some(0),
            Self::Level1 => Some(1),
            Self::Level2 => Some(2),
            Self::Level3 => Some(3),
            Self::Level4 => Some(4),
        }
    }
}

impl ConfigChoice for AutomodLevel {
    const ALL: &'static [Self] = &[
        Self::Unchanged,
        Self::Level0,
        Self::Level1,
        Self::Level2,
        Self::Level3,
        Self::Level4,
    ];
    const WIRE_NAMES: &'static [&'static str] = &["unchanged", "0", "1", "2", "3", "4"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Level0 => "0",
            Self::Level1 => "1",
            Self::Level2 => "2",
            Self::Level3 => "3",
            Self::Level4 => "4",
        }
    }
}

const fn level_field(key: &'static str, label: &'static str) -> ChoiceField<AutomodLevel> {
    ChoiceField {
        key,
        label,
        default: AutomodLevel::Unchanged,
    }
}

const OVERALL: ChoiceField<AutomodLevel> = level_field(
    config_keys::OVERALL_LEVEL,
    "Overall Level (overrides individual categories)",
);

const CATEGORIES: [ChoiceField<AutomodLevel>; 8] = [
    level_field(config_keys::AGGRESSION, "Aggression"),
    level_field(config_keys::BULLYING, "Bullying"),
    level_field(config_keys::DISABILITY, "Disability"),
    level_field(config_keys::MISOGYNY, "Misogyny"),
    level_field(
        config_keys::RACE_ETHNICITY_OR_RELIGION,
        "Race, Ethnicity, or Religion",
    ),
    level_field(config_keys::SEX_BASED_TERMS, "Sex-Based Terms"),
    level_field(
        config_keys::SEXUALITY_SEX_OR_GENDER,
        "Sexuality, Sex, or Gender",
    ),
    level_field(config_keys::SWEARING, "Swearing"),
];

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &OVERALL,
    &CATEGORIES[0],
    &CATEGORIES[1],
    &CATEGORIES[2],
    &CATEGORIES[3],
    &CATEGORIES[4],
    &CATEGORIES[5],
    &CATEGORIES[6],
    &CATEGORIES[7],
]);

struct LevelUpdate {
    overall: Option<u8>,
    categories: Vec<(&'static str, Option<u8>)>,
}

impl LevelUpdate {
    fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        let categories = CATEGORIES
            .iter()
            .map(|field| Ok((field.key, field.read(config, args)?.level())))
            .collect::<Result<_, ConfigProblem>>()?;
        Ok(Self {
            overall: OVERALL.read(config, args)?.level(),
            categories,
        })
    }

    fn is_empty(&self) -> bool {
        self.overall.is_none() && self.categories.iter().all(|(_, level)| level.is_none())
    }
}

pub(crate) struct UpdateAutomodSettingsRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl UpdateAutomodSettingsRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn apply(&self, update: &LevelUpdate) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        if update.is_empty() {
            return SubActionOutcome::Success;
        }
        let body = if let Some(level) = update.overall {
            serde_json::json!({ config_keys::OVERALL_LEVEL: level })
        } else {
            let current = match self.fetch_current(&user_id).await {
                Ok(c) => c,
                Err(e) => return step_failure::failed(&e),
            };
            let mut map = serde_json::Map::new();
            for (key, override_level) in &update.categories {
                let Some(level) = override_level.or_else(|| current_level(&current, key)) else {
                    return SubActionOutcome::Failed(messages::response_field_missing(key).into());
                };
                map.insert((*key).to_owned(), level.into());
            }
            serde_json::Value::Object(map)
        };
        let request = HelixRequest::new(HelixMethod::Put, PATH)
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id)
            .body(body);
        step_failure::outcome(&self.transport.execute(request).await)
    }

    async fn fetch_current(&self, user_id: &str) -> Result<serde_json::Value, TwitchError> {
        let request = HelixRequest::new(HelixMethod::Get, PATH)
            .query("broadcaster_id", user_id.to_owned())
            .query("moderator_id", user_id.to_owned());
        self.transport.execute(request).await
    }
}

fn current_level(current: &serde_json::Value, key: &str) -> Option<u8> {
    current["data"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|s| s[key].as_u64())
        .and_then(|n| u8::try_from(n).ok())
        .filter(|n| *n <= MAX_LEVEL)
}

impl StepCatalogEntry for UpdateAutomodSettingsRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Update AutoMod Settings"
    }
    fn summary(&self) -> &str {
        "Sets the overall AutoMod level or individual filter category levels."
    }
    fn search_text(&self) -> &str {
        "twitch automod settings level filter aggression bullying swearing moderation"
    }
    fn icon_name(&self) -> &str {
        "shield-check"
    }
}

#[async_trait]
impl SubActionRunner for UpdateAutomodSettingsRunner {
    fn id(&self) -> &str {
        sub_action_ids::AUTOMOD_UPDATE_SETTINGS
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let update = match LevelUpdate::read(config, ctx.arg_stack) {
            Ok(update) => update,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(&update).await), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{ArgStack, SubActionOutcome};

    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, assert_failed_with_code, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;

    const OVERALL_KEY: &str = "overall_level";
    const CATEGORY_KEYS: &[&str] = &[
        "aggression",
        "bullying",
        "disability",
        "misogyny",
        "race_ethnicity_or_religion",
        "sex_based_terms",
        "sexuality_sex_or_gender",
        "swearing",
    ];

    fn runner_with(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
    ) -> (Arc<MockTransport>, UpdateAutomodSettingsRunner) {
        crate::test_support::runner_with(responses, UpdateAutomodSettingsRunner::new)
    }

    fn config_with(overrides: &[(&str, &str)]) -> SubActionConfig {
        let (_transport, runner) = runner_with(Vec::new());
        let mut config = runner.default_config();
        for (key, value) in overrides {
            config.insert((*key).to_owned(), Variant::String((*value).to_owned()));
        }
        config
    }

    fn sorted_query(request: &HelixRequest) -> Vec<(String, String)> {
        let mut query = request.query.clone();
        query.sort();
        query
    }

    fn self_moderator_query() -> Vec<(String, String)> {
        vec![
            ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
            ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
        ]
    }

    fn current_levels() -> serde_json::Value {
        serde_json::json!({
            "data": [{
                "aggression": 0,
                "bullying": 2,
                "disability": 0,
                "misogyny": 0,
                "race_ethnicity_or_religion": 4,
                "sex_based_terms": 0,
                "sexuality_sex_or_gender": 0,
                "swearing": 0,
            }]
        })
    }

    async fn run(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
        overrides: &[(&str, &str)],
    ) -> (Arc<MockTransport>, SubActionOutcome) {
        let (transport, runner) = runner_with(responses);
        let (telemetry, _) = runner
            .execute(&config_with(overrides), &make_ctx(&ArgStack::new()))
            .await;
        (transport, telemetry.outcome)
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn skips_request_when_every_level_unchanged() {
            let (transport, outcome) = run(vec![Ok(serde_json::Value::Null)], &[]).await;

            assert_eq!(
                (outcome, transport.call_count()),
                (SubActionOutcome::Success, 0)
            );
        }

        #[tokio::test]
        async fn puts_numeric_overall_level_alone() {
            let (transport, outcome) =
                run(vec![Ok(serde_json::Value::Null)], &[("overall_level", "2")]).await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let request = transport.request(0);
            assert_eq!(
                (
                    transport.call_count(),
                    request.method,
                    request.path,
                    sorted_query(&request),
                    request.body
                ),
                (
                    1,
                    HelixMethod::Put,
                    "/helix/moderation/automod/settings",
                    self_moderator_query(),
                    Some(serde_json::json!({ "overall_level": 2 }))
                )
            );
        }

        #[tokio::test]
        async fn overall_level_overrides_categories() {
            let (transport, _) = run(
                vec![Ok(serde_json::Value::Null)],
                &[("overall_level", "4"), ("swearing", "1")],
            )
            .await;

            assert_eq!(
                (transport.call_count(), transport.request(0).body),
                (1, Some(serde_json::json!({ "overall_level": 4 })))
            );
        }

        #[tokio::test]
        async fn reads_current_levels_before_merging() {
            let (transport, _) = run(
                vec![Ok(current_levels()), Ok(serde_json::Value::Null)],
                &[("aggression", "3")],
            )
            .await;

            let read = transport.request(0);
            assert_eq!(
                (read.method, read.path, sorted_query(&read)),
                (
                    HelixMethod::Get,
                    "/helix/moderation/automod/settings",
                    self_moderator_query()
                )
            );
        }

        #[tokio::test]
        async fn merges_categories_over_current_levels() {
            let (transport, outcome) = run(
                vec![Ok(current_levels()), Ok(serde_json::Value::Null)],
                &[("aggression", "3"), ("swearing", "1")],
            )
            .await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let write = transport.request(1);
            assert_eq!(
                (write.method, write.body),
                (
                    HelixMethod::Put,
                    Some(serde_json::json!({
                        "aggression": 3,
                        "bullying": 2,
                        "disability": 0,
                        "misogyny": 0,
                        "race_ethnicity_or_religion": 4,
                        "sex_based_terms": 0,
                        "sexuality_sex_or_gender": 0,
                        "swearing": 1,
                    }))
                )
            );
        }

        #[rstest]
        #[case::absent(None)]
        #[case::null(Some(serde_json::Value::Null))]
        #[case::above_maximum(Some(serde_json::json!(5)))]
        #[case::overflowing(Some(serde_json::json!(260)))]
        #[case::negative(Some(serde_json::json!(-1)))]
        #[case::text(Some(serde_json::json!("2")))]
        #[tokio::test]
        async fn fails_without_write_on_unusable_current_level(
            #[case] bullying: Option<serde_json::Value>,
        ) {
            let mut current = serde_json::Map::new();
            for key in CATEGORY_KEYS {
                current.insert((*key).to_owned(), serde_json::json!(0));
            }
            current.remove("bullying");
            if let Some(level) = bullying {
                current.insert("bullying".to_owned(), level);
            }

            let (transport, outcome) = run(
                vec![Ok(serde_json::json!({ "data": [current] }))],
                &[("aggression", "3")],
            )
            .await;

            assert_failed_with_code(&outcome, "twitch.response_field_missing");
            assert_eq!(transport.call_count(), 1);
        }

        #[tokio::test]
        async fn fails_without_write_when_current_read_fails() {
            let (transport, outcome) = run(
                vec![Err(TwitchError::Http {
                    status: 500,
                    body: "boom".to_owned(),
                })],
                &[("aggression", "3")],
            )
            .await;

            assert!(matches!(outcome, SubActionOutcome::Failed(_)));
            assert_eq!(transport.call_count(), 1);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::unchanged("unchanged")]
        #[case::level_zero("0")]
        #[case::level_one("1")]
        #[case::level_two("2")]
        #[case::level_three("3")]
        #[case::level_four("4")]
        fn accepts_level_on_every_select(#[case] value: &str) {
            let keys: Vec<(&str, &str)> = std::iter::once(OVERALL_KEY)
                .chain(CATEGORY_KEYS.iter().copied())
                .map(|key| (key, value))
                .collect();
            let (_transport, runner) = runner_with(Vec::new());

            assert!(runner.validate_config(&config_with(&keys)).is_ok());
        }

        #[rstest]
        #[case::overall_above_maximum("overall_level", "5")]
        #[case::category_word("aggression", "high")]
        #[case::category_negative("swearing", "-1")]
        #[case::category_empty("bullying", "")]
        fn rejects_level(#[case] key: &str, #[case] value: &str) {
            let (_transport, runner) = runner_with(Vec::new());

            assert!(
                runner
                    .validate_config(&config_with(&[(key, value)]))
                    .is_err()
            );
        }
    }
}
