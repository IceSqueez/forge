use std::fmt;

use serde_json::{Map, Value};

use super::report::SeedReport;
use super::spec::Fixture;
use crate::vocabulary::{FAKE_DONATELLO_TOKEN, FAKE_MONOBANK_TOKEN, REDACTED};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Redactions {
    secrets: Vec<String>,
}

impl fmt::Debug for Redactions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Redactions({} secret(s))", self.secrets.len())
    }
}

impl Redactions {
    pub fn new(secrets: impl IntoIterator<Item = String>) -> Self {
        let mut secrets: Vec<String> = secrets
            .into_iter()
            .filter(|secret| !secret.is_empty())
            .collect();
        secrets.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        secrets.dedup();
        Self { secrets }
    }

    pub fn for_run(fixture: &Fixture, seed: Option<&SeedReport>) -> Self {
        let access_token = fixture
            .twitch
            .as_ref()
            .map(|account| account.access_token.clone());
        let bearer = seed.map(|seed| seed.server.bearer_token.clone());
        let overlay_token = seed.map(|seed| seed.server.overlay_token.clone());
        let overlays = seed
            .into_iter()
            .flat_map(|seed| seed.overlays.iter())
            .map(|overlay| overlay.credential.clone());
        let obs_password = fixture.obs.as_ref().map(|obs| obs.password.clone());
        let vtube_token = fixture.vtube.as_ref().map(|vtube| vtube.token.clone());
        let kick = fixture.kick.iter().flat_map(|kick| {
            [
                kick.access_token.clone(),
                kick.refresh_token.clone(),
                kick.client_secret.clone(),
            ]
        });
        let youtube = fixture
            .youtube
            .iter()
            .flat_map(|youtube| [youtube.access_token.clone(), youtube.refresh_token.clone()]);
        let webhooks = fixture
            .discord_webhooks
            .iter()
            .map(|webhook| webhook.url.clone());
        let fake_tokens = [
            FAKE_DONATELLO_TOKEN.to_owned(),
            FAKE_MONOBANK_TOKEN.to_owned(),
        ];
        Self::new(
            access_token
                .into_iter()
                .chain(webhooks)
                .chain(fake_tokens)
                .chain(bearer)
                .chain(overlay_token)
                .chain(overlays)
                .chain(obs_password)
                .chain(vtube_token)
                .chain(kick)
                .chain(youtube),
        )
    }

    pub fn scrub(&self, text: &str) -> String {
        self.secrets
            .iter()
            .fold(text.to_owned(), |scrubbed, secret| {
                scrubbed.replace(secret.as_str(), REDACTED)
            })
    }

    pub fn scrub_value(&self, value: &mut Value) {
        if self.secrets.is_empty() {
            return;
        }
        match value {
            Value::String(text) => *text = self.scrub(text),
            Value::Array(items) => items.iter_mut().for_each(|item| self.scrub_value(item)),
            Value::Object(fields) => {
                let scrubbed: Map<String, Value> = std::mem::take(fields)
                    .into_iter()
                    .map(|(key, mut field)| {
                        self.scrub_value(&mut field);
                        (self.scrub(&key), field)
                    })
                    .collect();
                *fields = scrubbed;
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use rstest::rstest;

    mod redact {
        use super::*;

        #[test]
        fn replaces_secret_containing_another_whole() {
            let redactions = Redactions::new(["abc".to_owned(), "abcdef".to_owned()]);
            assert_eq!(
                redactions.scrub("x abcdef y abc"),
                "x <redacted> y <redacted>"
            );
        }

        #[test]
        fn ignores_empty_secret() {
            let redactions = Redactions::new([String::new()]);
            assert_eq!(redactions.scrub("plain"), "plain");
        }
    }

    mod redact_json {
        use super::*;

        #[rstest]
        #[case::nested_string(
            json!({ "headers": [ "Bearer s3cret-token" ] }),
            json!({ "headers": [ "Bearer <redacted>" ] })
        )]
        #[case::object_key(
            json!({ "s3cret-token": { "count": 1, "flag": true, "none": null } }),
            json!({ "<redacted>": { "count": 1, "flag": true, "none": null } })
        )]
        fn scrubs_secret_in(#[case] mut value: Value, #[case] expected: Value) {
            let redactions = Redactions::new(["s3cret-token".to_owned()]);
            redactions.scrub_value(&mut value);
            assert_eq!(value, expected);
        }
    }

    mod debug {
        use super::*;

        #[test]
        fn omits_secrets() {
            let redactions = Redactions::new(["debug-visible-secret".to_owned()]);
            let rendered = format!("{redactions:?}");
            assert!(!rendered.contains("debug-visible-secret"), "{rendered}");
        }
    }
}
