//! The signature of a program for a Mac. Without a name behind it, it is only a list of sums of
//! the parts of the program. macOS does not start a program whose sums are wrong, and the maker
//! of Tor changes the first part of theirs after it has been signed. The archive itself has been
//! compared with what the maker has published, so the sums may be put right.

use sha2::{Digest as _, Sha256};

const PROGRAM: u32 = 0xfeed_facf;
/// Where the program tells of its signature.
const PLACE: u32 = 0x1d;
const SIGNATURE: u32 = 0xfade_0cc0;
const SUMS: u32 = 0xfade_0c02;
/// Nobody has signed it with a name.
const NAMELESS: u32 = 2;
const SHA256: u8 = 2;
const SUM: usize = 32;

struct Sums {
    at: usize,
    count: usize,
    part: usize,
    /// The signature itself lies behind and is not summed up.
    end: usize,
}

/// Tells whether something was wrong. What is no program for a Mac or has a name behind its
/// signature stays as it is.
pub fn put_right(program: &mut [u8]) -> bool {
    let Some(sums) = sums(program) else {
        return false;
    };
    let mut is_changed = false;
    for ix in 0..sums.count {
        let (begin, at) = (ix * sums.part, sums.at + ix * SUM);
        let end = sums.end.min(begin + sums.part);
        let Some(real) = program.get(begin..end).map(Sha256::digest) else {
            break;
        };
        let Some(told) = program.get_mut(at..at + SUM) else {
            break;
        };
        if told != real.as_slice() {
            told.copy_from_slice(&real);
            is_changed = true;
        }
    }
    is_changed
}

fn sums(program: &[u8]) -> Option<Sums> {
    let bytes = |at: usize| program.get(at..at.checked_add(4)?)?.try_into().ok();
    // The program counts from the little end and its signature from the big one.
    let little = |at| bytes(at).map(u32::from_le_bytes);
    let big = |at| bytes(at).map(u32::from_be_bytes);
    let size = |number: Option<u32>| usize::try_from(number?).ok();
    if little(0)? != PROGRAM {
        return None;
    }
    let mut at = 32;
    let mut signature = None;
    for _ in 0..little(16)? {
        if little(at)? == PLACE {
            signature = size(little(at + 8));
            break;
        }
        at = at.checked_add(size(little(at + 4))?)?;
    }
    let signature = signature?;
    if big(signature)? != SIGNATURE {
        return None;
    }
    let parts = size(big(signature + 8))?;
    let own = (0..parts).find_map(|ix| {
        let at = signature + size(big(signature + 16 + 8 * ix))?;
        (big(at)? == SUMS).then_some(at)
    })?;
    let [length, kind, _, part] = bytes(own + 36)?;
    let is_known = usize::from(length) == SUM && kind == SHA256;
    if !is_known || big(own + 12)? & NAMELESS == 0 {
        return None;
    }
    Some(Sums {
        at: own + size(big(own + 16))?,
        count: size(big(own + 28))?,
        part: 1_usize.checked_shl(part.into())?,
        end: size(big(own + 32))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART: usize = 4096;
    const END: usize = PART + 100;

    /// Two parts, the second one shorter, and their sums behind them.
    fn program(flags: u32) -> Vec<u8> {
        let mut program = vec![7; END];
        for (at, number) in [
            (0, PROGRAM),
            (16, 2),
            (32, 1),
            (36, 24),
            (56, PLACE),
            (60, 16),
        ] {
            program[at..at + 4].copy_from_slice(&number.to_le_bytes());
        }
        let place = u32::try_from(END).unwrap();
        program[64..68].copy_from_slice(&place.to_le_bytes());
        let sums = [&program[..PART], &program[PART..]].map(Sha256::digest);
        for number in [SIGNATURE, 0, 1, 0, 20] {
            program.extend(number.to_be_bytes());
        }
        for number in [SUMS, 0, 0x2_0400, flags, 44, 0, 0, 2, place] {
            program.extend(number.to_be_bytes());
        }
        program.extend([32, SHA256, 0, 12, 0, 0, 0, 0]);
        program.extend(sums.concat());
        program
    }

    #[test]
    fn a_program_changed_after_it_was_signed_is_put_right() {
        let good = program(NAMELESS);
        let mut same = good.clone();
        assert!(!put_right(&mut same));
        assert_eq!(same, good);
        for at in [200, END - 1] {
            let mut changed = good.clone();
            changed[at] = 8;
            assert!(put_right(&mut changed));
            assert!(!put_right(&mut changed), "it is right now");
            assert_eq!(changed[at], 8);
        }
    }

    #[test]
    fn a_signature_with_a_name_and_other_files_stay() {
        let mut named = program(0);
        named[200] = 8;
        let before = named.clone();
        assert!(!put_right(&mut named));
        assert_eq!(named, before);
        let good = program(NAMELESS);
        for end in [0, 3, 40, 70, END + 10, END + 50] {
            assert!(!put_right(&mut good[..end].to_vec()), "{end}");
        }
        assert!(!put_right(&mut b"MZ and something else".to_vec()));
    }
}
