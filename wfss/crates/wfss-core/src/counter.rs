// The Hello counters (section 13 of the specification): on R the
// limit written ahead in blocks of 32 (section 13.1), the skip of 64 after 3
// silent attempts and the maximum of T from a Resp; on T the maximum m, the
// twin window and the five kinds of a Hello (section 13.4), named new, twin,
// recent and old (beyond is the threshold of section 13.4).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Hello counters of R and of T.

use crate::Error;
use crate::consts::{
    COUNTER_LIMIT, R_BLOCK, R_SILENT_ATTEMPTS, R_SKIP, RECENT, T_MAX_LIMIT, THRESHOLD, TWIN_MS,
};

/// The counter of R on one chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RCounter {
    limit: u64,
    next: u64,
    silent: u32,
    skipped: bool,
}

/// What R must do before its next Hello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    /// Send the Hello with this counter.
    Ready(u64),
    /// First write the chain with this limit (rule 3); then ask again.
    WriteLimit(u64),
}

impl RCounter {
    /// Load the chain: the next value is the limit written plus 1.
    pub fn load(limit: u64) -> Result<Self, Error> {
        let next = limit.checked_add(1).ok_or(Error::Exhausted)?;
        if next >= COUNTER_LIMIT {
            return Err(Error::Exhausted);
        }
        Ok(Self {
            limit,
            next,
            silent: 0,
            skipped: false,
        })
    }

    /// The limit written.
    #[must_use]
    pub fn limit(&self) -> u64 {
        self.limit
    }

    /// The counter of the next Hello, or the limit to write first. The
    /// counter is used: call again only for the next Hello.
    pub fn take(&mut self) -> Result<Take, Error> {
        if self.next > self.limit {
            let limit = self.next.checked_add(R_BLOCK - 1).ok_or(Error::Exhausted)?;
            if limit >= COUNTER_LIMIT {
                return Err(Error::Exhausted);
            }
            return Ok(Take::WriteLimit(limit));
        }
        let n = self.next;
        self.next = n.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(Take::Ready(n))
    }

    /// The write of `limit` succeeded.
    pub fn written(&mut self, limit: u64) {
        if limit > self.limit {
            self.limit = limit;
        }
    }

    /// An attempt on a connection that opened ended without a Challenge.
    /// After 3 in a row, the next value moves 64 ahead, once until a Resp.
    pub fn silent(&mut self) -> Result<(), Error> {
        self.silent = self.silent.saturating_add(1);
        if self.silent >= R_SILENT_ATTEMPTS && !self.skipped {
            self.next = self.next.checked_add(R_SKIP).ok_or(Error::Exhausted)?;
            self.skipped = true;
            self.silent = 0;
        }
        Ok(())
    }

    /// A Challenge arrived: the silent attempts start again.
    pub fn challenge(&mut self) {
        self.silent = 0;
    }

    /// A Resp that passed its checks carries the maximum of T: the next
    /// value moves beyond it. A maximum above 2^62 (section 13.1): the chain is
    /// unusable (the caller closes, writes nothing, and asks to pair again).
    pub fn resp(&mut self, t_max: u64) -> Result<(), Error> {
        if t_max > T_MAX_LIMIT {
            return Err(Error::Exhausted);
        }
        let beyond = t_max.checked_add(1).ok_or(Error::Exhausted)?;
        if beyond > self.next {
            self.next = beyond;
        }
        self.skipped = false;
        self.silent = 0;
        Ok(())
    }

    /// The limit the write after a Resp must carry, if the next value went
    /// past the limit written.
    #[must_use]
    pub fn limit_after_resp(&self) -> Option<u64> {
        (self.next > self.limit).then(|| self.next.saturating_add(R_BLOCK - 1))
    }
}

/// The kind of a Hello whose tag verified (section 13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// m < n <= m + 2^24: burned at once.
    New,
    /// n = m within the twin window.
    Twin,
    /// m - 63 <= n <= m, not a twin: closed.
    Recent,
    /// n <= m - 64: the lane.
    Old,
    /// n > m + 2^24: the chain is blocked with the alarm; the lane.
    Beyond,
}

