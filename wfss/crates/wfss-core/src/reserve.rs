// The record reserve of section 18.1 of the specification: 3.5 s of the rate
// of the peer, full at the start of the session, refilled 2% faster than that
// rate on the raw clock of the receiver; every valid record of the peer takes
// one, and a record that finds none closes with BYE 4, before it is decrypted.
// Counted in units of 1/10,000 of a record, so the refill is a whole number
// per ms: 1020 at the rate of 10 ms (102 records per second), 102 at 100 ms
// (10.2).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The reserve of records of the peer, and the buckets of the CONFIGs.

use crate::consts::{
    R_RECORD_FAST_MS, RESERVE_FAST, RESERVE_REFILL_PERCENT, RESERVE_SLOW, T_RECORD_MS,
};

/// Units of one record.
const UNIT: u64 = 10_000;

/// The reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserve {
    units: u64,
    cap: u64,
    per_ms: u64,
    at: u64,
}

impl Reserve {
    /// The reserve for a peer that sends every `period` ms (10 or 100),
    /// full at `now`.
    #[must_use]
    pub fn new(period: u64, now: u64) -> Self {
        let records = if period == R_RECORD_FAST_MS {
            RESERVE_FAST
        } else {
            RESERVE_SLOW
        };
        let cap = records.saturating_mul(UNIT);
        // UNIT records per period, 2% more: UNIT * 102 / (100 * period).
        let per_ms = UNIT.saturating_mul(RESERVE_REFILL_PERCENT) / 100 / period.max(1);
        Self {
            units: cap,
            cap,
            per_ms,
            at: now,
        }
    }

    /// The reserve of T for the records of R, or of R for those of T.
    #[must_use]
    pub fn for_peer_of(t_side: bool, fast: bool, now: u64) -> Self {
        let period = if t_side && fast {
            R_RECORD_FAST_MS
        } else {
            T_RECORD_MS
        };
        Self::new(period, now)
    }

    fn refill(&mut self, now: u64) {
        let dt = now.saturating_sub(self.at);
        self.at = self.at.max(now);
        self.units = self
            .units
            .saturating_add(dt.saturating_mul(self.per_ms))
            .min(self.cap);
    }

    /// A record arrived at `now`: is there one in the reserve? (Checked
    /// before decrypting it.)
    pub fn has(&mut self, now: u64) -> bool {
        self.refill(now);
        self.units >= UNIT
    }

    /// The record was valid: it takes one.
    pub fn take(&mut self) {
        self.units = self.units.saturating_sub(UNIT);
    }

    /// Whole records in the reserve.
    #[must_use]
    pub fn records(&self) -> u64 {
        self.units / UNIT
    }
}

/// A bucket of tokens: full at the start, `per_second` tokens back each
/// second on the raw clock of its side, never more than full. The buckets
/// of the CONFIGs (section 19.4): on R one CONFIG of T that finds
/// no token closes with BYE 4; on T a CONFIG that finds none waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tokens {
    units: u64,
    cap: u64,
    per_ms: u64,
    at: u64,
}

impl Tokens {
    /// A bucket of `cap` tokens, full at `now`.
    #[must_use]
    pub fn new(cap: u64, per_second: u64, now: u64) -> Self {
        let cap = cap.saturating_mul(UNIT);
        Self {
            units: cap,
            cap,
            // UNIT is a multiple of 1000: exact.
            per_ms: per_second.saturating_mul(UNIT) / 1000,
            at: now,
        }
    }

    /// Is there a token at `now`?
    pub fn has(&mut self, now: u64) -> bool {
        let dt = now.saturating_sub(self.at);
        self.at = self.at.max(now);
        self.units = self
            .units
            .saturating_add(dt.saturating_mul(self.per_ms))
            .min(self.cap);
        self.units >= UNIT
    }

    /// Take one (after `has`).
    pub fn take(&mut self) {
        self.units = self.units.saturating_sub(UNIT);
    }

    /// Whole tokens in the bucket.
    #[must_use]
    pub fn tokens(&self) -> u64 {
        self.units / UNIT
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    use super::{Reserve, Tokens};

    #[test]
    fn the_buckets_of_the_configs() {
        // On R: 20, two more a second.
        let mut r = Tokens::new(20, 2, 1000);
        for _ in 0..20 {
            assert!(r.has(1000));
            r.take();
        }
        assert!(!r.has(1000));
        assert!(!r.has(1499));
        assert!(r.has(1500));
        r.take();
        assert!(!r.has(1500));
        assert!(r.has(1_000_000));
        assert_eq!(r.tokens(), 20);
        // On T: 10, one more a second; a clock that goes back changes
        // nothing.
        let mut t = Tokens::new(10, 1, 5000);
        for _ in 0..10 {
            assert!(t.has(5000));
            t.take();
        }
        assert!(!t.has(4000));
        assert!(!t.has(5999));
        assert!(t.has(6000));
    }

    /// An honest T, whose clock is 1% slower than that of R, sends a CONFIG
    /// whenever its own bucket has a token, for 2 hours: the bucket of R
    /// never empties; at twice the rate of R it does.
    #[test]
    fn an_honest_t_never_empties_the_bucket_of_r() {
        for (num, den, per_second, empties) in [
            (101u64, 100u64, 1u64, false),
            (100, 100, 2, false),
            (100, 100, 3, true),
        ] {
            let mut t = Tokens::new(10, per_second, 0);
            let mut r = Tokens::new(20, 2, 0);
            let mut emptied = false;
            // Every 100 ms of T (its turn), a CONFIG if T has a token.
            for k in 0u64..72_000 {
                let local = k * 100;
                if t.has(local) {
                    t.take();
                    let at_r = local * den / num;
                    if r.has(at_r) {
                        r.take();
                    } else {
                        emptied = true;
                        break;
                    }
                }
            }
            assert_eq!(emptied, empties, "{num}/{den} at {per_second}");
        }
    }

    #[test]
    fn sizes_and_refill() {
        let mut fast = Reserve::new(10, 0);
        assert_eq!(fast.records(), 350);
        assert_eq!(fast.per_ms, 1020);
        let slow = Reserve::new(100, 0);
        assert_eq!(slow.records(), 35);
        assert_eq!(slow.per_ms, 102);
        // A burst empties it; then 102 records per second come back.
        for _ in 0..350 {
            assert!(fast.has(0));
            fast.take();
        }
        assert!(!fast.has(0));
        assert!(fast.has(10), "10 ms refill 1.02 records");
        fast.take();
        assert!(!fast.has(10));
        assert!(fast.has(1000));
        assert_eq!(fast.units, 990 * 1020 + 200, "990 ms after the last take");
        // Never above the cap.
        assert!(fast.has(1_000_000));
        assert_eq!(fast.records(), 350);
    }

    /// The honest R of `WFSSReserve` at 101% of the clock of T, every record
    /// delivered as early as possible, over 2 hours: the reserve never
    /// empties; at 103% it does.
    #[test]
    fn an_honest_r_never_empties_it() {
        for (num, den, empties) in [(101u64, 100u64, false), (100, 100, false), (103, 100, true)] {
            let mut res = Reserve::new(10, 0);
            let mut emptied = false;
            // Record k of R leaves at k * 10 ms of its clock, that is at
            // k * 10 * den / num on the clock of T; the first at 0.
            for k in 0u64..720_000 {
                let at = k * 10 * den / num;
                if res.has(at) {
                    res.take();
                } else {
                    emptied = true;
                    break;
                }
            }
            assert_eq!(emptied, empties, "{num}/{den}");
        }
    }
}
