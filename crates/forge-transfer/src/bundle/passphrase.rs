use age::secrecy::SecretString;

use crate::error::TransferError;

pub const MIN_PASSPHRASE_CHARS: usize = 12;

#[derive(Debug)]
pub struct Passphrase(SecretString);

impl Passphrase {
    pub fn new(passphrase: String) -> Self {
        Self(SecretString::from(passphrase))
    }

    pub(crate) fn secret(&self) -> SecretString {
        self.0.clone()
    }

    pub(crate) fn ensure_strong_enough(&self) -> Result<(), TransferError> {
        use age::secrecy::ExposeSecret;
        if self.0.expose_secret().chars().count() < MIN_PASSPHRASE_CHARS {
            return Err(TransferError::PassphraseTooShort {
                minimum: MIN_PASSPHRASE_CHARS,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    mod ensure_strong_enough {
        use rstest::rstest;

        use super::super::*;

        #[rstest]
        #[case::one_short("a".repeat(MIN_PASSPHRASE_CHARS - 1), false)]
        #[case::at_minimum("a".repeat(MIN_PASSPHRASE_CHARS), true)]
        #[case::multibyte_one_short("ї".repeat(MIN_PASSPHRASE_CHARS - 1), false)]
        #[case::multibyte_at_minimum("ї".repeat(MIN_PASSPHRASE_CHARS), true)]
        #[case::empty(String::new(), false)]
        fn accepts_by_char_count(#[case] passphrase: String, #[case] accepted: bool) {
            assert_eq!(
                Passphrase::new(passphrase).ensure_strong_enough().is_ok(),
                accepted
            );
        }
    }
}
