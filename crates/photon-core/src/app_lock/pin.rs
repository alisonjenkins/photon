//! The PIN as it is kept: only what proves one right, so nobody reads it back.

use argon2::Algorithm;
use argon2::Argon2;
use argon2::Params;
use argon2::Version;
use photon_platform::SecretValue;
use serde::Deserialize;
use serde::Serialize;
use subtle::ConstantTimeEq as _;

const SALT_LEN: usize = 16;
const HASH_LEN: usize = 32;

/// How much work one try costs. Kept with the PIN, so changing it later still reads old ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Cost {
    memory_kib: u32,
    iterations: u32,
    lanes: u32,
}

impl Cost {
    /// The smaller of the two Argon2id settings OWASP recommends.
    const DEFAULT: Self = Self {
        memory_kib: 19 * 1024,
        iterations: 2,
        lanes: 1,
    };
}

/// Why a PIN could not be kept or checked.
#[derive(Debug, thiserror::Error)]
pub enum PinError {
    #[error("the PIN could not be hashed")]
    Hash(#[source] argon2::Error),
    #[error("the system gave no random bytes")]
    Random(#[source] getrandom::Error),
    #[error("the kept PIN is not one Photon wrote")]
    Record(#[source] serde_json::Error),
}

/// What the keyring holds.
#[derive(Serialize, Deserialize)]
pub struct PinRecord {
    cost: Cost,
    salt: [u8; SALT_LEN],
    hash: [u8; HASH_LEN],
}

impl PinRecord {
    /// The record that proves `pin`.
    pub fn of(pin: &str) -> Result<Self, PinError> {
        let mut salt = [0; SALT_LEN];
        getrandom::fill(&mut salt).map_err(PinError::Random)?;
        let cost = Cost::DEFAULT;
        Ok(Self {
            cost,
            salt,
            hash: hash(pin, &salt, cost)?,
        })
    }

    /// The record in `kept`.
    pub fn read(kept: &SecretValue) -> Result<Self, PinError> {
        serde_json::from_slice(kept.expose()).map_err(PinError::Record)
    }

    /// The record as the keyring keeps it.
    pub fn secret(&self) -> Result<SecretValue, PinError> {
        serde_json::to_vec(self)
            .map(SecretValue::new)
            .map_err(PinError::Record)
    }

    /// Whether `pin` is the one this was made from.
    pub fn proves(&self, pin: &str) -> Result<bool, PinError> {
        let tried = hash(pin, &self.salt, self.cost)?;
        Ok(tried.ct_eq(&self.hash).into())
    }
}

fn hash(pin: &str, salt: &[u8], cost: Cost) -> Result<[u8; HASH_LEN], PinError> {
    let params = Params::new(cost.memory_kib, cost.iterations, cost.lanes, Some(HASH_LEN))
        .map_err(PinError::Hash)?;
    let mut out = [0; HASH_LEN];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pin.as_bytes(), salt, &mut out)
        .map_err(PinError::Hash)?;
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_record_read_back_proves_its_pin_and_no_other() {
        let secret = PinRecord::of("2468")
            .and_then(|record| record.secret())
            .expect("a record is made");
        let record = PinRecord::read(&secret).expect("a record is read");

        assert!(record.proves("2468").expect("hashed"));
        assert!(!record.proves("2469").expect("hashed"));
        assert!(!record.proves("").expect("hashed"));
    }

    #[test]
    fn one_pin_kept_twice_looks_different() {
        let first = PinRecord::of("2468").expect("a record is made");
        let second = PinRecord::of("2468").expect("a record is made");
        assert_ne!(first.hash, second.hash);
    }

    #[test]
    fn a_damaged_record_is_an_error_not_a_wrong_pin() {
        assert!(matches!(
            PinRecord::read(&SecretValue::new(b"{}".to_vec())),
            Err(PinError::Record(_))
        ));
    }
}
