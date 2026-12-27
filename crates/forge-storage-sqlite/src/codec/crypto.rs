use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::rand_core::Rng;

use std::path::Path;

use zeroize::Zeroizing;

use crate::error::SqliteStorageError;

const NONCE_LEN: usize = 12;

pub(crate) fn load_or_create_key(path: &Path) -> Result<CredentialsKey, SqliteStorageError> {
    let (key, minted) = load_or_create_file_key(path)?;
    Ok(CredentialsKey {
        key: Zeroizing::new(key),
        minted,
    })
}

pub(crate) struct CredentialsKey {
    pub(crate) key: Zeroizing<[u8; 32]>,
    pub(crate) minted: bool,
}

fn key_file_error(error: impl std::fmt::Display) -> SqliteStorageError {
    SqliteStorageError::KeyFile {
        reason: error.to_string(),
    }
}

pub(crate) fn read_key_file(path: &std::path::Path) -> Result<[u8; 32], SqliteStorageError> {
    let hex = std::fs::read_to_string(path).map_err(key_file_error)?;
    hex_to_key(hex.trim())
}

fn load_or_create_file_key(path: &std::path::Path) -> Result<([u8; 32], bool), SqliteStorageError> {
    if path.exists() {
        return read_key_file(path).map(|key| (key, false));
    }

    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        std::fs::create_dir_all(parent).map_err(key_file_error)?;
    }

    let key = generate_key();
    let staged = unique_staging_path(path);
    write_staged_key(&staged, key_to_hex(&key).as_bytes())?;
    let published = std::fs::hard_link(&staged, path);
    discard_staged(&staged);
    match published {
        Ok(()) => {
            forge_durable::sync_dir(parent.unwrap_or_else(|| std::path::Path::new(".")))
                .map_err(key_file_error)?;
            Ok((key, true))
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            read_key_file(path).map(|existing| (existing, false))
        }
        Err(error) => Err(key_file_error(error)),
    }
}

fn unique_staging_path(path: &std::path::Path) -> std::path::PathBuf {
    static NEXT_STAGING_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let staging_id = NEXT_STAGING_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    path.with_extension(format!("{}-{staging_id}.tmp", std::process::id()))
}

fn discard_staged(path: &std::path::Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(%error, "staged credentials key could not be removed");
    }
}

fn write_staged_key(path: &std::path::Path, contents: &[u8]) -> Result<(), SqliteStorageError> {
    use std::io::Write;

    discard_staged(path);
    let mut file = forge_durable::create_private(path).map_err(key_file_error)?;
    file.write_all(contents).map_err(key_file_error)?;
    file.sync_all().map_err(key_file_error)
}

pub(crate) fn encrypt(
    key: &[u8; 32],
    credential_id: &str,
    plaintext: &str,
) -> Result<(Vec<u8>, Vec<u8>), SqliteStorageError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| SqliteStorageError::Encrypt {
        reason: e.to_string(),
    })?;

    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce_bytes);
    let nonce =
        <&Nonce<_>>::try_from(nonce_bytes.as_slice()).map_err(|e| SqliteStorageError::Encrypt {
            reason: e.to_string(),
        })?;

    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext.as_bytes(),
                aad: credential_id.as_bytes(),
            },
        )
        .map_err(|e| SqliteStorageError::Encrypt {
            reason: e.to_string(),
        })?;

    Ok((ciphertext, nonce_bytes.to_vec()))
}

pub(crate) fn decrypt(
    key: &[u8; 32],
    credential_id: &str,
    ciphertext: &[u8],
    nonce: &[u8],
) -> Result<String, SqliteStorageError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| SqliteStorageError::Decrypt {
        reason: e.to_string(),
    })?;

    let nonce = <&Nonce<_>>::try_from(nonce).map_err(|e| SqliteStorageError::Decrypt {
        reason: e.to_string(),
    })?;

    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: credential_id.as_bytes(),
            },
        )
        .map_err(|e| SqliteStorageError::Decrypt {
            reason: e.to_string(),
        })?;

    String::from_utf8(plaintext)
        .map_err(|e| SqliteStorageError::Decode(format!("utf8 decode: {e}")))
}

fn generate_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    rand::rng().fill_bytes(&mut key);
    key
}

fn key_to_hex(key: &[u8; 32]) -> String {
    forge_types::to_lower_hex(key)
}

