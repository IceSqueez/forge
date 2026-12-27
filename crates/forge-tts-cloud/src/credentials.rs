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

    fn loaded<T: DeserializeOwned>(saved: &str) -> T {
        serde_json::from_str(saved).expect("a saved bundle loads")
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
        #[case::elevenlabs_with_base(
            r#"{"api_key":"xi-key","base_url":"http://192.0.2.1:8080"}"#,
            saved_back::<ElevenLabsCredentials>
        )]
        #[case::openai(r#"{"api_key":"sk-key","base_url":null}"#, saved_back::<OpenAiCredentials>)]
        #[case::openai_with_base(
            r#"{"api_key":"sk-key","base_url":"https://custom.example.com/v1"}"#,
            saved_back::<OpenAiCredentials>
        )]
        #[case::polly(
            r#"{"access_key_id":"AKID","secret_access_key":"s3cret","region":"us-east-1","base_url":null}"#,
            saved_back::<PollyCredentials>
        )]
        #[case::polly_with_base(
            r#"{"access_key_id":"AKID","secret_access_key":"s3cret","region":"us-east-1","base_url":"http://192.0.2.1:9000"}"#,
            saved_back::<PollyCredentials>
        )]
        fn saves_back_byte_identical(#[case] saved: &str, #[case] round_trip: fn(&str) -> String) {
            assert_eq!(round_trip(saved), saved);
        }

        #[rstest]
        #[case::azure_api_key(
            || loaded::<AzureCredentials>(r#"{"api_key":"az-key","region":"r","base_url":null}"#).api_key,
            "az-key"
        )]
        #[case::elevenlabs_api_key(
            || loaded::<ElevenLabsCredentials>(r#"{"api_key":"xi-key","base_url":null}"#).api_key,
            "xi-key"
        )]
        #[case::openai_api_key(
            || loaded::<OpenAiCredentials>(r#"{"api_key":"sk-key","base_url":null}"#).api_key,
            "sk-key"
        )]
        #[case::polly_access_key_id(
            || loaded::<PollyCredentials>(
                r#"{"access_key_id":"AKID","secret_access_key":"s3cret","region":"us-east-1","base_url":null}"#,
            )
            .access_key_id,
            "AKID"
        )]
        #[case::polly_secret_access_key(
            || loaded::<PollyCredentials>(
                r#"{"access_key_id":"AKID","secret_access_key":"s3cret","region":"us-east-1","base_url":null}"#,
            )
            .secret_access_key,
            "s3cret"
        )]
        fn hands_secret_field_back_to_engine(#[case] field: fn() -> Secret, #[case] value: &str) {
            assert_eq!(field().expose(), value);
        }
    }

    mod debug {
        use super::*;

        #[rstest]
        #[case::azure(|| format!("{:#?}", AzureCredentials {
            api_key: Secret::new(KEY),
            region: "eastus".into(),
            base_url: None,
        }))]
        #[case::elevenlabs(|| format!("{:#?}", ElevenLabsCredentials {
            api_key: Secret::new(KEY),
            base_url: None,
        }))]
        #[case::openai(|| format!("{:#?}", OpenAiCredentials {
            api_key: Secret::new(KEY),
            base_url: None,
        }))]
        #[case::polly(|| format!("{:#?}", PollyCredentials {
            access_key_id: Secret::new(KEY),
            secret_access_key: Secret::new(KEY),
            region: "us-east-1".into(),
            base_url: None,
        }))]
        fn never_shows_key(#[case] rendered: fn() -> String) {
            let debug = rendered();

            assert!(!debug.contains(KEY), "leaked: {debug}");
        }
    }
}
