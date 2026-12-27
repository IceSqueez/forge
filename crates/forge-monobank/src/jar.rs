use forge_types::{CurrencyCode, MoneyAmount, RecoverMutex, Secret};
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::api::MonobankApi;
use crate::currency;
use crate::error::MonobankError;
use crate::wire::JarWire;

const JAR_LIST_REUSE_WINDOW: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct JarId(String);

impl JarId {
    pub fn parse(raw: &str) -> Result<Self, MonobankError> {
        let trimmed = raw.trim();
        let path_safe = trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        if trimmed.is_empty() || !path_safe {
            return Err(MonobankError::InvalidJarId);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for JarId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonobankJar {
    pub id: JarId,
    pub send_id: Option<String>,
    pub title: Option<String>,
    pub currency: Option<CurrencyCode>,
    pub goal: Option<MoneyAmount>,
    pub balance: Option<MoneyAmount>,
}

impl MonobankJar {
    pub(crate) fn from_wire(wire: JarWire) -> Option<Self> {
        let id = JarId::parse(&wire.id).ok()?;
        let known_currency = wire.currency_code.and_then(currency::from_iso_numeric);
        let goal = known_currency.as_ref().and_then(|currency| {
            wire.goal
                .and_then(|goal| u64::try_from(goal).ok())
                .filter(|goal| *goal > 0)
                .and_then(|goal| currency.amount(goal).ok())
        });
        let balance = known_currency.as_ref().and_then(|currency| {
            wire.balance
                .and_then(|balance| u64::try_from(balance).ok())
                .and_then(|balance| currency.amount(balance).ok())
        });
        Some(Self {
            id,
            send_id: wire.send_id.filter(|send_id| !send_id.trim().is_empty()),
            title: wire
                .title
                .map(|title| title.trim().to_owned())
                .filter(|title| !title.is_empty()),
            currency: known_currency.map(|currency| currency.code),
            goal,
            balance,
        })
    }
}

struct JarListing {
    owner: Secret,
    fetched_at: Instant,
    jars: Vec<MonobankJar>,
}

#[derive(Default)]
pub(crate) struct JarDirectory {
    latest: Mutex<Option<JarListing>>,
}

impl JarDirectory {
    pub(crate) async fn jars(
        &self,
        api: &MonobankApi,
        token: &Secret,
    ) -> Result<Vec<MonobankJar>, MonobankError> {
        if let Some(jars) = self.reusable(token) {
            return Ok(jars);
        }
        let jars = api.jars(token).await?;
        *self.lock() = Some(JarListing {
            owner: token.clone(),
            fetched_at: Instant::now(),
            jars: jars.clone(),
        });
        Ok(jars)
    }

    pub(crate) async fn find(
        &self,
        api: &MonobankApi,
        token: &Secret,
        jar_id: &JarId,
    ) -> Result<MonobankJar, MonobankError> {
        self.jars(api, token)
            .await?
            .into_iter()
            .find(|jar| jar.id == *jar_id)
            .ok_or(MonobankError::JarNotFound)
    }

    pub(crate) fn forget(&self) {
        *self.lock() = None;
    }

    fn reusable(&self, token: &Secret) -> Option<Vec<MonobankJar>> {
        self.lock()
            .as_ref()
            .filter(|listing| {
                listing.owner == *token && listing.fetched_at.elapsed() < JAR_LIST_REUSE_WINDOW
            })
            .map(|listing| listing.jars.clone())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<JarListing>> {
        self.latest.lock_recover()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{JarId, MonobankJar};
    use crate::error::MonobankError;
    use crate::wire::JarWire;

    fn jar(overrides: Value) -> Option<MonobankJar> {
        let mut raw = json!({
            "id": "jar-AbC_123",
            "sendId": "jar/abc",
            "title": "На стрім",
            "currencyCode": 980,
            "goal": 1_000_000,
            "balance": 2_500,
        });
        for (key, value) in overrides.as_object().unwrap() {
            raw[key] = value.clone();
        }
        MonobankJar::from_wire(serde_json::from_value::<JarWire>(raw).unwrap())
    }

    mod jar_id {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::mixed_chars("jar-AbC_123", "jar-AbC_123")]
        #[case::padded_is_trimmed("  abc123 \n", "abc123")]
        #[case::single_char("A", "A")]
        fn parses_path_safe_id(#[case] raw: &str, #[case] expected: &str) {
            assert_eq!(
                JarId::parse(raw).ok().as_ref().map(JarId::as_str),
                Some(expected)
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::slash_inside("a/b")]
        #[case::slash_only("/")]
        #[case::parent("..")]
        #[case::parent_prefix("../x")]
        #[case::inner_space("a b")]
        #[case::encoded_slash("a%2Fb")]
        #[case::query("a?b")]
        #[case::fragment("a#b")]
        #[case::dot("a.b")]
        #[case::non_ascii("банка")]
        #[case::backslash("a\\b")]
        fn rejects_path_unsafe_id(#[case] raw: &str) {
            assert!(matches!(
                JarId::parse(raw),
                Err(MonobankError::InvalidJarId)
            ));
        }
    }

    mod from_wire {
        use rstest::rstest;

        use super::*;

        #[test]
        fn drops_jar_with_unsafe_id() {
            assert_eq!(jar(json!({ "id": "../personal" })), None);
        }

        #[test]
        fn goal_reads_minor_units_in_jar_currency() {
            let jar = jar(json!({})).unwrap();
            assert_eq!(
                jar.goal
                    .map(|goal| (goal.micros(), goal.currency().as_str().to_owned())),
                Some((10_000_000_000, "UAH".to_owned()))
            );
        }

        #[rstest]
        #[case::zero_goal(json!({ "goal": 0 }))]
        #[case::negative_goal(json!({ "goal": -5 }))]
        #[case::null_goal(json!({ "goal": null }))]
        #[case::unknown_currency(json!({ "currencyCode": 643 }))]
        #[case::null_currency(json!({ "currencyCode": null }))]
        fn goal_is_none(#[case] overrides: Value) {
            assert_eq!(jar(overrides).unwrap().goal, None);
        }

        #[rstest]
        #[case::funded(2_500, 25_000_000)]
        #[case::empty_is_zero(0, 0)]
        fn balance_reads_minor_units(#[case] balance: i64, #[case] micros: u64) {
            let jar = jar(json!({ "balance": balance })).unwrap();
            assert_eq!(
                jar.balance
                    .map(|balance| (balance.micros(), balance.currency().as_str().to_owned())),
                Some((micros, "UAH".to_owned()))
            );
        }

        #[rstest]
        #[case::negative_balance(json!({ "balance": -1 }))]
        #[case::null_balance(json!({ "balance": null }))]
        #[case::unknown_currency(json!({ "currencyCode": 643 }))]
        fn balance_is_none(#[case] overrides: Value) {
            assert_eq!(jar(overrides).unwrap().balance, None);
        }

        #[test]
        fn unknown_currency_keeps_jar_without_currency() {
            let jar = jar(json!({ "currencyCode": 643 })).unwrap();
            assert_eq!((jar.id.as_str(), jar.currency), ("jar-AbC_123", None));
        }

        #[test]
        fn blank_title_is_none() {
            assert_eq!(jar(json!({ "title": "   " })).unwrap().title, None);
        }

        #[test]
        fn blank_send_id_is_none() {
            assert_eq!(jar(json!({ "sendId": " " })).unwrap().send_id, None);
        }
    }
}
