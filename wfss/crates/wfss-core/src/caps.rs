// The caps of the entry (section 15 of the specification), realized
// as section 15.1 says: a request that a cap cannot serve at once waits in a
// queue per key (a source, or a chain for the cap of the tags with a hint);
// the queues are served one request at a time at the rate of the cap, fairly
// (start-time fair queuing: the k-th pending request of a key is served
// after the (k-1)-th of every other key, whatever they ask); a request not
// served within 1 s of the arrival of its message is dropped. The mac1 cap has
// two classes (TCP sources for WFSS, UDP sources for WFAS v3, section 15.2):
// when both have work they take turns, so each gets at least half, and what
// one does not use goes to the other.
//
// The rate is a parameter of the caller (measured on the slowest device);
// every cost is in units of the cap (HMACs, or handshakes).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Fair caps with queues.

use alloc::collections::BTreeMap;

use crate::Error;
use crate::consts::CAP_QUEUE_MS;

/// A request in a queue: the number the caller gave it.
pub type Request = u64;

#[derive(Clone, Copy, Debug)]
struct Pending<K> {
    req: Request,
    key: K,
    arrival: u64,
    cost: u64,
    start: u64,
}

#[derive(Debug)]
struct Class<K: Ord + Copy> {
    /// (finish tag, sequence) -> request: served smallest first.
    queue: BTreeMap<(u64, u64), Pending<K>>,
    /// (arrival, sequence) -> finish tag: expired oldest first.
    by_arrival: BTreeMap<(u64, u64), u64>,
    /// The finish tag of the last pending request of each key.
    last: BTreeMap<K, u64>,
    /// Virtual time: the start tag of the last request served.
    vtime: u64,
}

impl<K: Ord + Copy> Class<K> {
    fn new() -> Self {
        Self {
            queue: BTreeMap::new(),
            by_arrival: BTreeMap::new(),
            last: BTreeMap::new(),
            vtime: 0,
        }
    }

    fn forget(&mut self, p: &Pending<K>, finish: u64) {
        if self.last.get(&p.key) == Some(&finish) {
            if p.start > self.vtime {
                self.last.insert(p.key, p.start);
            } else {
                self.last.remove(&p.key);
            }
        }
    }
}

/// What the cap gives back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Serve this request now: its cost is spent.
    Serve(Request),
    /// This request waited 1 s: dropped; its connection closes.
    Expired(Request),
    /// Nothing to serve now; ask again at this instant (ms), or when a
    /// request arrives (`None`: the queues are empty).
    Wait(Option<u64>),
}

/// A cap of `rate` units per second, shared fairly among keys, with one or
/// two classes.
#[derive(Debug)]
pub struct FairCap<K: Ord + Copy> {
    rate: u64,
    /// Thousandths of a unit available, at most `burst`. It goes below zero
    /// when a request costs more than what was there: the debt delays the
    /// next requests, so the rate holds on average whatever the costs.
    tokens: i64,
    burst: i64,
    last: u64,
    capacity: usize,
    classes: [Class<K>; 2],
    two: bool,
    turn: usize,
    seq: u64,
}

impl<K: Ord + Copy> FairCap<K> {
    /// A cap of `rate` units per second (at least 1), at most `capacity`
    /// requests waiting in all, with two classes if `two`. The burst is 10
    /// ms of the rate, at least one unit; the cap starts full at `now`.
    pub fn new(rate: u64, capacity: usize, two: bool, now: u64) -> Result<Self, Error> {
        if rate == 0 || capacity == 0 {
            return Err(Error::State);
        }
        let burst = i64::try_from((rate / 100).max(1).checked_mul(1000).ok_or(Error::State)?)
            .map_err(|_| Error::State)?;
        Ok(Self {
            rate,
            tokens: burst,
            burst,
            last: now,
            capacity,
            classes: [Class::new(), Class::new()],
            two,
            turn: 0,
            seq: 0,
        })
    }

