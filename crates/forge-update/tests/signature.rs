#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use forge_update::{
    ArtifactKind, Platform, TrustedKeys, UpdateError, parse_version, verify_manifest,
};
use rstest::rstest;

type ErrorCheck = fn(&UpdateError) -> bool;

const TEST_KEY: &str = "RWS0+7RuIDjM/BDQuhL8FdT+3ic+WhaoX5wl1/vemvOb9gMZb5FU6dmr";
const OTHER_KEY: &str = "RWSOtSJsOfPO8WA/kgdNuiJaYi4P66tOr5o57CGD8vRc+dKQUtd77O+2";

const MANIFEST: &[u8] = include_bytes!("fixtures/manifest.json");
const SIGNATURE: &str = include_str!("fixtures/manifest.json.minisig");

fn test_keys() -> TrustedKeys {
    TrustedKeys::from_base64(&[TEST_KEY]).unwrap()
}

fn replace_byte(offset: usize, replacement: u8) -> Vec<u8> {
    let mut body = MANIFEST.to_vec();
    body[offset] = replacement;
    body
}

fn size_digit_offset() -> usize {
    MANIFEST
        .windows(4)
        .position(|window| window == b"1024")
        .unwrap()
        + 3
}

mod verify_manifest {
    use super::*;

    #[test]
    fn yields_signed_version() {
        let offer = verify_manifest(MANIFEST, SIGNATURE, &test_keys()).unwrap();

        assert_eq!(offer.version, parse_version("0.6.2").unwrap());
    }

    #[test]
    fn yields_artifacts() {
        let offer = verify_manifest(MANIFEST, SIGNATURE, &test_keys()).unwrap();

        let artifact = offer
            .artifact_for(Platform::LinuxX64, ArtifactKind::AppImage)
            .expect("the linux appimage entry");
        assert_eq!(
            (
                artifact.name.as_str(),
                artifact.size,
                artifact.sha256.to_string()
            ),
            ("forge-0.6.2-linux-x64.AppImage", 1024, "a".repeat(64)),
        );
    }

    #[test]
    fn accepts_key_second_in_rotation_set() {
        let keys = TrustedKeys::from_base64(&[OTHER_KEY, TEST_KEY]).unwrap();

        assert!(verify_manifest(MANIFEST, SIGNATURE, &keys).is_ok());
    }

    #[rstest]
    #[case::first_byte(replace_byte(0, b'X'))]
    #[case::size_digit(replace_byte(size_digit_offset(), b'5'))]
    #[case::last_byte(replace_byte(MANIFEST.len() - 1, b' '))]
    #[case::appended_newline([MANIFEST, b"\n"].concat())]
    #[case::truncated(MANIFEST[..MANIFEST.len() - 1].to_vec())]
    fn rejects_tampered_body(#[case] body: Vec<u8>) {
        let result = verify_manifest(&body, SIGNATURE, &test_keys());

        assert!(
            matches!(result, Err(UpdateError::UntrustedSignature)),
            "{result:?}"
        );
    }

    #[test]
    fn rejects_untrusted_key() {
        let signature = include_str!("fixtures/manifest.other-key.minisig");

        let result = verify_manifest(MANIFEST, signature, &test_keys());

        assert!(matches!(result, Err(UpdateError::UntrustedSignature)));
    }

    #[test]
    fn rejects_legacy_signature() {
        let signature = include_str!("fixtures/manifest.legacy.minisig");

        let result = verify_manifest(MANIFEST, signature, &test_keys());

        assert!(matches!(result, Err(UpdateError::UntrustedSignature)));
    }

    fn signature_line(index: usize) -> &'static str {
        SIGNATURE.lines().nth(index).unwrap()
    }

    #[rstest]
    #[case::empty(String::new())]
    #[case::garbage("garbage".to_owned())]
    #[case::truncated([signature_line(0), signature_line(1)].join("\n"))]
    #[case::bad_base64(
        [signature_line(0), "!!!not base64!!!", signature_line(2), signature_line(3)].join("\n")
    )]
    #[case::unknown_algorithm(SIGNATURE.replacen("RUS", "RXS", 1))]
    #[case::untagged_comment(SIGNATURE.replacen("\ntrusted comment: ", "\ncomment: ", 1))]
    fn reports_malformed_signature(#[case] signature: String) {
        let result = verify_manifest(MANIFEST, &signature, &test_keys());

        assert!(
            matches!(result, Err(UpdateError::MalformedSignature)),
            "{result:?}"
        );
    }

    #[test]
    fn rejects_signed_version_mismatch() {
        let signature = include_str!("fixtures/manifest.version-0.6.3.minisig");

        let result = verify_manifest(MANIFEST, signature, &test_keys());

        match result {
            Err(UpdateError::VersionMismatch { signed, manifest }) => {
                assert_eq!((signed.as_str(), manifest.as_str()), ("0.6.3", "0.6.2"));
            }
            other => panic!("expected a version mismatch, got {other:?}"),
        }
    }

    #[test]
    fn rejects_comment_without_version() {
        let signature = include_str!("fixtures/manifest.no-version.minisig");

        let result = verify_manifest(MANIFEST, signature, &test_keys());

        assert!(matches!(result, Err(UpdateError::MissingSignedVersion)));
    }

    #[rstest]
    #[case::format_2(
        include_bytes!("fixtures/manifest-format-2.json"),
        include_str!("fixtures/manifest-format-2.json.minisig"),
        |error: &UpdateError| matches!(error, UpdateError::UnsupportedManifestFormat(2)),
    )]
    #[case::traversal_name(
        include_bytes!("fixtures/manifest-traversal-name.json"),
        include_str!("fixtures/manifest-traversal-name.json.minisig"),
        |error: &UpdateError| matches!(error, UpdateError::InvalidArtifactName),
    )]
    #[case::bad_sha256(
        include_bytes!("fixtures/manifest-bad-sha256.json"),
        include_str!("fixtures/manifest-bad-sha256.json.minisig"),
        |error: &UpdateError| matches!(error, UpdateError::MalformedManifest(_)),
    )]
    #[case::not_json(
        include_bytes!("fixtures/manifest-not-json.json"),
        include_str!("fixtures/manifest-not-json.json.minisig"),
        |error: &UpdateError| matches!(error, UpdateError::MalformedManifest(_)),
    )]
    #[case::bad_version(
        include_bytes!("fixtures/manifest-bad-version.json"),
        include_str!("fixtures/manifest-bad-version.json.minisig"),
        |error: &UpdateError| matches!(error, UpdateError::InvalidVersion(raw) if raw == "next"),
    )]
    fn refuses_invalid_signed_content(
        #[case] body: &[u8],
        #[case] signature: &str,
        #[case] expected: ErrorCheck,
    ) {
        let error = verify_manifest(body, signature, &test_keys()).unwrap_err();

        assert!(expected(&error), "{error:?}");
    }
}

mod production_keys {
    use super::*;

    #[test]
    fn reject_test_key_signature() {
        let production = TrustedKeys::production().unwrap();

        let result = verify_manifest(MANIFEST, SIGNATURE, &production);

        assert!(matches!(result, Err(UpdateError::UntrustedSignature)));
    }
}

mod trusted_keys {
    use super::*;

    #[rstest]
    #[case::empty_list(&[])]
    #[case::empty_key(&[""])]
    #[case::text(&["not a minisign key"])]
    #[case::short_key(&[TEST_KEY, "RWQ="])]
    fn refuses(#[case] keys: &[&str]) {
        assert!(matches!(
            TrustedKeys::from_base64(keys),
            Err(UpdateError::InvalidTrustedKey)
        ));
    }
}
