use std::str::FromStr;

use age::secrecy::{ExposeSecret, SecretString};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use crate::bundle::encryption::classify;
use crate::bundle::limits::{ENCRYPT_SCRYPT_WORK_FACTOR, MAX_DECRYPT_SCRYPT_WORK_FACTOR};
use crate::bundle::passphrase::Passphrase;
use crate::error::TransferError;
use forge_types::to_lower_hex;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScheduleKey {
    pub recipient: String,
    pub wrapped_identity: String,
}

impl ScheduleKey {
    pub fn encode(&self) -> Result<String, TransferError> {
        serde_json::to_string(self).map_err(|reason| TransferError::ScheduleKeyUnreadable {
            reason: reason.to_string(),
        })
    }

    pub fn decode(stored: &str) -> Result<Self, TransferError> {
        serde_json::from_str(stored).map_err(|reason| TransferError::ScheduleKeyUnreadable {
            reason: reason.to_string(),
        })
    }

    pub fn fingerprint(&self) -> String {
        to_lower_hex(&Sha256::digest(self.recipient.as_bytes()))
    }

    pub fn is_outdated(&self) -> bool {
        parse_recipient(&self.recipient).is_err()
    }
}

pub fn create_schedule_key(passphrase: &Passphrase) -> Result<ScheduleKey, TransferError> {
    passphrase.ensure_strong_enough()?;
    generate_schedule_key(passphrase)
}

pub fn change_schedule_passphrase(
    current_wrapped_identity: &str,
    current: &Passphrase,
    replacement: &Passphrase,
) -> Result<ScheduleKey, TransferError> {
    unwrap_identity(current_wrapped_identity, current)?;
    create_schedule_key(replacement)
}

pub fn renew_schedule_key(
    key: &ScheduleKey,
    passphrase: &Passphrase,
) -> Result<ScheduleKey, TransferError> {
    unwrap_identity(&key.wrapped_identity, passphrase)?;
    if key.is_outdated() {
        generate_schedule_key(passphrase)
    } else {
        Ok(key.clone())
    }
}

fn generate_schedule_key(passphrase: &Passphrase) -> Result<ScheduleKey, TransferError> {
    let identity = age::pq::Identity::generate();
    Ok(ScheduleKey {
        recipient: identity.to_public().to_string(),
        wrapped_identity: wrap_identity(&identity, passphrase)?,
    })
}

pub(crate) fn parse_recipient(recipient: &str) -> Result<age::pq::Recipient, TransferError> {
    age::pq::Recipient::from_str(recipient).map_err(|_| TransferError::ScheduleKeyOutdated)
}

pub(crate) enum RestoreIdentity {
    PostQuantum(age::pq::Identity),
    Classic(age::x25519::Identity),
}

impl RestoreIdentity {
    pub(crate) fn as_age_identity(&self) -> &dyn age::Identity {
        match self {
            Self::PostQuantum(identity) => identity,
            Self::Classic(identity) => identity,
        }
    }

    fn parse(secret: &SecretString) -> Option<Self> {
        let encoded = secret.expose_secret();
        age::pq::Identity::from_str(encoded)
            .map(Self::PostQuantum)
            .or_else(|_| age::x25519::Identity::from_str(encoded).map(Self::Classic))
            .ok()
    }
}

fn wrap_identity(
    identity: &age::pq::Identity,
    passphrase: &Passphrase,
) -> Result<String, TransferError> {
    let mut recipient = age::scrypt::Recipient::new(passphrase.secret());
    recipient.set_work_factor(ENCRYPT_SCRYPT_WORK_FACTOR);
    let secret = identity.to_string();
    let sealed = age::encrypt(&recipient, secret.expose_secret().as_bytes()).map_err(|e| {
        TransferError::Encryption {
            reason: e.to_string(),
        }
    })?;
    Ok(STANDARD.encode(sealed))
}

pub(crate) fn unwrap_identity(
    wrapped: &str,
    passphrase: &Passphrase,
) -> Result<RestoreIdentity, TransferError> {
    let sealed = STANDARD
        .decode(wrapped)
        .map_err(|_| TransferError::damaged("the restore key is not readable"))?;
    let mut unlock = age::scrypt::Identity::new(passphrase.secret());
    unlock.set_max_work_factor(MAX_DECRYPT_SCRYPT_WORK_FACTOR);
    let opened = age::decrypt(&unlock, &sealed).map_err(classify)?;
    let secret = String::from_utf8(opened)
        .map(SecretString::from)
        .map_err(|_| TransferError::damaged("the restore key is not readable"))?;
    RestoreIdentity::parse(&secret)
        .ok_or_else(|| TransferError::damaged("the restore key is not readable"))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::ScheduleKey;

    #[test]
    fn round_trips_through_encode_and_decode() {
        let key = ScheduleKey {
            recipient: "age1recipient".to_owned(),
            wrapped_identity: "d3JhcHBlZA==\"quoted\"".to_owned(),
        };

        assert_eq!(ScheduleKey::decode(&key.encode().unwrap()).unwrap(), key);
    }

    #[rstest]
    #[case::empty("")]
    #[case::not_json("not json")]
    #[case::missing_identity("{\"recipient\":\"age1\"}")]
    #[case::missing_recipient("{\"wrapped_identity\":\"w\"}")]
    fn decode_rejects_partial_key(#[case] stored: &str) {
        assert!(ScheduleKey::decode(stored).is_err());
    }
}
