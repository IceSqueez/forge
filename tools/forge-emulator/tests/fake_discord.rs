use std::sync::Arc;

use forge_discord::{DISCORD_CRED_PREFIX, DiscordClient, MentionPolicy};
use forge_emulator::EmulatorError;
use forge_emulator::fakes::discord::{FakeDiscord, UNKNOWN_WEBHOOK_CODE};
use forge_emulator::fixture::{DiscordWebhook, Fixture};
use rstest::rstest;
use serde_json::{Value, json};

use crate::support;
use support::http_status;

use forge_storage::test_support::MemoryCredentials;

const ALERTS: &str = "alerts";

async fn fake() -> (FakeDiscord, String) {
    let fake = FakeDiscord::start(&[ALERTS.to_owned()]).await.unwrap();
    let url = loopback_webhook_url(&fake);
    (fake, url)
}

fn loopback_webhook_url(fake: &FakeDiscord) -> String {
    let saved = fake.webhook_url(ALERTS).unwrap();
    let (_, webhook_route) = saved.split_once("/api/").unwrap();
    let (_, api_base) = fake.endpoint_override();
    format!("{api_base}/{webhook_route}")
}

fn http() -> reqwest::Client {
    reqwest::Client::new()
}

async fn post_wait(url: &str, payload: Value) -> reqwest::Response {
    http()
        .post(format!("{url}?wait=true"))
        .json(&payload)
        .send()
        .await
        .unwrap()
}

fn api_endpoints(fake: &FakeDiscord) -> forge_platform_core::PlatformEndpoints {
    let (variable, api_base) = fake.endpoint_override();
    forge_platform_core::PlatformEndpoints::resolve(&forge_emulator::endpoint_surfaces(), |name| {
        (name == variable).then(|| api_base.clone().into())
    })
    .unwrap()
}

fn forge_client(fake: &FakeDiscord, saved: &str) -> Arc<DiscordClient> {
    let creds = MemoryCredentials::holding(
        &format!("{DISCORD_CRED_PREFIX}{ALERTS}"),
        &json!({ "url": saved }).to_string(),
    );
    let endpoints = api_endpoints(fake);
    DiscordClient::new(
        endpoints.base_url(forge_discord::endpoint_surfaces::DISCORD_API),
        Arc::new(forge_events::test_support::NullPublisher),
        Arc::new(creds),
    )
    .unwrap()
}

fn saved_url(fake: &FakeDiscord) -> String {
    fake.webhook_url(ALERTS).unwrap()
}

mod post {
    use super::*;

    fn role_ping() -> Value {
        json!({
            "content": "<@&42> live",
            "embeds": [{ "title": "Live" }],
            "allowed_mentions": { "parse": ["users", "roles"] }
        })
    }

