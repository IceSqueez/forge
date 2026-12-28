use forge_types::Secret;
use serde::{Deserialize, Serialize};

pub const AZURE_CREDENTIAL_ID: &str = "audio:azure";
pub const ELEVENLABS_CREDENTIAL_ID: &str = "audio:elevenlabs";
pub const OPENAI_CREDENTIAL_ID: &str = "audio:openai";
pub const POLLY_CREDENTIAL_ID: &str = "audio:polly";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AzureCredentials {
    #[serde(serialize_with = "Secret::serialize_exposed")]
    pub api_key: Secret,
    pub region: String,
    #[serde(default)]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElevenLabsCredentials {
    #[serde(serialize_with = "Secret::serialize_exposed")]
    pub api_key: Secret,
    #[serde(default)]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAiCredentials {
    #[serde(serialize_with = "Secret::serialize_exposed")]
    pub api_key: Secret,
    #[serde(default)]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PollyCredentials {
    #[serde(serialize_with = "Secret::serialize_exposed")]
    pub access_key_id: Secret,
    #[serde(serialize_with = "Secret::serialize_exposed")]
    pub secret_access_key: Secret,
    pub region: String,
    #[serde(default)]
    pub base_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde::de::DeserializeOwned;

    use super::*;

    const KEY: &str = "cloud-key-sentinel";

    fn saved_back<T: Serialize + DeserializeOwned>(saved: &str) -> String {
        let loaded: T = serde_json::from_str(saved).expect("a saved bundle loads");
        serde_json::to_string(&loaded).unwrap()
    }

    mod saved_bundle {
        use super::*;

        #[rstest]
        #[case::azure(r#"{"api_key":"az-key","region":"eastus","base_url":null}"#, saved_back::<AzureCredentials>)]
        #[case::azure_with_base(
            r#"{"api_key":"az-key","region":"eastus","base_url":"http://192.0.2.1:8080"}"#,
            saved_back::<AzureCredentials>
        )]
        #[case::elevenlabs(r#"{"api_key":"xi-key","base_url":null}"#, saved_back::<ElevenLabsCredentials>)]
        #[case::openai(r#"{"api_key":"sk-key","base_url":null}"#, saved_back::<OpenAiCredentials>)]
        #[case::polly(
            r#"{"access_key_id":"AKID","secret_access_key":"s3cret","region":"us-east-1","base_url":null}"#,
            saved_back::<PollyCredentials>
        )]
        fn saves_back_byte_identical(#[case] saved: &str, #[case] round_trip: fn(&str) -> String) {
            assert_eq!(round_trip(saved), saved);
        }
    }

    mod debug {
        use super::*;

        #[test]
        fn never_shows_key_of_any_provider() {
            let rendered = [
                format!(
                    "{:#?}",
                    AzureCredentials {
                        api_key: Secret::new(KEY),
                        region: "eastus".into(),
                        base_url: None,
                    }
                ),
                format!(
                    "{:#?}",
                    ElevenLabsCredentials {
                        api_key: Secret::new(KEY),
                        base_url: None,
                    }
                ),
                format!(
                    "{:#?}",
                    OpenAiCredentials {
                        api_key: Secret::new(KEY),
                        base_url: None,
                    }
                ),
                format!(
                    "{:#?}",
                    PollyCredentials {
                        access_key_id: Secret::new(KEY),
                        secret_access_key: Secret::new(KEY),
                        region: "us-east-1".into(),
                        base_url: None,
                    }
                ),
            ];

            let leaked: Vec<&String> = rendered
                .iter()
                .filter(|debug| debug.contains(KEY))
                .collect();

            assert!(leaked.is_empty(), "leaked: {leaked:?}");
        }
    }
}
