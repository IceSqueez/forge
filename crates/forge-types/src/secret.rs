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

    #[test]
    fn debug_names_type_around_bare_marker() {
        let rendered = [
            format!("{:?}", Secret::new(SENTINEL)),
            format!("{:?}", OAuthToken::new(SENTINEL)),
            format!("{:?}", ClipCapability::new(SENTINEL)),
            format!("{:?}", OverlayCredential::new(SENTINEL)),
            format!("{:?}", RemoteClipId::new(SENTINEL)),
        ];
        let expected = [
            "Secret",
            "OAuthToken",
            "ClipCapability",
            "OverlayCredential",
            "RemoteClipId",
        ]
        .map(|name| format!("{name}(<redacted>)"));
        assert_eq!(rendered, expected);
    }

    mod stored_field {
        use super::*;

        #[rstest::rstest]
        #[case::plain(r#"{"value":"plain"}"#)]
        #[case::escapes(r#"{"value":"quote\" back\\ line\n"}"#)]
        fn keeps_exact_bytes_of_plain_string(#[case] stored: &str) {
            let parsed: StoredField = serde_json::from_str(stored).unwrap();
            assert_eq!(serde_json::to_string(&parsed).unwrap(), stored);
        }

        #[test]
        fn refuses_value_that_is_not_string() {
            assert!(serde_json::from_str::<StoredField>(r#"{"value":42}"#).is_err());
        }
    }
}
