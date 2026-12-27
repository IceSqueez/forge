use forge_platform_twitch::vocabulary::topics;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_emulator::fakes::twitch::{FakeTwitch, FakeTwitchConfig, MAX_CUSTOM_REWARDS};
use forge_emulator::fixture::TwitchAccount;
use forge_events::EventPublisher;
use forge_platform_core::{
    BuiltinCollections, ChatPlatform, CollectionFailure, CollectionId, CollectionItemAccess,
    CollectionItemId, QuickActionFieldValue, RevisionWait,
};
use forge_platform_twitch::{BroadcasterTier, TwitchIntegrationBundle};
use rstest::rstest;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::support;

const DEADLINE: Duration = Duration::from_secs(30);
const REWARDS_PATH: &str = "/helix/channel_points/custom_rewards";
const REWARD_ADD: &str = topics::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_ADD;
const DASHBOARD_TITLE: &str = "Dashboard hydrate";

struct Forge {
    bundle: Arc<TwitchIntegrationBundle>,
    platform: Arc<dyn ChatPlatform>,
}

impl Forge {
    async fn against(fake: &FakeTwitch, account: &TwitchAccount) -> Self {
        let creds = support::twitch_credentials(account, &account.access_token).await;
        let bus: Arc<dyn EventPublisher> = Arc::new(forge_events::test_support::NullPublisher);
        let (assembly, _) = support::twitch_assembly(fake, account, creds, &bus);
        let session = assembly.open_session().await.unwrap();
        let platform = session.chat_platform();
        let bundle = session.into_bundle().unwrap();
        Self { bundle, platform }
    }

    async fn connect(&self) {
        self.platform.connect().await.unwrap();
    }
}

async fn start(dashboard_rewards: usize) -> (FakeTwitch, Forge) {
    let account = TwitchAccount::default();
    let fake = FakeTwitch::start(FakeTwitchConfig::for_account(&account))
        .await
        .unwrap();
    for index in 0..dashboard_rewards {
        let title = if index == 0 {
            DASHBOARD_TITLE.to_owned()
        } else {
            format!("Dashboard {index}")
        };
        fake.seed_dashboard_reward(&title);
    }
    let forge = Forge::against(&fake, &account).await;
    (fake, forge)
}

fn rewards() -> CollectionId {
    CollectionId::new("rewards")
}

fn draft(title: &str) -> BTreeMap<String, QuickActionFieldValue> {
    BTreeMap::from([
        (
            "title".to_owned(),
            QuickActionFieldValue::Text(title.to_owned()),
        ),
        ("cost".to_owned(), QuickActionFieldValue::Int(300)),
        (
            "prompt".to_owned(),
            QuickActionFieldValue::Text(String::new()),
        ),
        ("max_per_stream".to_owned(), QuickActionFieldValue::Int(2)),
    ])
}

fn authorized(method: reqwest::Method, fake: &FakeTwitch, query: &str) -> reqwest::RequestBuilder {
    support::twitch_authorized(
        &reqwest::Client::new(),
        method,
        format!("{}{REWARDS_PATH}?{query}", fake.api_base_url()),
    )
}

enum ForeignWrite {
    Toggle,
    Delete,
}

mod forge_rewards {
    use super::*;

    #[tokio::test]
    async fn lists_dashboard_reward_read_only_beside_own() {
        let (_fake, forge) = start(1).await;
        let own = forge
            .bundle
            .create(&rewards(), &draft("Stretch"))
            .await
            .unwrap();

        let listed = forge.bundle.list(&rewards()).await.unwrap();

        let access: Vec<(String, bool)> = listed
            .iter()
            .map(|item| {
                (
                    item.title.clone(),
                    item.access == CollectionItemAccess::Manageable,
                )
            })
            .collect();
        assert_eq!(
            access,
            vec![
                (DASHBOARD_TITLE.to_owned(), false),
                (own.title.clone(), true)
            ]
        );
    }

