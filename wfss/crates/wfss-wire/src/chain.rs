// The chain record, 362 bytes (section 11.1 of the specification).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The psk chain record of one direction of a pair.

use zeroize::{Zeroize, Zeroizing};

use crate::WireError;
use crate::codec::{Reader, Writer};
use crate::hs::COUNTER_LIMIT;

/// Length of a chain record.
pub const CHAIN_LEN: usize = 362;
/// Slots of the history.
pub const HISTORY: usize = 16;

/// One chain record. It holds the psks: it is erased when dropped, and has
/// neither `Debug` nor a comparison (secrets are compared in constant time
/// by the core).
pub struct ChainRecord {
    /// psk in use; never zero.
    pub cur: [u8; 32],
    /// Candidate psk, or zero for none.
    pub cand: [u8; 32],
    /// Fingerprints of the last 16 sessions recorded on this side, the most
    /// recent last; empty slots are zero and come first.
    pub history: [[u8; 16]; HISTORY],
    /// Fingerprint of the last session confirmed on this side, or zero.
    pub confirmation: [u8; 16],
    /// The last non-zero announcement of the other side accepted, or zero.
    pub anchor: [u8; 16],
    /// Refuse in a row without a success in between.
    pub errors: u8,
    /// Blocked after an alarm.
    pub blocked: bool,
    /// On the side that opens, the limit already written of its Hello
    /// counters; on the side that answers, the highest accepted. Below 2^63.
    pub hello_counter: u64,
}

impl Drop for ChainRecord {
    fn drop(&mut self) {
        self.cur.zeroize();
        self.cand.zeroize();
        for h in &mut self.history {
            h.zeroize();
        }
        self.confirmation.zeroize();
        self.anchor.zeroize();
        self.errors.zeroize();
        self.hello_counter.zeroize();
    }
}

fn is_zero<const N: usize>(a: &[u8; N]) -> bool {
    a.iter().all(|&b| b == 0)
}

impl ChainRecord {
    /// A new chain at pairing: cur = psk0 of its direction, every other
    /// field zero. A zero psk0 is refused.
    pub fn new(psk0: &[u8; 32]) -> Result<Self, WireError> {
        if is_zero(psk0) {
            return Err(WireError::Range);
        }
        Ok(Self {
            cur: *psk0,
            cand: [0; 32],
            history: [[0; 16]; HISTORY],
            confirmation: [0; 16],
            anchor: [0; 16],
            errors: 0,
            blocked: false,
            hello_counter: 0,
        })
    }

    /// Parse a chain record: cur not zero, empty history slots only before
    /// the used ones, blocked 0 or 1, counter below 2^63.
    pub fn parse(b: &[u8; CHAIN_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        let mut c = Self {
            cur: r.arr()?,
            cand: r.arr()?,
            history: [[0; 16]; HISTORY],
            confirmation: [0; 16],
            anchor: [0; 16],
            errors: 0,
            blocked: false,
            hello_counter: 0,
        };
        for slot in &mut c.history {
            *slot = r.arr()?;
        }
        c.confirmation = r.arr()?;
        c.anchor = r.arr()?;
        c.errors = r.u8()?;
        c.blocked = match r.u8()? {
            0 => false,
            1 => true,
            _ => return Err(WireError::Range),
        };
        c.hello_counter = r.u64()?;
        r.end()?;
        let mut seen_used = false;
        for h in &c.history {
            if is_zero(h) {
                if seen_used {
                    return Err(WireError::Order);
                }
            } else {
                seen_used = true;
            }
        }
        if is_zero(&c.cur) || c.hello_counter >= COUNTER_LIMIT {
            return Err(WireError::Range);
        }
        Ok(c)
    }

    /// The 362 bytes, erased when dropped.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<[u8; CHAIN_LEN]> {
        let mut out = Zeroizing::new([0u8; CHAIN_LEN]);
        let mut w = Writer::new(&mut out[..]);
        self.write(&mut w);
        debug_assert!(w.done());
        out
    }

    /// Write the 362 bytes at the position of `w`, without a copy.
    pub(crate) fn write(&self, w: &mut Writer<'_>) {
        w.bytes(&self.cur);
        w.bytes(&self.cand);
        for h in &self.history {
            w.bytes(h);
        }
        w.bytes(&self.confirmation);
        w.bytes(&self.anchor);
        w.u8(self.errors);
        w.u8(u8::from(self.blocked));
        w.u64(self.hello_counter);
    }

    /// Append a fingerprint to the history (rule 2), dropping the oldest
    /// slot when all 16 are used. A zero fingerprint is refused (section 1:
    /// a zero fingerprint fails the handshake that derived it).
    pub fn push_history(&mut self, fp: &[u8; 16]) -> Result<(), WireError> {
        if is_zero(fp) {
            return Err(WireError::Range);
        }
        self.history.rotate_left(1);
        if let Some(last) = self.history.last_mut() {
            *last = *fp;
        }
        Ok(())
    }

    /// A copy, for an image of the writer. Explicit, because the record
    /// holds secrets.
    #[must_use]
    pub fn duplicate(&self) -> Self {
        Self {
            cur: self.cur,
            cand: self.cand,
            history: self.history,
            confirmation: self.confirmation,
            anchor: self.anchor,
            errors: self.errors,
            blocked: self.blocked,
            hello_counter: self.hello_counter,
        }
    }
}
