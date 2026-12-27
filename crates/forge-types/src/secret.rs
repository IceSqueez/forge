use std::fmt;

use serde::{Deserialize, Serialize, Serializer};

use crate::redaction::Redacted;

macro_rules! define_secret {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, PartialEq, Eq, Hash, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn expose(&self) -> &str {
                &self.0
            }

            pub fn serialize_exposed<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                self.0.serialize(serializer)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({:?})", stringify!($name), Redacted)
            }
        }
    )+};
}

define_secret!(
    Secret,
    OAuthToken,
    ClipCapability,
    OverlayCredential,
    RemoteClipId,
);

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: &str = "SENTINEL_SECRET";

    trait ReachesASerializer<Marker> {
        fn probe() {}
    }

    impl<T: ?Sized> ReachesASerializer<()> for T {}
    impl<T: ?Sized + Serialize> ReachesASerializer<u8> for T {}

    macro_rules! refuse_to_compile_if_serializable {
        ($($family:ty),+ $(,)?) => {$(
            const _: fn() = || {
                <$family as ReachesASerializer<_>>::probe();
            };
        )+};
    }

    refuse_to_compile_if_serializable!(
        Secret,
        OAuthToken,
        ClipCapability,
        OverlayCredential,
        RemoteClipId,
    );

    #[derive(Serialize, Deserialize)]
    struct StoredField {
        #[serde(serialize_with = "Secret::serialize_exposed")]
        value: Secret,
    }

    #[rstest::rstest]
    #[case::secret(format!("{:?}", Secret::new(SENTINEL)), "Secret")]
    #[case::oauth_token(format!("{:?}", OAuthToken::new(SENTINEL)), "OAuthToken")]
    #[case::clip_capability(format!("{:?}", ClipCapability::new(SENTINEL)), "ClipCapability")]
    #[case::overlay_credential(
        format!("{:?}", OverlayCredential::new(SENTINEL)),
        "OverlayCredential"
    )]
    #[case::remote_clip_id(format!("{:?}", RemoteClipId::new(SENTINEL)), "RemoteClipId")]
    fn debug_names_type_around_bare_marker(#[case] rendered: String, #[case] name: &str) {
        assert_eq!(rendered, format!("{name}(<redacted>)"));
    }

    mod stored_field {
        use super::*;

        #[rstest::rstest]
        #[case::plain(r#"{"value":"plain"}"#)]
        #[case::empty(r#"{"value":""}"#)]
        #[case::escapes(r#"{"value":"quote\" back\\ line\n"}"#)]
        #[case::unicode(r#"{"value":"токен-🔑"}"#)]
        fn keeps_exact_bytes_of_plain_string(#[case] stored: &str) {
            let parsed: StoredField = serde_json::from_str(stored).unwrap();
            assert_eq!(serde_json::to_string(&parsed).unwrap(), stored);
        }

        #[rstest::rstest]
        #[case::number(r#"{"value":42}"#)]
        #[case::null(r#"{"value":null}"#)]
        #[case::array(r#"{"value":["x"]}"#)]
        fn refuses_value_that_is_not_string(#[case] stored: &str) {
            assert!(serde_json::from_str::<StoredField>(stored).is_err());
        }
    }
}