    fn refill(&mut self, now: u64) {
        let dt = now.saturating_sub(self.last);
        self.last = self.last.max(now);
        let add = i64::try_from(dt.saturating_mul(self.rate)).unwrap_or(i64::MAX);
        self.tokens = self.tokens.saturating_add(add).min(self.burst);
    }

    fn waiting(&self) -> usize {
        self.classes.iter().map(|c| c.queue.len()).sum()
    }

    /// Queue request `req` of `key`, in class `class` (0, or 1 for the
    /// second class), costing `cost` units, arrived at `now`. If the queues
    /// are full, the request with the largest finish tag is dropped (it may
    /// be this one) and returned.
    pub fn push(
        &mut self,
        class: usize,
        key: K,
        req: Request,
        cost: u64,
        now: u64,
    ) -> Result<Option<Request>, Error> {
        if class > usize::from(self.two) || cost == 0 {
            return Err(Error::State);
        }
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        let c = self.classes.get_mut(class).ok_or(Error::State)?;
        let start = c.last.get(&key).copied().unwrap_or(0).max(c.vtime);
        let finish = start.saturating_add(cost);
        c.last.insert(key, finish);
        c.queue.insert(
            (finish, seq),
            Pending {
                req,
                key,
                arrival: now,
                cost,
                start,
            },
        );
        c.by_arrival.insert((now, seq), finish);
        if self.waiting() > self.capacity {
            // Drop the most unfair request: the largest finish tag of the
            // fuller class.
            let fuller =
                usize::from(self.two && self.classes[1].queue.len() > self.classes[0].queue.len());
            let c = self.classes.get_mut(fuller).ok_or(Error::State)?;
            if let Some(((f, s), p)) = c.queue.pop_last() {
                c.by_arrival.remove(&(p.arrival, s));
                c.forget(&p, f);
                return Ok(Some(p.req));
            }
        }
        Ok(None)
    }

    /// The next action at `now`: an expired request first, then a request
    /// to serve if the cap has a unit for it, taking the classes in turn.
    pub fn next(&mut self, now: u64) -> Next {
        self.refill(now);
        for class in &mut self.classes {
            if let Some((&(arrival, seq), &finish)) = class.by_arrival.first_key_value()
                && now.saturating_sub(arrival) >= CAP_QUEUE_MS
            {
                class.by_arrival.remove(&(arrival, seq));
                if let Some(pending) = class.queue.remove(&(finish, seq)) {
                    class.forget(&pending, finish);
                    return Next::Expired(pending.req);
                }
            }
        }
        let count = if self.two { 2 } else { 1 };
        let mut shortest: Option<u64> = None;
        for offset in 0..count {
            let idx = (self.turn + offset) % count;
            let Some(class) = self.classes.get_mut(idx) else {
                continue;
            };
            let Some((&(finish, seq), head)) = class.queue.first_key_value() else {
                continue;
            };
            // One unit is enough to start; the rest of the cost is a debt.
            if self.tokens >= 1000 {
                let pending = *head;
                let need = i64::try_from(pending.cost.saturating_mul(1000)).unwrap_or(i64::MAX);
                class.queue.remove(&(finish, seq));
                class.by_arrival.remove(&(pending.arrival, seq));
                class.vtime = class.vtime.max(pending.start);
                if class.last.get(&pending.key) == Some(&finish) {
                    class.last.remove(&pending.key);
                }
                self.tokens = self.tokens.saturating_sub(need);
                self.turn = (idx + 1) % count;
                return Next::Serve(pending.req);
            }
            let missing = u64::try_from(1000i64.saturating_sub(self.tokens)).unwrap_or(u64::MAX);
            let wait = missing.div_ceil(self.rate);
            shortest = Some(shortest.map_or(wait, |w| w.min(wait)));
        }
        Next::Wait(shortest.map(|w| now.saturating_add(w.max(1))))
    }

    /// Requests waiting.
    #[must_use]
    pub fn len(&self) -> usize {
        self.waiting()
    }

    /// No request waiting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waiting() == 0
    }
}
