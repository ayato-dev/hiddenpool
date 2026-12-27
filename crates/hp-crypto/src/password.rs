//! From a password to a key (09 §3.2), and whether a password is good enough (09 §11).

use argon2::{Algorithm, Argon2, Params, Version};
use aws_lc_rs::rand;
use unicode_normalization::UnicodeNormalization as _;
use zeroize::Zeroizing;
use zxcvbn::{Score, zxcvbn};

use crate::{CryptoError, KEY_BYTES, Key};

pub const SALT_BYTES: usize = 16;
/// Whoever has a copy of the files guesses at home as fast as this allows.
const MEMORY_KIB: u32 = 256 * 1024;
const LANES: u32 = 4;
const PASSES: std::ops::RangeInclusive<u32> = 3..=8;
/// How long one password may take on this computer, in milliseconds.
const PATIENCE_MS: u64 = 900;
pub const SHORTEST: usize = 15;
const LONGEST_BYTES: usize = 1024;

/// How a key is made of a password. It lies in the open beside what the key protects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effort {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
    pub salt: [u8; SALT_BYTES],
}

impl Effort {
    /// With a salt of its own.
    pub fn new(passes: u32) -> Result<Self, CryptoError> {
        let mut salt = [0; SALT_BYTES];
        rand::fill(&mut salt).map_err(|_| CryptoError::Failed)?;
        Ok(Self {
            memory_kib: MEMORY_KIB,
            passes: passes.clamp(*PASSES.start(), *PASSES.end()),
            lanes: LANES,
            salt,
        })
    }

    /// As much as this computer does while a person is still patient. It takes a moment itself.
    pub fn measure() -> Result<Self, CryptoError> {
        let least = Self::new(*PASSES.start())?;
        let started = std::time::Instant::now();
        least.key("how fast is this computer")?;
        let took = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let passes = u64::from(least.passes) * PATIENCE_MS / took.max(1);
        Self::new(u32::try_from(passes).unwrap_or(u32::MAX))
    }

    /// The same for another password.
    pub fn again(self) -> Result<Self, CryptoError> {
        let salt = Self::new(self.passes)?.salt;
        Ok(Self { salt, ..self })
    }

    /// Somebody else's file must not make the program take all the memory there is.
    #[must_use]
    pub fn is_bearable(&self) -> bool {
        (8 * self.lanes..=2 << 20).contains(&self.memory_kib)
            && (1..=32).contains(&self.passes)
            && (1..=16).contains(&self.lanes)
    }

    /// Takes about a second and a quarter of a gigabyte: call it away from everything that
    /// must not wait.
    pub fn key(&self, password: &str) -> Result<Key, CryptoError> {
        let params = Params::new(self.memory_kib, self.passes, self.lanes, Some(KEY_BYTES));
        let params = params.map_err(|_| CryptoError::Failed)?;
        // The same letters may be written in more than one way.
        let password: Zeroizing<String> = Zeroizing::new(password.nfc().collect());
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), &self.salt, &mut *key)
            .map_err(|_| CryptoError::Failed)?;
        Ok(Key(key))
    }
}

/// Why a password would not protect anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Weakness {
    #[error("the password is shorter than {SHORTEST} characters")]
    Short,
    #[error("the password is longer than anything a person would write")]
    Long,
    #[error("the password is easy to guess")]
    Guessable,
}

/// `known`: words an attacker tries first, such as the name of the profile.
pub fn judge(password: &str, known: &[&str]) -> Result<(), Weakness> {
    let password: Zeroizing<String> = Zeroizing::new(password.nfc().collect());
    if password.chars().count() < SHORTEST {
        return Err(Weakness::Short);
    }
    if password.len() > LONGEST_BYTES {
        return Err(Weakness::Long);
    }
    if zxcvbn(&password, known).score() < Score::Three {
        return Err(Weakness::Guessable);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use hp_platform::digits;

    use super::*;

    fn quick(salt: u8) -> Effort {
        Effort {
            memory_kib: 64,
            passes: 1,
            lanes: 1,
            salt: [salt; SALT_BYTES],
        }
    }

    #[test]
    fn a_key_follows_from_the_password_and_everything_beside_it() {
        let key = |effort: Effort, password: &str| effort.key(password).unwrap().expose().to_vec();
        let same = key(quick(1), "пароль");
        assert_eq!(key(quick(1), "пароль"), same);
        assert_ne!(key(quick(2), "пароль"), same);
        assert_ne!(key(quick(1), "пароль "), same, "a space is a character too");
        let slower = Effort {
            passes: 2,
            ..quick(1)
        };
        assert_ne!(key(slower, "пароль"), same);
        // The letter `й` in one piece and in two.
        assert_eq!(key(quick(1), "\u{0439}"), key(quick(1), "\u{0438}\u{0306}"));
    }

    #[test]
    fn the_key_is_that_of_argon2id() {
        // Counted by the reference implementation and by OpenSSL.
        let effort = Effort {
            memory_kib: 64,
            passes: 2,
            lanes: 1,
            salt: *b"somesalt12345678",
        };
        let key = effort.key("password").unwrap();
        assert_eq!(
            digits::hex(key.expose()),
            "d1dd9f4bfa15a408c1ae553f4c84aa83d73afcdb94a3b5b597e8eb201489b96b"
        );
    }

    #[test]
    fn effort_of_a_stranger_has_limits() {
        assert!(Effort::new(4).unwrap().is_bearable());
        assert_eq!(Effort::new(100).unwrap().passes, 8);
        for effort in [
            Effort {
                memory_kib: 3 << 20,
                ..quick(0)
            },
            Effort {
                memory_kib: 7,
                ..quick(0)
            },
            Effort {
                passes: 33,
                ..quick(0)
            },
            Effort {
                passes: 0,
                ..quick(0)
            },
            Effort {
                lanes: 17,
                memory_kib: 1024,
                ..quick(0)
            },
        ] {
            assert!(!effort.is_bearable(), "{effort:?}");
        }
    }

    #[test]
    fn a_short_or_a_well_known_password_is_refused() {
        assert_eq!(judge("korotko", &[]), Err(Weakness::Short));
        assert_eq!(judge(&"я".repeat(14), &[]), Err(Weakness::Short));
        assert_eq!(judge("passwordpassword", &[]), Err(Weakness::Guessable));
        assert_eq!(judge("aaaaaaaaaaaaaaaaaaaa", &[]), Err(Weakness::Guessable));
        assert_eq!(judge(&"xk7 ".repeat(300), &[]), Err(Weakness::Long));
        assert_eq!(judge("seven quiet lamps under water", &[]), Ok(()));
    }
}