/// The maximum m of T on one chain and its twin window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TCounter {
    max: u64,
    /// Raw-clock instant (ms) at which a new Hello burned `max`.
    burned_at: Option<u64>,
}

impl TCounter {
    /// The maximum read from the chain record.
    #[must_use]
    pub fn load(max: u64) -> Self {
        Self {
            max,
            burned_at: None,
        }
    }

    /// The maximum.
    #[must_use]
    pub fn max(&self) -> u64 {
        self.max
    }

    /// The kind of a Hello with counter `n` (1 to 2^63 - 1) at `now` (raw
    /// clock, ms).
    #[must_use]
    pub fn kind(&self, n: u64, now: u64) -> Kind {
        let m = self.max;
        if n > m {
            if n - m <= THRESHOLD {
                Kind::New
            } else {
                Kind::Beyond
            }
        } else if n == m
            && self
                .burned_at
                .is_some_and(|t| now.saturating_sub(t) < TWIN_MS)
        {
            Kind::Twin
        } else if m - n < RECENT {
            Kind::Recent
        } else {
            Kind::Old
        }
    }

    /// Burn a new counter: m := n, and the twin window opens at `now`.
    /// Restricting: it holds in RAM at once (section 13.2).
    pub fn burn(&mut self, n: u64, now: u64) {
        if n > self.max {
            self.max = n;
            self.burned_at = Some(now);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    use super::{Kind, RCounter, TCounter, Take};
    use crate::consts::{COUNTER_LIMIT, THRESHOLD};

    #[test]
    fn r_blocks_skip_and_resp() {
        let mut c = RCounter::load(0).unwrap();
        assert_eq!(c.take().unwrap(), Take::WriteLimit(32));
        c.written(32);
        for n in 1..=32 {
            assert_eq!(c.take().unwrap(), Take::Ready(n));
        }
        assert_eq!(c.take().unwrap(), Take::WriteLimit(64));
        // A crash before the write: reload from the limit written, 32.
        let mut c = RCounter::load(32).unwrap();
        assert_eq!(c.take().unwrap(), Take::WriteLimit(64));
        c.written(64);
        assert_eq!(c.take().unwrap(), Take::Ready(33));
        // Three silent attempts: 64 ahead, once.
        c.silent().unwrap();
        c.silent().unwrap();
        c.silent().unwrap();
        assert_eq!(c.take().unwrap(), Take::WriteLimit(34 + 64 + 31));
        for _ in 0..3 {
            c.silent().unwrap();
        }
        c.written(34 + 64 + 31);
        assert_eq!(c.take().unwrap(), Take::Ready(34 + 64));
        // The maximum of T moves R beyond it.
        c.resp(1000).unwrap();
        assert_eq!(c.limit_after_resp(), Some(1001 + 31));
        assert!(c.resp((1 << 62) + 1).is_err());
        assert!(RCounter::load(COUNTER_LIMIT - 1).is_err());
        let mut end = RCounter::load(COUNTER_LIMIT - 20).unwrap();
        assert!(end.take().is_err());
    }

    #[test]
    fn t_kinds() {
        let mut t = TCounter::load(100);
        assert_eq!(t.kind(101, 0), Kind::New);
        assert_eq!(t.kind(100 + THRESHOLD, 0), Kind::New);
        assert_eq!(t.kind(101 + THRESHOLD, 0), Kind::Beyond);
        assert_eq!(t.kind(100, 0), Kind::Recent); // loaded: no twin window
        assert_eq!(t.kind(37, 0), Kind::Recent);
        assert_eq!(t.kind(36, 0), Kind::Old);
        t.burn(150, 5000);
        assert_eq!(t.kind(150, 6999), Kind::Twin);
        assert_eq!(t.kind(150, 7000), Kind::Recent);
        assert_eq!(t.kind(149, 5001), Kind::Recent);
        assert_eq!(t.kind(86, 5001), Kind::Old);
        assert_eq!(t.kind(87, 5001), Kind::Recent);
        t.burn(140, 8000);
        assert_eq!(t.max(), 150);
        let small = TCounter::load(5);
        assert_eq!(small.kind(1, 0), Kind::Recent);
    }
}
