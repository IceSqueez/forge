use crate::error::TwitchError;
use async_trait::async_trait;
use forge_platform_core::{
    BanDuration, BanEntry, BanListOutcome, BanListSource, BanListUnavailable, BanPage,
    BanPageToken, RestrictionStatusOutcome, UnbanAbility, ViewerRestriction, distinct_viewer_ids,
};
use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::builtin::TwitchIntegrationBundle;
use crate::helix::{HelixMethod, HelixRequest};

const BANNED_USERS_PATH: &str = "/helix/moderation/banned";
const BROADCASTER_ID_PARAM: &str = "broadcaster_id";
const FIRST_PARAM: &str = "first";
const AFTER_PARAM: &str = "after";
const USER_ID_PARAM: &str = "user_id";
const MAX_PAGE_SIZE: u8 = 100;
const MAX_USER_IDS_PER_LOOKUP: usize = 100;

#[derive(Deserialize)]
struct BannedUsersPage {
    #[serde(default)]
    data: Vec<BannedUserRow>,
    #[serde(default)]
    pagination: Pagination,
}

#[derive(Deserialize, Default)]
struct Pagination {
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct BannedUserRow {
    #[serde(default)]
    user_id: String,
    #[serde(default)]
    user_login: String,
    #[serde(default)]
    user_name: String,
    #[serde(default)]
    expires_at: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    moderator_login: String,
    #[serde(default)]
    moderator_name: String,
}

fn banned_users_request(broadcaster_id: &str, after: Option<&BanPageToken>) -> HelixRequest {
    let request = HelixRequest::new(HelixMethod::Get, BANNED_USERS_PATH)
        .query(BROADCASTER_ID_PARAM, broadcaster_id)
        .query(FIRST_PARAM, MAX_PAGE_SIZE.to_string());
    match after
        .map(BanPageToken::as_str)
        .filter(|raw| !raw.is_empty())
    {
        Some(cursor) => request.query(AFTER_PARAM, cursor),
        None => request,
    }
}

fn restriction_request(broadcaster_id: &str, viewer_ids: &[&str]) -> HelixRequest {
    viewer_ids.iter().fold(
        HelixRequest::new(HelixMethod::Get, BANNED_USERS_PATH)
            .query(BROADCASTER_ID_PARAM, broadcaster_id),
        |request, viewer_id| request.query(USER_ID_PARAM, *viewer_id),
    )
}

fn non_empty(raw: String) -> Option<String> {
    (!raw.is_empty()).then_some(raw)
}

fn parse_instant(raw: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(raw, &Rfc3339).ok()
}

fn duration_of(expires_at: &str) -> Option<BanDuration> {
    if expires_at.is_empty() {
        return Some(BanDuration::Permanent);
    }
    parse_instant(expires_at).map(BanDuration::Until)
}

fn entry_from_row(row: BannedUserRow) -> Option<BanEntry> {
    if row.user_id.is_empty() {
        return None;
    }
    let duration = duration_of(&row.expires_at)?;
    Some(BanEntry {
        name: non_empty(row.user_name)
            .or_else(|| non_empty(row.user_login))
            .unwrap_or_else(|| row.user_id.clone()),
        viewer_id: row.user_id,
        reason: non_empty(row.reason),
        moderator: non_empty(row.moderator_name).or_else(|| non_empty(row.moderator_login)),
        created_at: parse_instant(&row.created_at),
        duration,
        unban: UnbanAbility::Allowed,
    })
}

fn restrictions_from_response(response: serde_json::Value) -> Option<Vec<ViewerRestriction>> {
    let page = serde_json::from_value::<BannedUsersPage>(response).ok()?;
    Some(
        page.data
            .into_iter()
            .filter_map(entry_from_row)
            .map(|entry| ViewerRestriction {
                viewer_id: entry.viewer_id,
                duration: entry.duration,
                unban: entry.unban,
            })
            .collect(),
    )
}

fn page_from_response(response: serde_json::Value) -> BanListOutcome {
    let Ok(page) = serde_json::from_value::<BannedUsersPage>(response) else {
        return BanListOutcome::Unavailable(BanListUnavailable::Transport);
    };
    BanListOutcome::Page(BanPage {
        entries: page.data.into_iter().filter_map(entry_from_row).collect(),
        next: page
            .pagination
            .cursor
            .and_then(non_empty)
            .map(BanPageToken::new),
    })
}

fn unavailability_of(error: &TwitchError) -> BanListUnavailable {
    match error {
        TwitchError::Credentials(_) => BanListUnavailable::NotConnected,
        TwitchError::ReauthRequired => BanListUnavailable::MissingScope,
        TwitchError::Http { status, .. } if *status == forge_net::status::FORBIDDEN => {
            BanListUnavailable::MissingScope
        }
        _ => BanListUnavailable::Transport,
    }
}

#[async_trait]
impl BanListSource for TwitchIntegrationBundle {
    async fn list_bans(&self, after: Option<&BanPageToken>) -> BanListOutcome {
        let broadcaster_id = self.broadcaster_id();
        match self
            .helix()
            .execute(banned_users_request(broadcaster_id, after))
            .await
        {
            Ok(response) => page_from_response(response),
            Err(error) => BanListOutcome::Unavailable(unavailability_of(&error)),
        }
    }

