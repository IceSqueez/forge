use forge_net::{Gateway, GatewayRequest, GatewayResponse};
use forge_platform_core::PlatformError;
use serde::{Deserialize, Serialize};

use crate::gateway::{RefusalReasons, authorized, json_body, malformed, platform_error};

const REWARDS_PATH: &str = "/channels/rewards";
const REWARD_LABEL: &str = "/channels/rewards/{id}";
const REDEMPTIONS_PATH: &str = "/channels/rewards/redemptions";
const ACCEPT_REDEMPTIONS_PATH: &str = "/channels/rewards/redemptions/accept";
const REJECT_REDEMPTIONS_PATH: &str = "/channels/rewards/redemptions/reject";
const PENDING_STATUS: &str = "pending";
const MAX_REDEMPTION_BATCH: usize = 25;

const REWARDS_REFUSALS: RefusalReasons = RefusalReasons {
    unauthorized: "rewards token rejected (401)",
    forbidden: Some(
        "rewards forbidden (403); check channel:rewards:write scope or reward ownership",
    ),
};

pub struct KickRewards {
    api: Gateway,
}

#[derive(Serialize)]
pub struct CreateRewardParams {
    pub title: String,
    pub cost: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Serialize)]
pub struct UpdateRewardParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Serialize)]
struct RedemptionBatchBody<'a> {
    ids: &'a [String],
}

#[derive(Deserialize)]
struct CreateResponse {
    id: Option<String>,
    data: Option<RewardData>,
}

#[derive(Deserialize)]
struct RewardData {
    id: Option<String>,
}

pub struct RedemptionRecord {
    pub id: String,
    pub reward_id: String,
    pub reward_title: String,
    pub(crate) redeemer_user_id: u64,
    pub(crate) redeemer_username: String,
    pub user_input: String,
}

#[derive(Deserialize)]
struct RedemptionsEnvelope {
    #[serde(default)]
    data: Vec<RedemptionData>,
}

#[derive(Deserialize, Default)]
struct RedemptionData {
    #[serde(default)]
    id: String,
    #[serde(default)]
    reward: RewardRef,
    #[serde(default)]
    redeemer: RedeemerRef,
    #[serde(default)]
    user_input: String,
}

#[derive(Deserialize, Default)]
struct RewardRef {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize, Default)]
struct RedeemerRef {
    #[serde(default)]
    user_id: u64,
    #[serde(default)]
    username: String,
}

impl KickRewards {
    pub fn new(api: Gateway) -> Self {
        Self { api }
    }

    pub async fn create(
        &self,
        params: CreateRewardParams,
        token: &str,
    ) -> Result<Option<String>, PlatformError> {
        let request = authorized(GatewayRequest::post(REWARDS_PATH), token, REWARDS_PATH)
            .body(json_body(&params)?);
        let response = self.send(request).await?;
        match response.json::<CreateResponse>() {
            Ok(created) => Ok(created.id.or_else(|| created.data.and_then(|d| d.id))),
            Err(error) => {
                tracing::debug!(%error, "kick reward create response carried no readable id");
                Ok(None)
            }
        }
    }

    pub async fn update(
        &self,
        reward_id: &str,
        params: UpdateRewardParams,
        token: &str,
    ) -> Result<(), PlatformError> {
        let request = authorized(
            GatewayRequest::patch(reward_path(reward_id)),
            token,
            REWARD_LABEL,
        )
        .body(json_body(&params)?);
        self.send(request).await.map(drop)
    }

    pub async fn delete(&self, reward_id: &str, token: &str) -> Result<(), PlatformError> {
        let request = authorized(
            GatewayRequest::delete(reward_path(reward_id)),
            token,
            REWARD_LABEL,
        );
        self.send(request).await.map(drop)
    }

    pub(crate) async fn accept_redemptions(
        &self,
        ids: &[String],
        token: &str,
    ) -> Result<(), PlatformError> {
        check_redemption_batch("accept_redemptions", ids)?;
        self.post_redemption_batch(ACCEPT_REDEMPTIONS_PATH, ids, token)
            .await
    }

    pub(crate) async fn reject_redemptions(
        &self,
        ids: &[String],
        token: &str,
    ) -> Result<(), PlatformError> {
        check_redemption_batch("reject_redemptions", ids)?;
        self.post_redemption_batch(REJECT_REDEMPTIONS_PATH, ids, token)
            .await
    }

    pub async fn list_pending_redemptions(
        &self,
        token: &str,
    ) -> Result<Vec<RedemptionRecord>, PlatformError> {
        let request = authorized(
            GatewayRequest::get(REDEMPTIONS_PATH),
            token,
            REDEMPTIONS_PATH,
        )
        .query("status", PENDING_STATUS);
        let response = self.send(request).await?;
        let envelope: RedemptionsEnvelope = response.json().map_err(malformed)?;

        Ok(envelope
            .data
            .into_iter()
            .map(|d| RedemptionRecord {
                id: d.id,
                reward_id: d.reward.id,
                reward_title: d.reward.title,
                redeemer_user_id: d.redeemer.user_id,
                redeemer_username: d.redeemer.username,
                user_input: d.user_input,
            })
            .collect())
    }

