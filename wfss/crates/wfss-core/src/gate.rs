// The state of one chain at the ingress of T (sections 13.4 to 13.6 and 16 of
// the specification): the Hello counter and
// its twin window, the kinds of a Hello, free and busy, the opening pause,
// the lane of the old counters and the twins with their caps per source, the
// connection that takes the chain at the tag of its Init, the read-only
// handshakes and their cap per source, the connections that wait for a BYE 6
// after an outcome 6. The names: busy ("hs", "fin"),
// holder, pause, twin, fresh.
//
// Instants are on the raw clock, in ms. The per-source tables forget their
// entries 2 s after they were made, in the order they were made.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! One chain at the ingress of T.

use alloc::collections::{BTreeMap, VecDeque};

use crate::addr::Ip;
use crate::consts::{BUSY_MS, LANE_MS, PAUSE_MS, RO_PER_SOURCE_MS, SIX_WAITING_MAX, TWIN_MS};
use crate::counter::{Kind, TCounter};
use crate::openings::ConnId;

/// A table of the last instant per source, forgetting after `ttl`.
#[derive(Debug)]
struct PerSource {
    ttl: u64,
    last: BTreeMap<Ip, u64>,
    order: VecDeque<(u64, Ip)>,
}

impl PerSource {
    fn new(ttl: u64) -> Self {
        Self {
            ttl,
            last: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }

    fn prune(&mut self, now: u64) {
        while let Some(&(t, ip)) = self.order.front() {
            if now.saturating_sub(t) < self.ttl {
                break;
            }
            self.order.pop_front();
            if self.last.get(&ip) == Some(&t) {
                self.last.remove(&ip);
            }
        }
    }

    /// True if `ip` has an entry younger than `ttl`.
    fn recent(&mut self, ip: Ip, now: u64) -> bool {
        self.prune(now);
        self.last.contains_key(&ip)
    }

    fn mark(&mut self, ip: Ip, now: u64) {
        self.last.insert(ip, now);
        self.order.push_back((now, ip));
    }

    fn clear(&mut self) {
        self.last.clear();
        self.order.clear();
    }
}

/// What T does with a Hello whose tag verified (step 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelloVerdict {
    /// Close at the fixed instant.
    Close,
    /// Send the Challenge at its fixed instant.
    Challenge {
        /// The connection cannot be evicted for 500 ms from the Challenge.
        nonevictable: bool,
    },
}

/// What the Hello did to the chain, besides the verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelloEffect {
    /// The kind of the Hello.
    pub kind: Kind,
    /// The maximum moved (a restricting write is due, section 13.2).
    pub burned: bool,
    /// The counter was beyond the threshold: the chain is now blocked with
    /// the alarm (a restricting write is due).
    pub alarm: bool,
}

/// What T does at the tag of an Init (step 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitVerdict {
    /// This connection takes the chain.
    Take,
    /// Read-only (step 4, section 16.1).
    ReadOnly,
    /// A handshake past its tag holds the chain: wait until it finishes,
    /// then read-only, within the answer deadline.
    WaitHolder,
    /// The cap of the read-only handshakes per source: close.
    Close,
    /// The chain is blocked: steps 5 to 7 without any write, outcome 5 if
    /// the psk matches (step 4).
    Blocked,
}

/// One chain at the ingress of T.
#[derive(Debug)]
pub struct ChainGate {
    counter: TCounter,
    blocked: bool,
    /// The connection past the tag of its Init, with the arrival of its
    /// Init.
    holder: Option<(ConnId, u64)>,
    /// When the last holder finished: busy for 2 s.
    finished_at: Option<u64>,
    /// The last holder was slow on T (section 16.3).
    holder_slow: bool,
    /// The opening pause ends at this instant.
    pause_until: Option<u64>,
    /// The connection of the current new Hello and its first twin while
    /// they may still take the chain, and whether that new Hello was
    /// not evictable.
    fresh: Option<(ConnId, bool)>,
    first_twin: Option<ConnId>,
    lane: PerSource,
    twins: PerSource,
    read_only: PerSource,
    six_waiting: VecDeque<ConnId>,
}

impl ChainGate {
    /// The chain with the maximum read from its record.
    #[must_use]
    pub fn new(max: u64, blocked: bool) -> Self {
        Self {
            counter: TCounter::load(max),
            blocked,
            holder: None,
            finished_at: None,
            holder_slow: false,
            pause_until: None,
            fresh: None,
            first_twin: None,
            lane: PerSource::new(LANE_MS),
            twins: PerSource::new(TWIN_MS),
            read_only: PerSource::new(RO_PER_SOURCE_MS),
            six_waiting: VecDeque::new(),
        }
    }

    /// The maximum m.
    #[must_use]
    pub fn max(&self) -> u64 {
        self.counter.max()
    }

    /// The chain is blocked.
    #[must_use]
    pub fn blocked(&self) -> bool {
        self.blocked
    }

    /// Block the chain (an alarm, from any step).
    pub fn block(&mut self) {
        self.blocked = true;
    }

    /// Free (section 13.5): no handshake past its tag, none finished in the
    /// last 2 s.
    #[must_use]
    pub fn free(&self, now: u64) -> bool {
        self.holder.is_none()
            && self
                .finished_at
                .is_none_or(|t| now.saturating_sub(t) >= BUSY_MS)
    }