    async fn restriction_status(&self, viewer_ids: &[String]) -> RestrictionStatusOutcome {
        let broadcaster_id = self.broadcaster_id();
        let distinct = distinct_viewer_ids(viewer_ids);
        let mut restrictions = Vec::new();
        for batch in distinct.chunks(MAX_USER_IDS_PER_LOOKUP) {
            let response = match self
                .helix()
                .execute(restriction_request(broadcaster_id, batch))
                .await
            {
                Ok(response) => response,
                Err(error) => {
                    return RestrictionStatusOutcome::Unavailable(unavailability_of(&error));
                }
            };
            let Some(found) = restrictions_from_response(response) else {
                return RestrictionStatusOutcome::Unavailable(BanListUnavailable::Transport);
            };
            restrictions.extend(found);
        }
        RestrictionStatusOutcome::Restricted(restrictions)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_types::OAuthToken;
    use rstest::rstest;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::BroadcasterTier;
    use crate::chat::ChatSessionState;
    use crate::helix::{HelixHttpTransport, HelixTokenRefresher, HelixTokenSource, HelixTransport};
    use crate::test_support::{MockCreds, MockTransport, helix_gateway_at};

    const BROADCASTER: &str = "100000001";
    const VIEWER: &str = "200000042";
    const BANNED_AT: &str = "2026-10-06T10:00:00Z";
    const BANNED_AT_UNIX: i64 = 1_791_280_800;
    const EXPIRES_AT: &str = "2026-10-06T10:10:00Z";

    struct StaleToken;

    #[async_trait]
    impl HelixTokenSource for StaleToken {
        async fn access_token(&self) -> Result<OAuthToken, TwitchError> {
            Ok(OAuthToken::new("stale-token"))
        }
    }

    struct FreshTokenRefresher;

    #[async_trait]
    impl HelixTokenRefresher for FreshTokenRefresher {
        async fn refresh(&self, _failed_token: &OAuthToken) -> Result<OAuthToken, TwitchError> {
            Ok(OAuthToken::new("fresh-token"))
        }
    }

    fn instant(unix: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(unix).unwrap()
    }

    fn row() -> Value {
        json!({
            "user_id": VIEWER,
            "user_login": "alice",
            "user_name": "Alice",
            "expires_at": "",
            "created_at": BANNED_AT,
            "reason": "spam",
            "moderator_id": "300000001",
            "moderator_login": "modbot",
            "moderator_name": "ModBot",
        })
    }

    fn row_with(fields: &[(&str, Value)]) -> Value {
        let mut row = row();
        for (field, value) in fields {
            row[*field] = value.clone();
        }
        row
    }

    fn row_without(field: &str) -> Value {
        let mut row = row();
        row.as_object_mut().unwrap().remove(field);
        row
    }

    fn entry() -> BanEntry {
        BanEntry {
            viewer_id: VIEWER.to_owned(),
            name: "Alice".to_owned(),
            reason: Some("spam".to_owned()),
            moderator: Some("ModBot".to_owned()),
            created_at: Some(instant(BANNED_AT_UNIX)),
            duration: BanDuration::Permanent,
            unban: UnbanAbility::Allowed,
        }
    }

    fn page_of(rows: Vec<Value>, pagination: Value) -> Value {
        json!({ "data": rows, "pagination": pagination })
    }

    fn bundle(
        transport: Arc<dyn HelixTransport>,
        broadcaster_id: &str,
    ) -> Arc<TwitchIntegrationBundle> {
        TwitchIntegrationBundle::for_test(crate::test_support::TestBundle {
            state: ChatSessionState::Connected,
            creds: Arc::new(MockCreds::with_identity()),
            tier: BroadcasterTier::Affiliate,
            transport,
            broadcaster_id: broadcaster_id.to_owned(),
            ..crate::test_support::TestBundle::default()
        })
    }

    fn answering(
        response: Result<Value, TwitchError>,
    ) -> (Arc<MockTransport>, Arc<TwitchIntegrationBundle>) {
        let transport = Arc::new(MockTransport::returning(response));
        let bundle = bundle(
            Arc::clone(&transport) as Arc<dyn HelixTransport>,
            BROADCASTER,
        );
        (transport, bundle)
    }

    async fn page_for(response: Value) -> BanPage {
        let (_transport, bundle) = answering(Ok(response));
        match bundle.list_bans(None).await {
            BanListOutcome::Page(page) => page,
            other => panic!("expected a page, got {other:?}"),
        }
    }

    fn over_http(server: &MockServer) -> Arc<TwitchIntegrationBundle> {
        let transport = HelixHttpTransport::new(
            helix_gateway_at(&server.uri()),
            "test-client".to_owned(),
            Arc::new(StaleToken),
        )
        .with_refresher(Arc::new(FreshTokenRefresher));
        bundle(Arc::new(transport), BROADCASTER)
    }

    fn query_value(request: &HelixRequest, key: &str) -> Option<String> {
        request
            .query
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    }

    fn http(status: reqwest::StatusCode) -> TwitchError {
        TwitchError::Http {
            status: status.as_u16(),
            body: String::new(),
        }
    }

    fn timed_out() -> BanDuration {
        BanDuration::Until(instant(BANNED_AT_UNIX + 600))
    }

    fn ids(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|id| (*id).to_owned()).collect()
    }