fn hex_to_key(hex: &str) -> Result<[u8; 32], SqliteStorageError> {
    let hex = hex.trim();
    if hex.len() != 64 {
        return Err(SqliteStorageError::KeyFile {
            reason: format!("key file corrupt: expected 64 hex chars, got {}", hex.len()),
        });
    }

    let mut key = [0u8; 32];
    for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
        let byte_str = std::str::from_utf8(chunk).map_err(|e| SqliteStorageError::KeyFile {
            reason: e.to_string(),
        })?;
        key[i] = u8::from_str_radix(byte_str, 16).map_err(|e| SqliteStorageError::KeyFile {
            reason: e.to_string(),
        })?;
    }

    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod load_or_create_file_key {
        use super::*;

        #[test]
        fn mints_only_on_first_call() {
            let dir = tempfile::tempdir().unwrap();
            let key_path = dir.path().join("test-credentials-key");

            let (key1, minted_first) = load_or_create_file_key(&key_path).unwrap();
            let (key2, minted_second) = load_or_create_file_key(&key_path).unwrap();

            assert!(minted_first);
            assert!(!minted_second);
            assert_eq!(key1, key2);
        }

        #[cfg(unix)]
        #[test]
        fn writes_owner_only_file() {
            use std::os::unix::fs::PermissionsExt;

            let dir = tempfile::tempdir().unwrap();
            let key_path = dir.path().join("test-credentials-key");

            load_or_create_file_key(&key_path).unwrap();

            let mode = std::fs::metadata(&key_path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        #[test]
        fn converges_on_one_key_when_minting_concurrently() {
            let dir = tempfile::tempdir().unwrap();
            let key_path = std::sync::Arc::new(dir.path().join("test-credentials-key"));
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));

            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let path = key_path.clone();
                    let barrier = barrier.clone();
                    std::thread::spawn(move || {
                        barrier.wait();
                        load_or_create_file_key(&path)
                    })
                })
                .collect();
            let results: Vec<_> = handles
                .into_iter()
                .map(|h| h.join().unwrap().unwrap())
                .collect();

            assert_eq!(results.iter().filter(|(_, minted)| *minted).count(), 1);
            assert!(results.iter().all(|(key, _)| *key == results[0].0));
        }

        #[test]
        fn rejects_corrupt_file_without_replacing() {
            let dir = tempfile::tempdir().unwrap();
            let key_path = dir.path().join("test-credentials-key");
            std::fs::write(&key_path, "not-hex").unwrap();

            let err = load_or_create_file_key(&key_path).unwrap_err();

            assert!(matches!(err, SqliteStorageError::KeyFile { .. }));
            assert_eq!(std::fs::read_to_string(&key_path).unwrap(), "not-hex");
        }
    }

    mod cipher {
        use rstest::rstest;

        use super::*;

        const ID: &str = "twitch:bot";

        #[test]
        fn decrypt_recovers_encrypted_plaintext() {
            let key = [0xabu8; 32];
            let plaintext = "super-secret-token";
            let (ciphertext, nonce) = encrypt(&key, ID, plaintext).unwrap();

            let recovered = decrypt(&key, ID, &ciphertext, &nonce).unwrap();

            assert_eq!(recovered, plaintext);
        }

        #[test]
        fn decrypt_rejects_wrong_key() {
            let key = [0x01u8; 32];
            let wrong_key = [0x02u8; 32];
            let (ciphertext, nonce) = encrypt(&key, ID, "payload").unwrap();

            let err = decrypt(&wrong_key, ID, &ciphertext, &nonce).unwrap_err();

            assert!(matches!(err, SqliteStorageError::Decrypt { .. }), "{err:?}");
        }

        #[rstest]
        #[case::other_id("kick:bot")]
        #[case::empty_id("")]
        fn decrypt_rejects_mismatched_credential_id(#[case] credential_id: &str) {
            let key = [0x01u8; 32];
            let (ciphertext, nonce) = encrypt(&key, ID, "payload").unwrap();

            let err = decrypt(&key, credential_id, &ciphertext, &nonce).unwrap_err();

            assert!(matches!(err, SqliteStorageError::Decrypt { .. }), "{err:?}");
        }

        #[rstest]
        #[case::empty(0)]
        #[case::one_short(NONCE_LEN - 1)]
        #[case::one_long(NONCE_LEN + 1)]
        #[case::double(2 * NONCE_LEN)]
        fn decrypt_rejects_wrong_length_nonce(#[case] nonce_len: usize) {
            let key = [0x0cu8; 32];
            let (ciphertext, _) = encrypt(&key, ID, "payload").unwrap();

            let err = decrypt(&key, ID, &ciphertext, &vec![0u8; nonce_len]).unwrap_err();

            assert!(matches!(err, SqliteStorageError::Decrypt { .. }), "{err:?}");
        }
    }
}