    /// A handshake past its tag holds the chain: its Resp or Refuse is not
    /// sent yet, or its connection closed while its write was pending (the
    /// hold ends with the write).
    #[must_use]
    pub fn held(&self) -> bool {
        self.holder.is_some()
    }

    fn in_pause(&self, now: u64) -> bool {
        self.pause_until.is_some_and(|t| now < t)
    }

    fn lane_cap(&mut self, source: Ip, now: u64) -> bool {
        if self.lane.recent(source, now) {
            return false;
        }
        self.lane.mark(source, now);
        true
    }

    /// Step 2, after the tag verified: the kind of the Hello with counter
    /// `n` from `source`, and what T does.
    pub fn hello(
        &mut self,
        conn: ConnId,
        source: Ip,
        n: u64,
        now: u64,
    ) -> (HelloVerdict, HelloEffect) {
        let kind = self.counter.kind(n, now);
        let mut effect = HelloEffect {
            kind,
            burned: false,
            alarm: false,
        };
        if self.blocked {
            let verdict = if self.lane_cap(source, now) {
                HelloVerdict::Challenge {
                    nonevictable: false,
                }
            } else {
                HelloVerdict::Close
            };
            return (verdict, effect);
        }
        let open = self.free(now) && !self.in_pause(now);
        let verdict = match kind {
            Kind::New => {
                self.counter.burn(n, now);
                effect.burned = true;
                // A second new Hello of the chain, while the first may still
                // take it, is evictable.
                let nonevictable = open && self.fresh.is_none();
                self.fresh = Some((conn, nonevictable));
                self.first_twin = None;
                self.twins.clear();
                HelloVerdict::Challenge { nonevictable }
            }
            Kind::Twin => {
                if self.twins.recent(source, now) {
                    HelloVerdict::Close
                } else {
                    self.twins.mark(source, now);
                    let first = self.first_twin.is_none();
                    if first {
                        self.first_twin = Some(conn);
                    }
                    let parent_nonevictable = self.fresh.is_some_and(|(_, ne)| ne);
                    HelloVerdict::Challenge {
                        nonevictable: first && parent_nonevictable && !self.in_pause(now),
                    }
                }
            }
            Kind::Recent => HelloVerdict::Close,
            Kind::Old => {
                if self.lane_cap(source, now) {
                    HelloVerdict::Challenge {
                        nonevictable: false,
                    }
                } else {
                    HelloVerdict::Close
                }
            }
            Kind::Beyond => {
                self.blocked = true;
                effect.alarm = true;
                if self.lane_cap(source, now) {
                    HelloVerdict::Challenge {
                        nonevictable: false,
                    }
                } else {
                    HelloVerdict::Close
                }
            }
        };
        (verdict, effect)
    }

    /// A connection ended (closed, evicted, or past its deadline) before
    /// taking the chain. If it was the connection of the new Hello or its
    /// first twin, and nobody took the chain, the opening pause starts.
    pub fn ended_before_tag(&mut self, conn: ConnId, challenged: bool, now: u64) {
        let was_fresh = self.fresh.is_some_and(|(c, _)| c == conn) || self.first_twin == Some(conn);
        if self.fresh.is_some_and(|(c, _)| c == conn) {
            self.fresh = None;
        }
        if self.first_twin == Some(conn) {
            self.first_twin = None;
        }
        if was_fresh && challenged && self.holder.is_none() {
            self.pause_until = Some(now.saturating_add(PAUSE_MS));
        }
    }

    /// Step 3, the tag of the Init of `conn` from `source` verified at
    /// `now` (the arrival of the Init).
    pub fn init_tag(&mut self, conn: ConnId, source: Ip, now: u64) -> InitVerdict {
        if self.blocked {
            return InitVerdict::Blocked;
        }
        if self.free(now) {
            self.holder = Some((conn, now));
            self.fresh = None;
            self.first_twin = None;
            return InitVerdict::Take;
        }
        if self.read_only.recent(source, now) {
            return InitVerdict::Close;
        }
        self.read_only.mark(source, now);
        if self.holder.is_some() {
            InitVerdict::WaitHolder
        } else {
            InitVerdict::ReadOnly
        }
    }

    /// The holder `conn` finished at `now`: the last event of its handshake
    /// on T, its Resp or Refuse sent, or its connection closed, but never
    /// before the end of its chain write. `slow`: more than 0.8 s from its
    /// Init to the end of that write, or the write over 0.15 s.
    pub fn finished(&mut self, conn: ConnId, now: u64, slow: bool) {
        if self.holder.is_some_and(|(c, _)| c == conn) {
            self.holder = None;
            self.finished_at = Some(now);
            self.holder_slow = slow;
        }
    }

    /// A read-only handshake behind the last holder does not count if that
    /// holder was slow.
    #[must_use]
    pub fn holder_was_slow(&self) -> bool {
        self.holder_slow
    }

    /// After an outcome 6, `conn` waits for the first record of R. If three
    /// already wait, the oldest stops waiting and is returned: the caller
    /// closes it, and the chain is blocked with the alarm.
    pub fn six_wait(&mut self, conn: ConnId) -> Option<ConnId> {
        self.six_waiting.push_back(conn);
        if self.six_waiting.len() > SIX_WAITING_MAX {
            self.blocked = true;
            return self.six_waiting.pop_front();
        }
        None
    }

    /// `conn` no longer waits for a first record (it came, or its 2 s
    /// passed).
    pub fn six_done(&mut self, conn: ConnId) {
        self.six_waiting.retain(|&c| c != conn);
    }
}