    fn numbered_ids(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("2{n:08}")).collect()
    }

    fn user_ids_of(request: &HelixRequest) -> Vec<String> {
        request
            .query
            .iter()
            .filter(|(name, _)| name == "user_id")
            .map(|(_, value)| value.clone())
            .collect()
    }

    fn restricted(viewer_id: &str, duration: BanDuration) -> ViewerRestriction {
        ViewerRestriction {
            viewer_id: viewer_id.to_owned(),
            duration,
            unban: UnbanAbility::Allowed,
        }
    }

    fn sequenced(
        responses: Vec<Result<Value, TwitchError>>,
    ) -> (Arc<MockTransport>, Arc<TwitchIntegrationBundle>) {
        let transport = Arc::new(MockTransport::returning_sequence(responses));
        let bundle = bundle(
            Arc::clone(&transport) as Arc<dyn HelixTransport>,
            BROADCASTER,
        );
        (transport, bundle)
    }

    mod list_bans {
        use super::*;

        #[rstest]
        #[case::permanent_ban(row(), Some(entry()))]
        #[case::timeout(
            row_with(&[("expires_at", json!(EXPIRES_AT))]),
            Some(BanEntry { duration: timed_out(), ..entry() })
        )]
        #[case::timeout_with_offset(
            row_with(&[("expires_at", json!("2026-10-06T13:10:00+03:00"))]),
            Some(BanEntry { duration: timed_out(), ..entry() })
        )]
        #[case::missing_expires_at(row_without("expires_at"), Some(entry()))]
        #[case::unparsable_expires_at(row_with(&[("expires_at", json!("tomorrow"))]), None)]
        #[case::empty_user_id(row_with(&[("user_id", json!(""))]), None)]
        #[case::missing_user_id(row_without("user_id"), None)]
        #[case::empty_reason(
            row_with(&[("reason", json!(""))]),
            Some(BanEntry { reason: None, ..entry() })
        )]
        #[case::moderator_without_display_name(
            row_with(&[("moderator_name", json!(""))]),
            Some(BanEntry { moderator: Some("modbot".to_owned()), ..entry() })
        )]
        #[case::no_moderator(
            row_with(&[("moderator_name", json!("")), ("moderator_login", json!(""))]),
            Some(BanEntry { moderator: None, ..entry() })
        )]
        #[case::user_without_display_name(
            row_with(&[("user_name", json!(""))]),
            Some(BanEntry { name: "alice".to_owned(), ..entry() })
        )]
        #[case::user_without_name_or_login(
            row_with(&[("user_name", json!("")), ("user_login", json!(""))]),
            Some(BanEntry { name: VIEWER.to_owned(), ..entry() })
        )]
        #[case::unparsable_created_at(
            row_with(&[("created_at", json!("long ago"))]),
            Some(BanEntry { created_at: None, ..entry() })
        )]
        #[case::unicode_display_name(
            row_with(&[("user_name", json!("Алиса"))]),
            Some(BanEntry { name: "Алиса".to_owned(), ..entry() })
        )]
        #[tokio::test]
        async fn maps_banned_user_row(#[case] row: Value, #[case] expected: Option<BanEntry>) {
            let page = page_for(page_of(vec![row], json!({}))).await;

            assert_eq!(page.entries, expected.into_iter().collect::<Vec<_>>());
        }

        #[tokio::test]
        async fn drops_unusable_row_keeping_neighbour_order() {
            let first = row_with(&[("user_id", json!("200000001"))]);
            let second = row_with(&[("user_id", json!("200000003"))]);

            let page = page_for(page_of(
                vec![first, row_with(&[("expires_at", json!("soon"))]), second],
                json!({}),
            ))
            .await;

            assert_eq!(
                page.entries
                    .iter()
                    .map(|entry| entry.viewer_id.as_str())
                    .collect::<Vec<_>>(),
                vec!["200000001", "200000003"]
            );
        }

        #[rstest]
        #[case::cursor(
            page_of(vec![row()], json!({ "cursor": "eyJiIjpudWxsfQ" })),
            Some(BanPageToken::new("eyJiIjpudWxsfQ"))
        )]
        #[case::empty_cursor(page_of(vec![row()], json!({ "cursor": "" })), None)]
        #[case::null_cursor(page_of(vec![row()], json!({ "cursor": null })), None)]
        #[case::no_cursor(page_of(vec![row()], json!({})), None)]
        #[case::no_pagination(json!({ "data": [row()] }), None)]
        #[tokio::test]
        async fn turns_pagination_cursor_into_next_token(
            #[case] body: Value,
            #[case] expected: Option<BanPageToken>,
        ) {
            assert_eq!(page_for(body).await.next, expected);
        }

        #[tokio::test]
        async fn requests_full_pages_of_broadcaster() {
            let (transport, bundle) = answering(Ok(page_of(vec![], json!({}))));

            bundle.list_bans(None).await;

            let request = transport.last_request();
            assert_eq!(
                (
                    request.method,
                    request.path,
                    query_value(&request, "broadcaster_id"),
                    query_value(&request, "first"),
                ),
                (
                    HelixMethod::Get,
                    "/helix/moderation/banned",
                    Some(BROADCASTER.to_owned()),
                    Some("100".to_owned()),
                )
            );
        }

        #[rstest]
        #[case::first_page(None, None)]
        #[case::empty_token(Some(BanPageToken::new("")), None)]
        #[case::next_page(
            Some(BanPageToken::new("eyJiIjpudWxsfQ")),
            Some("eyJiIjpudWxsfQ".to_owned())
        )]
        #[tokio::test]
        async fn sends_after_only_for_non_empty_token(
            #[case] token: Option<BanPageToken>,
            #[case] expected_after: Option<String>,
        ) {
            let (transport, bundle) = answering(Ok(page_of(vec![], json!({}))));

            bundle.list_bans(token.as_ref()).await;

            assert_eq!(
                query_value(&transport.last_request(), "after"),
                expected_after
            );
        }

        #[rstest]
        #[case::no_credentials(
            TwitchError::Credentials("no twitch credentials".to_owned()),
            BanListUnavailable::NotConnected
        )]
        #[case::rejected_after_refresh(
            TwitchError::ReauthRequired,
            BanListUnavailable::MissingScope
        )]
        #[case::forbidden(http(reqwest::StatusCode::FORBIDDEN), BanListUnavailable::MissingScope)]
        #[case::bad_request(http(reqwest::StatusCode::BAD_REQUEST), BanListUnavailable::Transport)]
        #[case::not_found(http(reqwest::StatusCode::NOT_FOUND), BanListUnavailable::Transport)]
        #[case::server_error(
            http(reqwest::StatusCode::INTERNAL_SERVER_ERROR),
            BanListUnavailable::Transport
        )]
        #[case::service_unavailable(
            http(reqwest::StatusCode::SERVICE_UNAVAILABLE),
            BanListUnavailable::Transport
        )]
        #[case::rate_limited(TwitchError::RateLimited, BanListUnavailable::Transport)]
        #[case::transport(
            TwitchError::Transport("connection refused".to_owned()),
            BanListUnavailable::Transport
        )]
        #[tokio::test]
        async fn maps_api_failure_to_unavailability(
            #[case] error: TwitchError,
            #[case] expected: BanListUnavailable,
        ) {
            let (_transport, bundle) = answering(Err(error));

            assert_eq!(
                bundle.list_bans(None).await,
                BanListOutcome::Unavailable(expected)
            );
        }

        #[rstest]
        #[case::null(Value::Null)]
        #[case::data_not_list(json!({ "data": "nope" }))]
        #[case::row_not_object(json!({ "data": [42] }))]
        #[case::cursor_not_string(page_of(vec![], json!({ "cursor": 7 })))]
        #[tokio::test]
        async fn reports_transport_when_body_not_banned_users_page(#[case] body: Value) {
            let (_transport, bundle) = answering(Ok(body));

            assert_eq!(
                bundle.list_bans(None).await,
                BanListOutcome::Unavailable(BanListUnavailable::Transport)
            );
        }

        #[tokio::test]
        async fn reports_missing_scope_when_refreshed_token_rejected() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/helix/moderation/banned"))
                .respond_with(ResponseTemplate::new(
                    reqwest::StatusCode::UNAUTHORIZED.as_u16(),
                ))
                .mount(&server)
                .await;
            let bundle = over_http(&server);

            let outcome = bundle.list_bans(None).await;

            assert_eq!(
                outcome,
                BanListOutcome::Unavailable(BanListUnavailable::MissingScope)
            );
        }
    }

    mod restriction_status {
        use super::*;

        fn empty() -> Result<Value, TwitchError> {
            Ok(page_of(vec![], json!({})))
        }

        fn found() -> Result<Value, TwitchError> {
            Ok(page_of(vec![row()], json!({})))
        }

        #[tokio::test]
        async fn queries_banned_endpoint_with_exactly_given_ids() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK.as_u16())
                        .set_body_json(page_of(vec![], json!({}))),
                )
                .mount(&server)
                .await;
            let bundle = over_http(&server);

            bundle
                .restriction_status(&ids(&[VIEWER, "200000043"]))
                .await;

            let requests = server.received_requests().await.unwrap();
            let mut query: Vec<(String, String)> = requests[0]
                .url
                .query_pairs()
                .map(|(name, value)| (name.into_owned(), value.into_owned()))
                .collect();
            query.sort();
            assert_eq!(
                (requests[0].url.path(), query),
                (
                    "/helix/moderation/banned",
                    vec![
                        ("broadcaster_id".to_owned(), BROADCASTER.to_owned()),
                        ("user_id".to_owned(), VIEWER.to_owned()),
                        ("user_id".to_owned(), "200000043".to_owned()),
                    ],
                )
            );
        }

        #[rstest]
        #[case::one(1, vec![1])]
        #[case::hundred(100, vec![100])]
        #[case::hundred_one(101, vec![100, 1])]
        #[case::two_hundred(200, vec![100, 100])]
        #[case::two_hundred_one(201, vec![100, 100, 1])]
        #[tokio::test]
        async fn batches_ids_by_hundred(
            #[case] count: usize,
            #[case] expected_batches: Vec<usize>,
        ) {
            let (transport, bundle) = sequenced(vec![empty(), empty(), empty()]);

            let outcome = bundle.restriction_status(&numbered_ids(count)).await;

            let batches: Vec<usize> = (0..transport.call_count())
                .map(|index| user_ids_of(&transport.request(index)).len())
                .collect();
            assert_eq!(
                (outcome, batches),
                (
                    RestrictionStatusOutcome::Restricted(Vec::new()),
                    expected_batches
                )
            );
        }

        #[tokio::test]
        async fn normalizes_ids_before_query() {
            let (transport, bundle) = answering(empty());

            bundle
                .restriction_status(&ids(&[" 200000002 ", "200000001", "", "   ", "200000002"]))
                .await;

            let mut asked = user_ids_of(&transport.last_request());
            asked.sort();
            assert_eq!(asked, ["200000001", "200000002"]);
        }

        #[rstest]
        #[case::empty(ids(&[]))]
        #[case::blank(ids(&["", "  "]))]
        #[tokio::test]
        async fn reports_nobody_without_request_when_no_usable_ids(#[case] input: Vec<String>) {
            let (transport, bundle) = answering(Err(TwitchError::RateLimited));

            let outcome = bundle.restriction_status(&input).await;

            assert_eq!(
                (outcome, transport.call_count()),
                (RestrictionStatusOutcome::Restricted(Vec::new()), 0)
            );
        }

        #[tokio::test]
        async fn maps_permanent_bans_with_timeouts() {
            let (_transport, bundle) = answering(Ok(page_of(
                vec![
                    row_with(&[("user_id", json!("200000001"))]),
                    row_with(&[
                        ("user_id", json!("200000002")),
                        ("expires_at", json!(EXPIRES_AT)),
                    ]),
                ],
                json!({}),
            )));

            let outcome = bundle
                .restriction_status(&ids(&["200000001", "200000002"]))
                .await;

            assert_eq!(
                outcome,
                RestrictionStatusOutcome::Restricted(vec![
                    restricted("200000001", BanDuration::Permanent),
                    restricted("200000002", timed_out()),
                ])
            );
        }

        #[tokio::test]
        async fn drops_unusable_rows() {
            let (_transport, bundle) = answering(Ok(page_of(
                vec![
                    row_with(&[("user_id", json!(""))]),
                    row_with(&[
                        ("user_id", json!("200000002")),
                        ("expires_at", json!("soon")),
                    ]),
                    row_with(&[("user_id", json!("200000003"))]),
                ],
                json!({}),
            )));

            let outcome = bundle
                .restriction_status(&ids(&["200000002", "200000003"]))
                .await;

            assert_eq!(
                outcome,
                RestrictionStatusOutcome::Restricted(vec![restricted(
                    "200000003",
                    BanDuration::Permanent
                )])
            );
        }

        #[tokio::test]
        async fn merges_rows_of_every_batch() {
            let viewers = numbered_ids(101);
            let (_transport, bundle) = sequenced(vec![
                Ok(page_of(
                    vec![row_with(&[("user_id", json!(viewers[0]))])],
                    json!({}),
                )),
                Ok(page_of(
                    vec![row_with(&[("user_id", json!(viewers[100]))])],
                    json!({}),
                )),
            ]);

            let outcome = bundle.restriction_status(&viewers).await;

            assert_eq!(
                outcome,
                RestrictionStatusOutcome::Restricted(vec![
                    restricted(&viewers[0], BanDuration::Permanent),
                    restricted(&viewers[100], BanDuration::Permanent),
                ])
            );
        }

        #[rstest]
        #[case::first_batch_forbidden(
            vec![Err(http(reqwest::StatusCode::FORBIDDEN)), found()],
            BanListUnavailable::MissingScope
        )]
        #[case::second_batch_forbidden(
            vec![found(), Err(http(reqwest::StatusCode::FORBIDDEN))],
            BanListUnavailable::MissingScope
        )]
        #[case::second_batch_unparsable(
            vec![found(), Ok(json!({ "data": "nope" }))],
            BanListUnavailable::Transport
        )]
        #[tokio::test]
        async fn is_unavailable_when_any_batch_fails(
            #[case] responses: Vec<Result<Value, TwitchError>>,
            #[case] expected: BanListUnavailable,
        ) {
            let (_transport, bundle) = sequenced(responses);

            assert_eq!(
                bundle.restriction_status(&numbered_ids(101)).await,
                RestrictionStatusOutcome::Unavailable(expected)
            );
        }
    }
}
