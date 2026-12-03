// The openings and the slots of the ingress of T (sections 12.3 and 12.4 of
// the specification). Openings: at most 16 in
// all, 2 per source and 8 per IPv6 /64, nested; a connection that enters a
// full cap evicts, in the narrowest full cap that contains it, the oldest
// connection with an incomplete Hello, otherwise the oldest evictable one with
// a Challenge; without a victim it does not enter. Slots: every connection
// takes one at its arrival; at full slots the arrival frees the slot that
// arrived first. Both structures only account: the machine of the ingress
// decides what a closure, an eviction or a lost slot means.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Openings and slots.

use alloc::collections::BTreeMap;

use crate::addr::Ip;
use crate::consts::{OPENINGS_PER_PREFIX, OPENINGS_PER_SOURCE, OPENINGS_TOTAL};

/// A connection of the ingress, by a number the machine gives it.
pub type ConnId = u64;

#[derive(Clone, Copy, Debug)]
struct Entry {
    id: ConnId,
    source: Ip,
    /// Arrival order: smaller is older.
    seq: u64,
    challenged: bool,
    evictable: bool,
}

/// What entering the openings did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entered {
    /// It entered.
    Yes,
    /// It entered and evicted this connection, which the caller closes.
    Evicted(ConnId),
    /// A cap was full and no connection could be evicted: it did not enter.
    Full,
}

/// The openings.
#[derive(Debug)]
pub struct Openings {
    entries: [Option<Entry>; OPENINGS_TOTAL],
}

impl Default for Openings {
    fn default() -> Self {
        Self {
            entries: [None; OPENINGS_TOTAL],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Source,
    Prefix,
    Total,
}

impl Openings {
    fn in_group(e: &Entry, g: Group, source: Ip) -> bool {
        match g {
            Group::Source => e.source == source,
            Group::Prefix => {
                source.prefix64().is_some() && e.source.prefix64() == source.prefix64()
            }
            Group::Total => true,
        }
    }

    fn count(&self, g: Group, source: Ip) -> usize {
        self.entries
            .iter()
            .flatten()
            .filter(|e| Self::in_group(e, g, source))
            .count()
    }

    /// Enter `id` from `source`, arrived as the `seq`-th connection;
    /// `challenged`: it has had its Challenge; `evictable`: it may be
    /// evicted (always true with an incomplete Hello). A connection already
    /// in the openings is updated in place.
    pub fn enter(
        &mut self,
        id: ConnId,
        source: Ip,
        seq: u64,
        challenged: bool,
        evictable: bool,
    ) -> Entered {
        let entry = Entry {
            id,
            source,
            seq,
            challenged,
            evictable: evictable || !challenged,
        };
        if let Some(e) = self.entries.iter_mut().flatten().find(|e| e.id == id) {
            *e = entry;
            return Entered::Yes;
        }
        let full = |g: Group, cap: usize| self.count(g, source) >= cap;
        let narrowest = if full(Group::Source, OPENINGS_PER_SOURCE) {
            Some(Group::Source)
        } else if source.prefix64().is_some() && full(Group::Prefix, OPENINGS_PER_PREFIX) {
            Some(Group::Prefix)
        } else if full(Group::Total, OPENINGS_TOTAL) {
            Some(Group::Total)
        } else {
            None
        };
        let mut evicted = None;
        if let Some(g) = narrowest {
            let in_g = |e: &&Entry| Self::in_group(e, g, source);
            let victim = self
                .entries
                .iter()
                .flatten()
                .filter(in_g)
                .filter(|e| !e.challenged)
                .min_by_key(|e| e.seq)
                .or_else(|| {
                    self.entries
                        .iter()
                        .flatten()
                        .filter(in_g)
                        .filter(|e| e.evictable)
                        .min_by_key(|e| e.seq)
                })
                .map(|e| e.id);
            match victim {
                Some(v) => {
                    self.leave(v);
                    evicted = Some(v);
                }
                None => return Entered::Full,
            }
        }
        match self.entries.iter_mut().find(|e| e.is_none()) {
            Some(free) => *free = Some(entry),
            None => return Entered::Full,
        }
        evicted.map_or(Entered::Yes, Entered::Evicted)
    }

    /// `id` leaves the openings (its Hello is complete and waits for its
    /// checks, or it closed, or it finished its handshake). True if it was
    /// there.
    pub fn leave(&mut self, id: ConnId) -> bool {
        match self
            .entries
            .iter_mut()
            .find(|e| e.is_some_and(|x| x.id == id))
        {
            Some(slot) => {
                *slot = None;
                true
            }
            None => false,
        }
    }

    /// Mark `id` evictable or not (the 500 ms of a new Hello end; the chain
    /// was taken at step 3).
    pub fn set_evictable(&mut self, id: ConnId, evictable: bool) {
        if let Some(e) = self.entries.iter_mut().flatten().find(|e| e.id == id) {
            e.evictable = evictable || !e.challenged;
        }
    }

    /// `id` is in the openings.
    #[must_use]
    pub fn contains(&self, id: ConnId) -> bool {
        self.entries.iter().flatten().any(|e| e.id == id)
    }

    /// Connections in the openings.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// No connection in the openings.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The slots: the connections in the order of their arrival.
#[derive(Debug)]
pub struct Slots {
    cap: usize,
    by_arrival: BTreeMap<u64, ConnId>,
}

impl Slots {
    /// `cap` slots (section 12.4: what the descriptors leave after the
    /// reserve, at most 4096; the caller does not open the port below 256).
    #[must_use]
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            by_arrival: BTreeMap::new(),
        }
    }

    /// The `seq`-th connection arrives and takes a slot. At full slots the
    /// slot that arrived first is freed: its connection is returned, and the
    /// caller closes it, or, if it cannot be evicted, lets it go on without a
    /// slot, inside the reserve.
    pub fn arrive(&mut self, seq: u64, id: ConnId) -> Option<ConnId> {
        let freed = if self.by_arrival.len() >= self.cap {
            self.by_arrival.pop_first().map(|(_, v)| v)
        } else {
            None
        };
        self.by_arrival.insert(seq, id);
        freed
    }

    /// The connection of arrival `seq` closed or became a session.
    pub fn release(&mut self, seq: u64) {
        self.by_arrival.remove(&seq);
    }

    /// Slots in use.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_arrival.len()
    }

    /// No slot in use.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_arrival.is_empty()
    }
}
