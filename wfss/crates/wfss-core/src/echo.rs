// The echo of section 20 of the specification, on T: T puts a PING with 4
// random bytes in each of its records but the first and the one with BYE,
// different from the PINGs still unanswered, and remembers when it sent it on
// its raw clock. A PONG answers its PING and every PING sent before it; a PONG
// with a value that is not one of the unanswered PINGs (never sent, already
// answered, older than the last answered) is a protocol error. The age of the
// echo e is now minus the sending instant of the most recent PING that got an
// answer, or of the first PING before any answer; beyond 3 s the session
// closes with BYE 5. So at most 31 PINGs are unanswered: a 32nd would need an
// echo already stopped for 3 s.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The PINGs of T and the age of the echo.

use alloc::collections::VecDeque;

use crate::Error;
use crate::consts::PINGS_UNANSWERED_MAX;
use crate::rng::Rng;

/// The PINGs of T.
#[derive(Debug, Default)]
pub struct Pings {
    /// The unanswered PINGs, oldest first: value and sending instant.
    sent: VecDeque<([u8; 4], u64)>,
    /// The sending instant of the most recent answered PING, or of the
    /// first PING before any answer.
    base: Option<u64>,
}

/// Why a PONG was refused: the session closes with BYE 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadPong;

impl Pings {
    /// A new PING sent at `now`: its value, random and different from the
    /// unanswered ones. [`Error::State`] if 31 are unanswered (the echo has
    /// stopped: the caller closes with BYE 5).
    pub fn ping(&mut self, now: u64, rng: &mut dyn Rng) -> Result<[u8; 4], Error> {
        if self.sent.len() >= PINGS_UNANSWERED_MAX {
            return Err(Error::State);
        }
        let v = loop {
            let mut v = [0u8; 4];
            rng.fill(&mut v)?;
            if !self.sent.iter().any(|(s, _)| *s == v) {
                break v;
            }
        };
        self.sent.push_back((v, now));
        if self.base.is_none() {
            self.base = Some(now);
        }
        Ok(v)
    }

    /// A PONG arrived at `now`: the round trip of its PING; it answers that
    /// PING and every older one.
    pub fn pong(&mut self, v: [u8; 4], now: u64) -> Result<u64, BadPong> {
        let at = self.sent.iter().position(|(s, _)| *s == v).ok_or(BadPong)?;
        let mut sent_at = 0;
        for _ in 0..=at {
            if let Some((_, t)) = self.sent.pop_front() {
                sent_at = t;
            }
        }
        self.base = Some(sent_at);
        Ok(now.saturating_sub(sent_at))
    }

    /// The age of the echo at `now`; `None` before the first PING.
    #[must_use]
    pub fn age(&self, now: u64) -> Option<u64> {
        self.base.map(|b| now.saturating_sub(b))
    }

    /// The instant the age of the echo counts from; `None` before the
    /// first PING.
    #[must_use]
    pub fn base(&self) -> Option<u64> {
        self.base
    }

    /// The PINGs still unanswered.
    #[must_use]
    pub fn unanswered(&self) -> usize {
        self.sent.len()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    use super::{BadPong, Pings};
    use crate::Error;
    use crate::rng::Rng;

    /// Values 0, 0, 1, 1, 2, 2, ...: every second draw repeats.
    struct Twice(u32);

    impl Rng for Twice {
        fn fill(&mut self, out: &mut [u8]) -> Result<(), Error> {
            let v = (self.0 / 2).to_be_bytes();
            self.0 += 1;
            for (o, b) in out.iter_mut().zip(v.iter().cycle()) {
                *o = *b;
            }
            Ok(())
        }
    }

    #[test]
    fn pongs_answer_their_ping_and_the_older_ones() {
        let mut p = Pings::default();
        let mut rng = Twice(0);
        assert_eq!(p.age(0), None);
        let a = p.ping(100, &mut rng).unwrap();
        let b = p.ping(200, &mut rng).unwrap();
        let c = p.ping(300, &mut rng).unwrap();
        assert_ne!(a, b, "a value different from the unanswered ones");
        assert_eq!(p.age(1000), Some(900), "from the first PING");
        assert_eq!(p.pong(b, 350), Ok(150));
        assert_eq!(p.unanswered(), 1);
        assert_eq!(p.age(1000), Some(800));
        // Already answered, older than the last answered, never sent.
        assert_eq!(p.pong(b, 360), Err(BadPong));
        assert_eq!(p.pong(a, 360), Err(BadPong));
        assert_eq!(p.pong([9; 4], 360), Err(BadPong));
        assert_eq!(p.pong(c, 400), Ok(100));
        assert_eq!(p.unanswered(), 0);
    }

    #[test]
    fn at_most_31_unanswered() {
        let mut p = Pings::default();
        let mut rng = Twice(0);
        for i in 0..31 {
            p.ping(i * 100, &mut rng).unwrap();
        }
        assert_eq!(p.ping(3100, &mut rng), Err(Error::State));
    }
}