    #[tokio::test]
    async fn puts_duplicate_title_refusal_on_title_field() {
        let (_fake, forge) = start(1).await;

        let outcome = forge
            .bundle
            .create(&rewards(), &draft(&DASHBOARD_TITLE.to_uppercase()))
            .await;

        assert!(
            matches!(
                &outcome,
                Err(CollectionFailure::InvalidInput { field: Some(field), .. }) if field == "title"
            ),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn reports_capacity_when_channel_is_full() {
        let (fake, forge) = start(MAX_CUSTOM_REWARDS).await;

        let outcome = forge
            .bundle
            .create(&rewards(), &draft("One too many"))
            .await;

        assert_eq!(
            (outcome.map(|_| ()), fake.rewards().len()),
            (Err(CollectionFailure::CapacityReached), MAX_CUSTOM_REWARDS)
        );
    }

    #[rstest]
    #[case::toggle(ForeignWrite::Toggle)]
    #[case::delete(ForeignWrite::Delete)]
    #[tokio::test]
    async fn reports_not_owned_for_dashboard_reward(#[case] write: ForeignWrite) {
        let (fake, forge) = start(1).await;
        let dashboard = CollectionItemId::new(fake.rewards()[0].id.clone());
        let mut tiers = forge.bundle.tier_changes();
        forge.connect().await;
        let reached = timeout(
            DEADLINE,
            tiers.wait_for(|tier| tier != BroadcasterTier::Standard),
        )
        .await
        .expect("forge resolved the affiliate tier from the fake");
        assert!(reached, "the bundle outlives the wait");

        let outcome = match write {
            ForeignWrite::Toggle => forge
                .bundle
                .set_toggle(&rewards(), &dashboard, "paused", true)
                .await
                .map(|_| ()),
            ForeignWrite::Delete => forge.bundle.delete(&rewards(), &dashboard).await,
        };

        assert_eq!(outcome, Err(CollectionFailure::NotOwned));
    }

    #[tokio::test]
    async fn update_writes_edited_fields_to_fake() {
        let (fake, forge) = start(0).await;
        let created = forge
            .bundle
            .create(&rewards(), &draft("Hydrate"))
            .await
            .unwrap();

        forge
            .bundle
            .update(&rewards(), &created.id, &draft("Hydrate now"))
            .await
            .unwrap();

        let stored = fake.rewards();
        assert_eq!(
            (stored[0].title.as_str(), stored[0].max_per_stream),
            ("Hydrate now", Some(2))
        );
    }

    #[tokio::test]
    async fn toggle_pauses_own_reward_on_fake() {
        let (fake, forge) = start(0).await;
        let created = forge
            .bundle
            .create(&rewards(), &draft("Hydrate"))
            .await
            .unwrap();

        forge
            .bundle
            .set_toggle(&rewards(), &created.id, "paused", true)
            .await
            .unwrap();

        assert!(fake.rewards()[0].is_paused);
    }

    #[tokio::test]
    async fn delete_removes_own_reward_from_fake() {
        let (fake, forge) = start(0).await;
        let created = forge
            .bundle
            .create(&rewards(), &draft("Hydrate"))
            .await
            .unwrap();

        forge.bundle.delete(&rewards(), &created.id).await.unwrap();

        assert!(fake.rewards().is_empty());
    }

    #[tokio::test]
    async fn own_write_echo_bumps_revision() {
        let (fake, forge) = start(0).await;
        forge.connect().await;
        fake.wait_for("forge's reward-add subscription", DEADLINE, |ledger| {
            ledger
                .subscriptions
                .iter()
                .any(|subscription| subscription.subscription_type == REWARD_ADD)
                .then_some(())
        })
        .await
        .unwrap();
        let mut revisions = forge.bundle.revisions();

        forge
            .bundle
            .create(&rewards(), &draft("Hydrate"))
            .await
            .unwrap();

        assert_eq!(
            timeout(DEADLINE, revisions.changed()).await,
            Ok(RevisionWait::Changed)
        );
    }
}

mod fake_rewards {
    use super::*;

    #[tokio::test]
    async fn delete_answers_no_content() {
        let account = TwitchAccount::default();
        let fake = FakeTwitch::start(FakeTwitchConfig::for_account(&account))
            .await
            .unwrap();
        let created: Value = authorized(
            reqwest::Method::POST,
            &fake,
            &format!("broadcaster_id={}", account.user_id),
        )
        .json(&json!({ "title": "Hydrate", "cost": 1 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let id = created["data"][0]["id"].as_str().unwrap();

        let response = authorized(
            reqwest::Method::DELETE,
            &fake,
            &format!("broadcaster_id={}&id={id}", account.user_id),
        )
        .send()
        .await
        .unwrap();

        assert_eq!(
            (
                response.status(),
                response.bytes().await.unwrap().is_empty()
            ),
            (reqwest::StatusCode::NO_CONTENT, true)
        );
    }

    #[tokio::test]
    async fn only_manageable_listing_hides_rewards_another_app_owns() {
        let account = TwitchAccount::default();
        let fake = FakeTwitch::start(FakeTwitchConfig::for_account(&account))
            .await
            .unwrap();
        fake.seed_dashboard_reward(DASHBOARD_TITLE);

        let listed: Value = authorized(
            reqwest::Method::GET,
            &fake,
            &format!(
                "broadcaster_id={}&only_manageable_rewards=true",
                account.user_id
            ),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

        assert_eq!(listed["data"], json!([]));
    }
}