    async fn post_without_wait(url: &str) -> u16 {
        http()
            .post(url)
            .json(&json!({ "content": "hi" }))
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    #[tokio::test]
    async fn answers_created_message_with_wait() {
        let (fake, url) = fake().await;

        let response = post_wait(&url, role_ping()).await;

        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let message: Value = response.json().await.unwrap();
        assert_eq!(
            (fake.posts()[0].message_id.as_deref(), &message["content"]),
            (message["id"].as_str(), &json!("<@&42> live"))
        );
    }

    #[tokio::test]
    async fn records_payload() {
        let (fake, url) = fake().await;

        post_wait(&url, role_ping()).await;

        let posts = fake.posts();
        assert_eq!(posts.len(), 1);
        let post = &posts[0];
        assert_eq!(post.webhook.as_deref(), Some(ALERTS));
        assert_eq!(post.content.as_deref(), Some("<@&42> live"));
        assert_eq!(post.embeds, [json!({ "title": "Live" })]);
        assert_eq!(
            post.mention_parse(),
            Some(vec!["roles".to_owned(), "users".to_owned()])
        );
    }

    #[tokio::test]
    async fn answers_no_content_without_wait() {
        let (fake, url) = fake().await;

        let status = post_without_wait(&url).await;

        assert_eq!(status, http_status::NO_CONTENT);
        assert!(
            fake.posts()
                .iter()
                .all(|post| !post.wait && post.allowed_mentions.is_none())
        );
    }

    #[tokio::test]
    async fn mints_distinct_message_ids() {
        let (fake, url) = fake().await;

        post_without_wait(&url).await;
        post_without_wait(&url).await;

        let posts = fake.posts();
        assert_ne!(posts[0].message_id, posts[1].message_id);
    }

    #[tokio::test]
    async fn answers_not_found_for_unknown_webhook() {
        let (fake, url) = fake().await;

        let response = post_wait(&format!("{url}-revoked"), json!({ "content": "hi" })).await;

        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = response.json().await.unwrap();
        assert_eq!(
            (&body["code"], fake.posts()[0].webhook.as_deref()),
            (&json!(UNKNOWN_WEBHOOK_CODE), None)
        );
    }

    #[rstest]
    #[case::json("application/json", "{broken")]
    #[case::multipart(
        "multipart/form-data; boundary=edge",
        "--edge\r\nContent-Disposition: form-data; name=\"payload_json\"\r\n\r\n{broken\r\n--edge--\r\n"
    )]
    #[tokio::test]
    async fn records_undecodable_body_as_malformed(
        #[case] content_type: &str,
        #[case] body: &'static str,
    ) {
        let (fake, url) = fake().await;

        let response = http()
            .post(&url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(body)
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let posts = fake.posts();
        assert!(
            posts.len() == 1 && posts[0].body_error.is_some(),
            "{posts:?}"
        );
    }
}

mod rate_limit {
    use super::*;

    #[tokio::test]
    async fn answers_429_with_retry_after() {
        let (fake, url) = fake().await;
        fake.rate_limit_next(0.25);

        let limited = post_wait(&url, json!({ "content": "hi" })).await;

        assert_eq!(limited.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(limited.headers()["retry-after"], "0.25");
        let body: Value = limited.json().await.unwrap();
        assert_eq!(body["retry_after"], 0.25);
    }

    #[tokio::test]
    async fn accepts_after_one_refusal() {
        let (fake, url) = fake().await;
        fake.rate_limit_next(0.25);

        post_wait(&url, json!({ "content": "hi" })).await;
        let second = post_wait(&url, json!({ "content": "hi" })).await;

        assert_eq!(second.status(), reqwest::StatusCode::OK);
        let statuses: Vec<u16> = fake.posts().iter().map(|post| post.status).collect();
        assert_eq!(statuses, [http_status::TOO_MANY_REQUESTS, http_status::OK]);
    }
}

mod message {
    use super::*;

    #[rstest]
    #[case::edit(reqwest::Method::PATCH, reqwest::StatusCode::OK)]
    #[case::delete(reqwest::Method::DELETE, reqwest::StatusCode::NO_CONTENT)]
    #[tokio::test]
    async fn addressed_under_webhook(
        #[case] method: reqwest::Method,
        #[case] expected: reqwest::StatusCode,
    ) {
        let (fake, url) = fake().await;

        let response = http()
            .request(method.clone(), format!("{url}/messages/777"))
            .json(&json!({ "content": "edited", "allowed_mentions": { "parse": ["users"] } }))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), expected);
        let recorded: Vec<(String, Option<String>)> = fake
            .posts()
            .into_iter()
            .map(|post| (post.method, post.message_id))
            .collect();
        assert_eq!(
            recorded,
            [(method.as_str().to_owned(), Some("777".to_owned()))]
        );
    }
}

mod webhook {
    use super::*;

    #[tokio::test]
    async fn refuses_unmodeled_method() {
        let (_fake, url) = fake().await;

        let status = http().patch(&url).send().await.unwrap().status();

        assert_eq!(status.as_u16(), http_status::METHOD_NOT_ALLOWED);
    }
}

mod start {
    use super::*;

    #[rstest]
    #[case::blank(vec!["   ".to_owned()])]
    #[case::repeated(vec![ALERTS.to_owned(), ALERTS.to_owned()])]
    #[tokio::test]
    async fn refuses_webhook_name(#[case] names: Vec<String>) {
        let refused = FakeDiscord::start(&names).await;

        assert!(matches!(
            refused,
            Err(EmulatorError::InvalidFakeConfig { .. })
        ));
    }
}

