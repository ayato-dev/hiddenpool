//! Chance that follows from a seed (04 §3.2). The arithmetic is spelt out here because the
//! distributions of `rand` change between its versions, and with them would change what a seed
//! means.

use hp_domain::identity::IdentitySeed;
use rand_chacha::ChaCha20Rng;
use rand_chacha::rand_core::{RngCore as _, SeedableRng as _};
use sha2::{Digest as _, Sha256};

/// A stream of numbers for one purpose, so that a new rule for the fonts does not move the
/// number of cores.
#[derive(Debug)]
pub struct Draw(ChaCha20Rng);

impl Draw {
    #[must_use]
    pub fn new(seed: &IdentitySeed, purpose: &str) -> Self {
        // The number of the attempt: nothing has to be drawn twice yet.
        const FIRST: u32 = 0;
        let digest = Sha256::new()
            .chain_update("hp-fp/v1/")
            .chain_update(purpose)
            .chain_update([0])
            .chain_update(FIRST.to_le_bytes())
            .chain_update(seed.as_bytes())
            .finalize();
        Self(ChaCha20Rng::from_seed(digest.into()))
    }

    /// One of `0..count`, each as likely as the others; zero when there is nothing to choose
    /// from.
    pub fn below(&mut self, count: usize) -> usize {
        let Ok(count) = u64::try_from(count) else {
            return 0;
        };
        // The method of Lemire: the high half of a product, without its few uneven values.
        let uneven = count.wrapping_neg().checked_rem(count).unwrap_or_default();
        loop {
            let product = u128::from(self.0.next_u64()) * u128::from(count);
            #[allow(clippy::cast_possible_truncation, reason = "the low half is wanted")]
            let low = product as u64;
            if low >= uneven {
                return usize::try_from(product >> 64).unwrap_or_default();
            }
        }
    }
}
