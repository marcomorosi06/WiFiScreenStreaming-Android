// The random source of the core (section 3.4 of the specification).
// The core keeps no generator of its own: every random byte comes from the
// caller, which in production reads the kernel generator (getrandom(2) with
// flags 0) and in tests may give fixed bytes for the vectors. A failure is
// fatal for the operation that asked: it fails closed.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The random source.

use crate::Error;

/// A source of random bytes.
pub trait Rng {
    /// Fill `out` entirely, or fail. A short fill is a failure.
    fn fill(&mut self, out: &mut [u8]) -> Result<(), Error>;
}

/// A uniform value in `0..bound`, without modulo bias (rejection of the
/// top values). `bound` must not be 0.
pub fn below<R: Rng + ?Sized>(rng: &mut R, bound: u64) -> Result<u64, Error> {
    if bound == 0 {
        return Err(Error::State);
    }
    // The largest multiple of bound that fits in u64 values 0..=MAX.
    let zone = u64::MAX - (u64::MAX % bound + 1) % bound;
    loop {
        let mut b = [0u8; 8];
        rng.fill(&mut b)?;
        let v = u64::from_be_bytes(b);
        if v <= zone {
            return Ok(v % bound);
        }
    }
}