mod fixture {
    use super::*;

    #[tokio::test]
    async fn seeds_each_webhook_with_accepted_url() {
        let (fake, _) = fake().await;
        let fixture = Fixture {
            discord_webhooks: vec![DiscordWebhook {
                name: ALERTS.to_owned(),
                url: String::new(),
            }],
            ..Fixture::default()
        };

        let addressed = fake.addressed(&fixture);

        let seeded = &addressed.discord_webhooks[0].url;
        assert!(
            Some(seeded) == fake.webhook_url(ALERTS).as_ref()
                && forge_discord::validate_webhook_url(seeded).is_ok(),
            "{seeded}"
        );
    }
}

mod endpoint_override {
    use super::*;

    #[tokio::test]
    async fn points_discord_api_at_fake() {
        let (fake, _) = fake().await;
        let (_, api_base) = fake.endpoint_override();

        let endpoints = api_endpoints(&fake);

        assert_eq!(
            endpoints.base_url(forge_discord::endpoint_surfaces::DISCORD_API),
            api_base
        );
    }
}

mod forge_client {
    use super::*;

    #[tokio::test]
    async fn role_ping_reaches_fake_with_message_id() {
        let (fake, _) = fake().await;
        let client = forge_client(&fake, &saved_url(&fake));

        let message_id = client
            .post_text(
                ALERTS,
                "<@&42> we are live",
                MentionPolicy {
                    allow_users: false,
                    allow_roles: true,
                    allow_everyone: false,
                },
            )
            .await
            .unwrap();

        let post = &fake.posts()[0];
        assert_eq!(
            (post.message_id.as_deref(), post.mention_parse()),
            (Some(message_id.as_str()), Some(vec!["roles".to_owned()]))
        );
    }

    #[tokio::test]
    async fn file_upload_reaches_fake_with_caption() {
        let (fake, _) = fake().await;
        let client = forge_client(&fake, &saved_url(&fake));

        client
            .send_file(
                ALERTS,
                Some("clip"),
                "clip.png",
                &[0, 13, 10, 255],
                MentionPolicy::default(),
            )
            .await
            .unwrap();

        let post = &fake.posts()[0];
        assert_eq!(
            (post.content.as_deref(), post.files.as_slice()),
            (Some("clip"), ["clip.png".to_owned()].as_slice())
        );
    }

    #[tokio::test]
    async fn retries_once_after_rate_limit() {
        let (fake, _) = fake().await;
        fake.rate_limit_next(0.01);
        let client = forge_client(&fake, &saved_url(&fake));

        client
            .post_text(ALERTS, "hi", MentionPolicy::default())
            .await
            .unwrap();

        let statuses: Vec<u16> = fake.posts().iter().map(|post| post.status).collect();
        assert_eq!(statuses, [http_status::TOO_MANY_REQUESTS, http_status::OK]);
    }

    mod revoked_webhook {
        use super::*;

        async fn refused_post(fake: &FakeDiscord) -> forge_discord::DiscordError {
            let revoked = format!("{}-revoked", saved_url(fake));
            forge_client(fake, &revoked)
                .post_text(ALERTS, "hi", MentionPolicy::default())
                .await
                .unwrap_err()
        }

        #[tokio::test]
        async fn surfaces_not_found() {
            let (fake, _) = fake().await;

            let err = refused_post(&fake).await;

            assert!(matches!(
                err,
                forge_discord::DiscordError::BadResponse {
                    status: http_status::NOT_FOUND,
                    ..
                }
            ));
        }

        #[tokio::test]
        async fn error_omits_token() {
            let (fake, _) = fake().await;
            let saved = saved_url(&fake);
            let (_, token) = saved.rsplit_once('/').unwrap();
            assert!(!token.is_empty());

            let err = refused_post(&fake).await;

            assert!(
                !err.to_string().contains(token) && !format!("{err:?}").contains(token),
                "{err:?}"
            );
        }
    }
}