    async fn post_redemption_batch(
        &self,
        path: &'static str,
        ids: &[String],
        token: &str,
    ) -> Result<(), PlatformError> {
        let request = authorized(GatewayRequest::post(path), token, path)
            .body(json_body(&RedemptionBatchBody { ids })?);
        self.send(request).await.map(drop)
    }

    async fn send(&self, request: GatewayRequest) -> Result<GatewayResponse, PlatformError> {
        self.api
            .send(request)
            .await
            .map_err(|failure| platform_error(failure, REWARDS_REFUSALS))
    }
}

fn reward_path(reward_id: &str) -> String {
    format!("{REWARDS_PATH}/{reward_id}")
}

fn check_redemption_batch(operation: &str, ids: &[String]) -> Result<(), PlatformError> {
    if ids.is_empty() {
        return Err(PlatformError::Refused {
            reason: format!("{operation}: ids list is empty"),
        });
    }
    if ids.len() > MAX_REDEMPTION_BATCH {
        return Err(PlatformError::Refused {
            reason: format!(
                "{operation}: {} ids exceeds the maximum of {MAX_REDEMPTION_BATCH}",
                ids.len()
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn rewards_on(server: &MockServer) -> KickRewards {
        KickRewards::new(crate::test_support::api_at(&server.uri()))
    }

    async fn last_body(server: &MockServer) -> serde_json::Value {
        let reqs = server.received_requests().await.unwrap();
        let body = reqs.last().unwrap().body.clone();
        serde_json::from_slice(&body).unwrap()
    }

    fn minimal_create() -> CreateRewardParams {
        CreateRewardParams {
            title: "Hydrate".to_owned(),
            cost: 500,
            description: None,
        }
    }

    async fn serving(http_method: &str, endpoint: &str, template: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method(http_method))
            .and(path(endpoint))
            .respond_with(template)
            .mount(&server)
            .await;
        server
    }

    mod create {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn posts_only_required_fields() {
            let server = serving(
                "POST",
                "/channels/rewards",
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(serde_json::json!({"id": "x"})),
            )
            .await;

            rewards_on(&server)
                .create(minimal_create(), "tok")
                .await
                .unwrap();

            assert_eq!(
                last_body(&server).await,
                serde_json::json!({ "title": "Hydrate", "cost": 500 })
            );
        }

        #[rstest]
        #[case::top_level_id(
            ResponseTemplate::new(reqwest::StatusCode::CREATED)
                .set_body_json(serde_json::json!({"id": "rw_1"})),
            Some("rw_1")
        )]
        #[case::nested_data_id(
            ResponseTemplate::new(reqwest::StatusCode::CREATED)
                .set_body_json(serde_json::json!({"data": {"id": "rw_2"}})),
            Some("rw_2")
        )]
        #[case::no_id(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({})),
            None
        )]
        #[case::undecodable_body(
            ResponseTemplate::new(reqwest::StatusCode::CREATED).set_body_string("created"),
            None
        )]
        #[tokio::test]
        async fn returns_answered_reward_id(
            #[case] answer: ResponseTemplate,
            #[case] expected: Option<&str>,
        ) {
            let server = serving("POST", "/channels/rewards", answer).await;

            let id = rewards_on(&server).create(minimal_create(), "tok").await;

            assert_eq!(id.unwrap().as_deref(), expected);
        }
    }

    mod update {
        use super::*;

        #[tokio::test]
        async fn patches_only_provided_fields() {
            let server = serving(
                "PATCH",
                "/channels/rewards/rw_9",
                ResponseTemplate::new(reqwest::StatusCode::OK),
            )
            .await;
            let params = UpdateRewardParams {
                title: Some("New".to_owned()),
                cost: None,
                description: None,
            };

            rewards_on(&server)
                .update("rw_9", params, "tok")
                .await
                .unwrap();

            assert_eq!(
                last_body(&server).await,
                serde_json::json!({ "title": "New" })
            );
        }
    }

    mod delete {
        use super::*;

        #[tokio::test]
        async fn targets_reward_id() {
            let server = MockServer::start().await;
            Mock::given(method("DELETE"))
                .and(path("/channels/rewards/rw_9"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;

            let result = rewards_on(&server).delete("rw_9", "tok").await;

            assert!(result.is_ok(), "{result:?}");
        }
    }

    mod redemptions {
        use rstest::rstest;

        use super::*;

        #[derive(Clone, Copy, Debug)]
        enum Decision {
            Accept,
            Reject,
        }

        async fn decide(
            rewards: &KickRewards,
            decision: Decision,
            ids: &[String],
        ) -> Result<(), PlatformError> {
            match decision {
                Decision::Accept => rewards.accept_redemptions(ids, "tok").await,
                Decision::Reject => rewards.reject_redemptions(ids, "tok").await,
            }
        }

        fn ids(n: usize) -> Vec<String> {
            (0..n).map(|i| format!("rd_{i}")).collect()
        }

        #[rstest]
        #[case::accept(Decision::Accept, "/channels/rewards/redemptions/accept")]
        #[case::reject(Decision::Reject, "/channels/rewards/redemptions/reject")]
        #[tokio::test]
        async fn posts_ids_to_decision_endpoint(
            #[case] decision: Decision,
            #[case] endpoint: &str,
        ) {
            let server = serving(
                "POST",
                endpoint,
                ResponseTemplate::new(reqwest::StatusCode::OK),
            )
            .await;
            let batch = vec!["rd_a".to_owned(), "rd_b".to_owned()];

            decide(&rewards_on(&server), decision, &batch)
                .await
                .unwrap();

            assert_eq!(
                last_body(&server).await,
                serde_json::json!({ "ids": ["rd_a", "rd_b"] })
            );
        }

        #[rstest]
        #[case::empty(0)]
        #[case::one_over_limit(MAX_REDEMPTION_BATCH + 1)]
        #[tokio::test]
        async fn refuses_batch_without_request(#[case] size: usize) {
            let server = serving(
                "POST",
                "/channels/rewards/redemptions/accept",
                ResponseTemplate::new(reqwest::StatusCode::OK),
            )
            .await;

            let result = decide(&rewards_on(&server), Decision::Accept, &ids(size)).await;

            assert!(
                matches!(result, Err(PlatformError::Refused { .. })),
                "{result:?}"
            );
            assert!(server.received_requests().await.unwrap().is_empty());
        }

        #[tokio::test]
        async fn sends_batch_at_limit() {
            let server = serving(
                "POST",
                "/channels/rewards/redemptions/accept",
                ResponseTemplate::new(reqwest::StatusCode::OK),
            )
            .await;

            let result = decide(
                &rewards_on(&server),
                Decision::Accept,
                &ids(MAX_REDEMPTION_BATCH),
            )
            .await;

            assert!(result.is_ok(), "{result:?}");
        }
    }

    mod list_pending {
        use super::*;

        async fn pending_from(
            answer: ResponseTemplate,
        ) -> Result<Vec<RedemptionRecord>, PlatformError> {
            let server = serving("GET", "/channels/rewards/redemptions", answer).await;
            rewards_on(&server).list_pending_redemptions("tok").await
        }

        #[tokio::test]
        async fn queries_pending_status() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/channels/rewards/redemptions"))
                .and(query_param("status", "pending"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(serde_json::json!({ "data": [] })),
                )
                .expect(1)
                .mount(&server)
                .await;

            let records = rewards_on(&server)
                .list_pending_redemptions("tok")
                .await
                .unwrap();

            assert!(records.is_empty());
        }

        fn fields(record: &RedemptionRecord) -> (&str, &str, &str, u64, &str, &str) {
            (
                record.id.as_str(),
                record.reward_id.as_str(),
                record.reward_title.as_str(),
                record.redeemer_user_id,
                record.redeemer_username.as_str(),
                record.user_input.as_str(),
            )
        }

        #[tokio::test]
        async fn maps_nested_fields_onto_records() {
            let records = pending_from(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                    "data": [
                        {
                            "id": "rd_1",
                            "reward": { "id": "rw_1", "title": "Hydrate" },
                            "redeemer": { "user_id": 100, "username": "alice" },
                            "user_input": "stay healthy"
                        },
                        {
                            "id": "rd_2",
                            "reward": { "id": "rw_2", "title": "Stretch" },
                            "redeemer": { "user_id": 200, "username": "bob" },
                            "user_input": "do it"
                        }
                    ]
                })),
            )
            .await
            .unwrap();

            assert_eq!(
                records.iter().map(fields).collect::<Vec<_>>(),
                vec![
                    ("rd_1", "rw_1", "Hydrate", 100, "alice", "stay healthy"),
                    ("rd_2", "rw_2", "Stretch", 200, "bob", "do it"),
                ]
            );
        }

        #[tokio::test]
        async fn defaults_missing_redeemer() {
            let records = pending_from(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                    "data": [{
                        "id": "rd_1",
                        "reward": { "id": "rw_1", "title": "Hydrate" },
                        "user_input": "no redeemer block"
                    }]
                })),
            )
            .await
            .unwrap();

            assert_eq!(
                records.iter().map(fields).collect::<Vec<_>>(),
                vec![("rd_1", "rw_1", "Hydrate", 0, "", "no redeemer block")]
            );
        }

        #[tokio::test]
        async fn reports_undecodable_body_as_malformed() {
            let result = pending_from(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("[oops"),
            )
            .await;

            assert!(
                matches!(result, Err(PlatformError::MalformedResponse { .. })),
                "{:?}",
                result.map(|records| records.len())
            );
        }
    }
}
