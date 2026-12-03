// The connection machine of the ingress of T (sections 12 to 16 of the
// specification): steps 1 to 8 of section 14 for every connection on
// port 14114, sans-IO. It puts together the parts: addresses (addr), slots and
// openings (openings), the hint index (hints), the caps with their fair
// queues (caps), one ChainGate per chain (gate), the handshake of T
// (handshake::Responder) and the chain rules (chain).
//
// The caller gives events with the instants of the kernel (raw clock, ms) and
// calls `poll` at the instant of the last `Action::Wake`. The machine keeps
// every output until its instant has come: a Challenge leaves at the arrival
// of the Hello + 10 ms, never earlier; a closure without an answer of steps 1
// to 4 at the arrival of its message + 100 ms, or at its deadline. So what is
// seen depends only on the arrivals, not on which check failed or how
// long it took, as long as the checks end within those instants.
//
// Every cryptographic check is a request of one of the caps (section 15): it
// runs when the cap serves it, in `poll`. Writes of a chain are requests to
// the caller (`Action::Write`), answered with `Event::WriteDone`; a Resp or a
// Refuse that needs a write leaves only after it succeeded (rule 3, section 11.3).
// Restricting changes (the maximum, errors, blocked) hold at once. Rule
// 6 (`Event::Confirmed`, from the session of the chain) is an advancing
// change of its own: it waits for a pending advancing write of the chain,
// enters every image from its write on (also the record of a handshake that
// takes the chain meanwhile), and enters the state, and so the announcement
// of T in its next Resp, only when its write succeeded. BYE 6 in the first
// record of R of a session (`Event::Bye6`) is the alarm, as after outcome 6.
//
// The writer of the caller (section 6.6) and this machine
// share one contract. Every `Action::Write` and `Action::Dirty` carries the
// whole image of the record of its chain as it must be on disk from then on
// (the record of a pending advancing write with the restricting changes made
// since, otherwise the record in the state, with the confirmation being
// written if there is one); it replaces every earlier image
// of that chain. A write takes, when it starts, the last image of every
// chain, answers with `Event::WriteDone` every `Action::Write` given before
// it started, and the caller hands those events to the machine before the
// next write starts. A holder keeps its chain until its write ends, even if
// its connection closed meanwhile, so no two advancing
// writes of one chain are ever pending.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The connection machine of T.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use wfas3_sys::Device;
use wfss_wire::chain::ChainRecord;
use wfss_wire::hs::{
    CHALLENGE_LEN, Challenge, HELLO_LEN, Hello, INIT_LEN, Init, InitPayload, Outcome, PROLOGUE_LEN,
    REFUSE_LEN, RESP_LEN, RespPayload, prologue,
};

use crate::Error;
use crate::addr::{Ip, accept};
use crate::caps::{FairCap, Next};
use crate::chain::{
    TRam, accepts, advanced, block, cand, confirmed, t_read_only_refuse, t_read_only_six, t_refuse,
};
use crate::consts::{
    ANSWER_DEADLINE_MS, CHALLENGE_DELAY_MS, CLOSE_DELAY_MS, HELLO_DEADLINE_MS, INIT_DEADLINE_MS,
    NONEVICT_MS, SIX_WAIT_MS, SLOW_HANDSHAKE_MS, SLOW_SEARCH_MAX, SLOW_WRITE_MS, T_MAX_LIMIT,
};
use crate::counter::Kind;
use crate::gate::{ChainGate, HelloVerdict, InitVerdict};
use crate::handshake::{InitRead, Responder};
use crate::hints::HintIndex;
use crate::keys::{Mac1Key, PairKeys, SessionKeys, Statics};
use crate::messages::{
    build_refuse, hello_counter, hello_mac1_ok, hello_tag_ok, hint, init_entry_ok,
};
use crate::openings::{ConnId, Entered, Openings, Slots};
use crate::rng::{Rng, below};

/// The rates of the caps (section 15.1), measured on the slowest device, and
/// the sizes of the tables.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The mac1 cap, HMACs per second (shared with WFAS v3, section 15.2).
    pub mac1_rate: u64,
    /// The cap of the tags with a hint, HMACs per second.
    pub tag_rate: u64,
    /// The cap of the slow search, HMACs per second.
    pub slow_rate: u64,
    /// The cap of the handshakes, per second.
    pub handshake_rate: u64,
    /// Most requests waiting in one cap.
    pub queue: usize,
    /// Slots of the ingress (section 12.4).
    pub slots: usize,
}

/// One chain that T answers: the pair slot, its keys and its record.
pub struct AnsweredChain {
    /// The pair slot in the library.
    pub pair: u32,
    /// `s_i` (the peer) and `s_r` (this device).
    pub statics: Statics,
    /// The pair keys.
    pub keys: PairKeys,
    /// The chain record of this side, as written.
    pub record: ChainRecord,
    /// The pair is a guest.
    pub guest: bool,
}

/// The decision of step 8 that belongs to the application (permissions,
/// viewers, the pause after a no, a guest, a grant in progress): outcome 0
/// to 4 and the session parameters. The machine writes the confirmation, the
/// maximum and the local address and port itself.
pub trait Admission {
    /// The payload of the Resp for an Init of `chain` that passed steps 5
    /// to 7, with outcome 0, 1, 2, 3 or 4.
    fn decide(&mut self, chain: usize, guest: bool, asked: &InitPayload) -> RespPayload;
}

/// The context of one call: the library, the random source, the
/// application, and the two clocks (ms).
pub struct Ctx<'a> {
    /// The device of WFAS v3 (one thread, the library thread).
    pub dev: &'a Device,
    /// The random source.
    pub rng: &'a mut dyn Rng,
    /// The decision of step 8.
    pub admission: &'a mut dyn Admission,
    /// The raw clock, now.
    pub raw: u64,
    /// The boot clock, now (the 60 s windows of the alarm).
    pub boot: u64,
}

/// An event of a connection, with the instant of the kernel (raw clock).
pub enum Event<'a> {
    /// A connection arrived (its first data, or its accept).
    Arrive {
        /// The number the caller gives it.
        conn: ConnId,
        /// Peer address.
        peer: Ip,
        /// Local address.
        local: Ip,
        /// Local port.
        local_port: u16,
        /// The arrival interface is enabled (section 7.3).
        interface_ok: bool,
        /// Instant.
        at: u64,
    },
    /// The 68 bytes of a Hello arrived, the last at `at`.
    Hello {
        /// Connection.
        conn: ConnId,
        /// The bytes.
        bytes: &'a [u8; HELLO_LEN],
        /// Instant of the last byte.
        at: u64,
    },
    /// The 1364 bytes of an Init arrived, the last at `at`.
    Init {
        /// Connection.
        conn: ConnId,
        /// The bytes.
        bytes: &'a [u8; INIT_LEN],
        /// Instant of the last byte.
        at: u64,
    },
    /// A byte arrived after a message and before the answer to it.
    Extra {
        /// Connection.
        conn: ConnId,
        /// Instant.
        at: u64,
    },
    /// The peer closed or reset the connection.
    PeerClosed {
        /// Connection.
        conn: ConnId,
    },
    /// A write asked with `Action::Write` ended.
    WriteDone {
        /// The write.
        write: u64,
        /// It succeeded.
        ok: bool,
        /// Raw instant at which it started.
        started: u64,
        /// Raw instant at which it ended.
        ended: u64,
    },
    /// The first record of R after an outcome 6 arrived and verified;
    /// `bye6`: it carries BYE 6.
    FirstRecord {
        /// Connection.
        conn: ConnId,
        /// It carries BYE 6.
        bye6: bool,
    },
    /// Rule 6: in a session of `chain` T verified the first valid record of
    /// R (`session::Action::Confirm`). The confirmation is an advancing
    /// change: it waits for a pending advancing write of the chain, enters
    /// every image from its write on, and enters the state (and so the
    /// announcements of T) only when its write succeeded.
    Confirmed {
        /// The chain.
        chain: usize,
        /// The fingerprint of the session.
        fingerprint: [u8; 16],
    },
    /// The first record of R in a session of `chain` carried BYE 6
    /// (`session::Action::Bye6`): the alarm of rule 5 on R.
    Bye6 {
        /// The chain.
        chain: usize,
    },
}

/// An action for the caller, due now.
pub enum Action {
    /// Send the Challenge.
    Challenge {
        /// Connection.
        conn: ConnId,
        /// The 36 bytes.
        bytes: [u8; CHALLENGE_LEN],
    },
    /// Close the connection: `silent` with `SO_LINGER` 0 and nothing sent,
    /// otherwise a normal close after what was sent.
    Close {
        /// Connection.
        conn: ConnId,
        /// Without an answer.
        silent: bool,
    },
    /// Write the archive with this record of `chain` (rule 3; section 6.6).
    /// `advancing`: the record enters the state only if the write succeeds.
    Write {
        /// The write, answered by `Event::WriteDone`.
        write: u64,
        /// The chain.
        chain: usize,
        /// The record to write.
        record: Box<ChainRecord>,
        /// An advancing modification.
        advancing: bool,
    },
    /// A restricting change of the record of `chain` (the maximum,
    /// blocked): it holds already; write it with the next write.
    Dirty {
        /// The chain.
        chain: usize,
        /// The record as it is now.
        record: Box<ChainRecord>,
    },
    /// Send the Refuse.
    Refuse {
        /// Connection.
        conn: ConnId,
        /// The 32 bytes.
        bytes: [u8; REFUSE_LEN],
    },
    /// Send the Resp.
    Resp {
        /// Connection.
        conn: ConnId,
        /// The 1236 bytes.
        bytes: Box<[u8; RESP_LEN]>,
        /// Its outcome.
        outcome: Outcome,
    },
    /// After a Resp with outcome 0 or 4: the connection is a session and
    /// leaves the ingress.
    Session {
        /// Connection.
        conn: ConnId,
        /// The chain.
        chain: usize,
        /// The session keys.
        keys: Box<SessionKeys>,
    },
    /// The alarm on `chain` (section 16.3): show it; the pair is suspect.
    Alarm {
        /// The chain.
        chain: usize,
    },
    /// Call `poll` at this raw instant.
    Wake {
        /// Instant.
        at: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    WaitHello,
    CheckHello,
    ChallengeDue,
    Challenged,
    CheckInit,
    WaitHolder,
    Handshake,
    WaitWrite,
    SixWait,
    Closing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    Holder,
    ReadOnly,
    Blocked,
}

struct Conn {
    seq: u64,
    peer: Ip,
    local: Ip,
    local_port: u16,
    stage: Stage,
    epoch: u64,
    hello: Option<Hello>,
    hello_at: u64,
    mac1: usize,
    candidates: u64,
    chain: usize,
    n: u64,
    kind: Option<Kind>,
    nonevictable: bool,
    challenged: bool,
    challenge: [u8; 32],
    challenge_at: u64,
    init: Option<Box<Init>>,
    init_at: u64,
    path: Option<Path>,
    has_slot: bool,
    pending_resp: Option<Pending>,
}

/// A Resp ready to leave once its write succeeds: its bytes, its outcome,
/// and the session keys for outcomes 0 and 4.
type ReadyResp = (Box<[u8; RESP_LEN]>, Outcome, Option<Box<SessionKeys>>);

/// A write asked of the caller. The connection that asked it is known by
/// its number and its arrival (`seq`): the number of a closed connection may
/// be given again. `record`: for an advancing write, the record that enters
/// the state if it succeeds.
struct PendingWrite {
    conn: ConnId,
    seq: u64,
    chain: usize,
    init_at: u64,
    record: Option<Box<ChainRecord>>,
}

struct Pending {
    write: u64,
    resp: Option<ReadyResp>,
    refuse: Option<[u8; REFUSE_LEN]>,
}

#[derive(Clone, Copy, Debug)]
enum Req {
    Mac1First(ConnId),
    Mac1Rest(ConnId),
    Tag(ConnId),
    Slow(ConnId),
    InitEntry(ConnId),
    Handshake(ConnId),
    Account,
}

/// The cap a request goes to, with its key (section 15.1).
#[derive(Clone, Copy, Debug)]
enum Queue {
    /// The TCP part of the mac1 cap, per source.
    Mac1(Ip),
    /// The tags with a hint, per chain.
    Tag(usize),
    /// The slow search, per source.
    Slow(Ip),
    /// The handshakes, per source.
    Handshake(Ip),
}

#[derive(Clone, Copy, Debug)]
enum Timer {
    HelloDeadline,
    SendChallenge,
    NonEvictEnd,
    InitDeadline,
    AnswerDeadline,
    SixDeadline,
    Close(bool),
}

/// The ingress of T.
pub struct Ingress {
    chains: Vec<(AnsweredChain, TRam, ChainGate)>,
    mac1_keys: Vec<(Mac1Key, u64)>,
    hints: HintIndex,
    openings: Openings,
    slots: Slots,
    mac1_cap: FairCap<Ip>,
    tag_cap: FairCap<usize>,
    slow_cap: FairCap<Ip>,
    hs_cap: FairCap<Ip>,
    conns: BTreeMap<ConnId, Conn>,
    reqs: BTreeMap<u64, Req>,
    timers: BTreeMap<(u64, u64), (ConnId, u64, Timer)>,
    /// Pending writes, by their number.
    writes: BTreeMap<u64, PendingWrite>,
    /// Writes of a confirmation (rule 6), by their number: chain and
    /// fingerprint.
    confirms: BTreeMap<u64, (usize, [u8; 16])>,
    /// Confirmations waiting for the advancing write of their chain.
    waiting_confirms: BTreeMap<usize, [u8; 16]>,
    next_id: u64,
    out: Vec<Action>,
}

fn bit(pair: u32) -> u64 {
    1u64.checked_shl(pair).unwrap_or(0)
}

/// `base` with the restricting changes of `state`: blocked, and the maximum
/// of the Hello counter (also `max`, that of the gate). Never lower.
fn restricted(base: &ChainRecord, state: &ChainRecord, max: u64) -> ChainRecord {
    let mut r = base.duplicate();
    r.blocked |= state.blocked;
    r.hello_counter = r.hello_counter.max(state.hello_counter).max(max);
    r
}

impl Ingress {
    /// The ingress with the chains this device answers and its incoming
    /// mac1 keys (section 4.2, index order), at raw instant `now`.
    pub fn new(
        limits: Limits,
        chains: Vec<AnsweredChain>,
        mac1_keys: Vec<(Mac1Key, u64)>,
        now: u64,
    ) -> Result<Self, Error> {
        let count = chains.len().max(1);
        let mut hints = HintIndex::new(count)?;
        let mut all = Vec::new();
        for (i, c) in chains.into_iter().enumerate() {
            let max = c.record.hello_counter;
            if !c.record.blocked {
                hints.set_max(i, max, |n| hint(&c.keys, &c.statics, n))?;
            }
            let gate = ChainGate::new(max, c.record.blocked);
            all.push((c, TRam::default(), gate));
        }
        Ok(Self {
            chains: all,
            mac1_keys,
            hints,
            openings: Openings::default(),
            slots: Slots::new(limits.slots),
            mac1_cap: FairCap::new(limits.mac1_rate, limits.queue, true, now)?,
            tag_cap: FairCap::new(limits.tag_rate, limits.queue, false, now)?,
            slow_cap: FairCap::new(limits.slow_rate, limits.queue, false, now)?,
            hs_cap: FairCap::new(limits.handshake_rate, limits.queue, false, now)?,
            conns: BTreeMap::new(),
            reqs: BTreeMap::new(),
            timers: BTreeMap::new(),
            writes: BTreeMap::new(),
            confirms: BTreeMap::new(),
            waiting_confirms: BTreeMap::new(),
            next_id: 1,
            out: Vec::new(),
        })
    }

    /// The record of `chain` as it is now.
    #[must_use]
    pub fn record(&self, chain: usize) -> Option<&ChainRecord> {
        self.chains.get(chain).map(|c| &c.0.record)
    }

    /// The image of the record of `chain` to put on disk now (the contract
    /// of the writer, at the top of this file).
    fn image(&self, chain: usize) -> Option<ChainRecord> {
        let e = self.chains.get(chain)?;
        let pending = self
            .writes
            .values()
            .rev()
            .filter(|w| w.chain == chain)
            .find_map(|w| w.record.as_deref());
        let mut image = match pending {
            Some(r) => restricted(r, &e.0.record, e.2.max()),
            None => restricted(&e.0.record, &e.0.record, e.2.max()),
        };
        if let Some(fp) = self.confirm_in_flight(chain) {
            image.confirmation = fp;
        }
        Some(image)
    }

    /// The fingerprint of the last confirmation of `chain` being written.
    fn confirm_in_flight(&self, chain: usize) -> Option<[u8; 16]> {
        self.confirms
            .values()
            .rev()
            .find(|(c, _)| *c == chain)
            .map(|(_, fp)| *fp)
    }

    /// An advancing write of a handshake of `chain` is pending.
    fn advancing_pending(&self, chain: usize) -> bool {
        self.writes
            .values()
            .any(|w| w.chain == chain && w.record.is_some())
    }

    /// Rule 6 on T: write confirmation := fingerprint, after the pending
    /// advancing write of the chain if there is one.
    fn confirm(&mut self, chain: usize, fingerprint: [u8; 16]) {
        let Some(e) = self.chains.get(chain) else {
            return;
        };
        // Section 11.3: only a session more recent than the one confirmed
        // (or being confirmed, or waiting).
        let mut base = e.0.record.duplicate();
        if let Some(fp) = self.confirm_in_flight(chain) {
            base.confirmation = fp;
        }
        if !matches!(confirmed(&base, &fingerprint), Ok(Some(_))) {
            return;
        }
        if self.advancing_pending(chain) {
            let newer = self.waiting_confirms.get(&chain).is_none_or(|w| {
                base.confirmation = *w;
                matches!(confirmed(&base, &fingerprint), Ok(Some(_)))
            });
            if newer {
                self.waiting_confirms.insert(chain, fingerprint);
            }
            return;
        }
        let write = self.id();
        self.confirms.insert(write, (chain, fingerprint));
        if let Some(record) = self.image(chain) {
            self.out.push(Action::Write {
                write,
                chain,
                record: Box::new(record),
                advancing: true,
            });
        }
    }

    /// The answer to the write of a confirmation.
    fn on_confirm_write(&mut self, write: u64, ok: bool) {
        let Some((chain, fp)) = self.confirms.remove(&write) else {
            return;
        };
        if ok {
            if let Some(e) = self.chains.get_mut(chain) {
                e.0.record.confirmation = fp;
            }
        } else {
            // The confirmation leaves the image.
            self.dirty(chain);
        }
    }

    fn dirty(&mut self, chain: usize) {
        if let Some(record) = self.image(chain) {
            self.out.push(Action::Dirty {
                chain,
                record: Box::new(record),
            });
        }
    }

    fn id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    fn timer(&mut self, conn: ConnId, at: u64, t: Timer) {
        let Some(epoch) = self.conns.get(&conn).map(|c| c.epoch) else {
            return;
        };
        let k = self.id();
        self.timers.insert((at, k), (conn, epoch, t));
    }

    /// Schedule a closure: at `at`, or now if `at` has passed. Cancels every
    /// other output of the connection.
    fn close_at(&mut self, conn: ConnId, at: u64, silent: bool, now: u64) {
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        if c.stage == Stage::Closing {
            return;
        }
        c.stage = Stage::Closing;
        c.epoch = c.epoch.wrapping_add(1);
        c.pending_resp = None;
        self.timer(conn, at.max(now), Timer::Close(silent));
    }

    fn finish_conn(&mut self, conn: ConnId, now: u64, silent: bool) {
        let Some(c) = self.conns.remove(&conn) else {
            return;
        };
        self.openings.leave(conn);
        self.slots.release(c.seq);
        // A holder whose write is pending keeps the chain until the write
        // ends: `on_write` finishes it.
        let writing = self
            .writes
            .values()
            .any(|w| w.conn == conn && w.seq == c.seq);
        if let Some(entry) = self.chains.get_mut(c.chain) {
            let gate = &mut entry.2;
            if c.path == Some(Path::Holder) {
                if !writing {
                    let slow = now.saturating_sub(c.init_at) > SLOW_HANDSHAKE_MS;
                    gate.finished(conn, now, slow);
                }
            } else if c.hello.is_some() && c.init.is_none() {
                gate.ended_before_tag(conn, c.challenged, now);
            }
            gate.six_done(conn);
        }
        self.out.push(Action::Close { conn, silent });
        self.resume_waiting(now);
    }

    /// Connections that waited for a holder go on read-only once no holder
    /// is active on their chain; their answer deadline still runs.
    fn resume_waiting(&mut self, now: u64) {
        let waiting: Vec<(ConnId, usize)> = self
            .conns
            .iter()
            .filter(|(_, c)| c.stage == Stage::WaitHolder)
            .map(|(&id, c)| (id, c.chain))
            .collect();
        for (id, chain) in waiting {
            if self.holder_active(chain) {
                continue;
            }
            if let Some(c) = self.conns.get_mut(&id) {
                c.stage = Stage::Handshake;
                c.path = Some(Path::ReadOnly);
            }
            self.openings.set_evictable(id, false);
            self.push_handshake(id, now);
        }
    }

    fn holder_active(&self, chain: usize) -> bool {
        self.chains.get(chain).is_some_and(|e| e.2.held())
    }

    fn push(&mut self, q: Queue, req: Req, cost: u64, now: u64) {
        let id = self.id();
        self.reqs.insert(id, req);
        let dropped = match q {
            Queue::Mac1(key) => self.mac1_cap.push(0, key, id, cost, now),
            Queue::Tag(chain) => self.tag_cap.push(0, chain, id, cost, now),
            Queue::Slow(key) => self.slow_cap.push(0, key, id, cost, now),
            Queue::Handshake(key) => self.hs_cap.push(0, key, id, cost, now),
        };
        if let Ok(Some(d)) = dropped {
            self.drop_req(d, now);
        }
    }

    fn push_handshake(&mut self, conn: ConnId, now: u64) {
        let Some(peer) = self.conns.get(&conn).map(|c| c.peer) else {
            return;
        };
        self.push(Queue::Handshake(peer), Req::Handshake(conn), 1, now);
    }

    /// A request dropped by its cap: its connection closes at the fixed
    /// instant of its message (section 15.1).
    fn drop_req(&mut self, req: u64, now: u64) {
        let Some(r) = self.reqs.remove(&req) else {
            return;
        };
        let conn = match r {
            Req::Mac1First(c)
            | Req::Mac1Rest(c)
            | Req::Tag(c)
            | Req::Slow(c)
            | Req::InitEntry(c)
            | Req::Handshake(c) => c,
            Req::Account => return,
        };
        let at = self.conns.get(&conn).map_or(now, |c| {
            if c.init.is_some() {
                c.init_at.saturating_add(CLOSE_DELAY_MS)
            } else {
                c.hello_at.saturating_add(CLOSE_DELAY_MS)
            }
        });
        self.close_at(conn, at, true, now);
    }

    /// Handle one event, then everything that is due.
    pub fn handle(&mut self, cx: &mut Ctx<'_>, ev: &Event<'_>) -> Vec<Action> {
        let now = cx.raw;
        match *ev {
            Event::Arrive {
                conn,
                peer,
                local,
                local_port,
                interface_ok,
                at,
            } => {
                self.arrive(conn, peer, local, local_port, interface_ok, at, now);
            }
            Event::Hello { conn, bytes, at } => self.on_hello(conn, bytes, at, now),
            Event::Init { conn, bytes, at } => self.on_init(conn, bytes, at, now),
            Event::Extra { conn, at } => self.on_extra(conn, at, now),
            Event::PeerClosed { conn } => {
                if self.conns.contains_key(&conn) {
                    self.finish_conn(conn, now, true);
                }
            }
            Event::WriteDone {
                write,
                ok,
                started,
                ended,
            } => self.on_write(write, ok, started, ended, now),
            Event::FirstRecord { conn, bye6 } => self.on_first_record(conn, bye6, now),
            Event::Confirmed { chain, fingerprint } => self.confirm(chain, fingerprint),
            Event::Bye6 { chain } => self.block_chain(chain),
        }
        self.poll(cx)
    }

    #[allow(clippy::too_many_arguments, reason = "the fields of one event")]
    fn arrive(
        &mut self,
        conn: ConnId,
        peer: Ip,
        local: Ip,
        local_port: u16,
        interface_ok: bool,
        at: u64,
        now: u64,
    ) {
        if self.conns.contains_key(&conn) {
            // A number of a live connection given again: a bug of the
            // caller; the connection that has it goes on.
            return;
        }
        let seq = self.id();
        self.conns.insert(
            conn,
            Conn {
                seq,
                peer,
                local,
                local_port,
                stage: Stage::WaitHello,
                epoch: 0,
                hello: None,
                hello_at: at,
                mac1: 0,
                candidates: 0,
                chain: usize::MAX,
                n: 0,
                kind: None,
                nonevictable: false,
                challenged: false,
                challenge: [0; 32],
                challenge_at: 0,
                init: None,
                init_at: 0,
                path: None,
                has_slot: true,
                pending_resp: None,
            },
        );
        if let Some(freed) = self.slots.arrive(seq, conn) {
            let keeps = self.conns.get(&freed).is_some_and(|c| {
                c.path == Some(Path::Holder) || c.path == Some(Path::ReadOnly) || c.nonevictable
            });
            if keeps {
                if let Some(c) = self.conns.get_mut(&freed) {
                    c.has_slot = false;
                }
            } else {
                self.finish_conn(freed, now, true);
            }
        }
        if !interface_ok || !accept(peer, local) {
            self.close_at(conn, at.saturating_add(CLOSE_DELAY_MS), true, now);
            return;
        }
        match self.openings.enter(conn, peer, seq, false, true) {
            Entered::Yes => {}
            Entered::Evicted(v) => self.finish_conn(v, now, true),
            Entered::Full => {
                self.close_at(conn, at.saturating_add(CLOSE_DELAY_MS), true, now);
                return;
            }
        }
        self.timer(
            conn,
            at.saturating_add(HELLO_DEADLINE_MS),
            Timer::HelloDeadline,
        );
    }

    fn on_hello(&mut self, conn: ConnId, bytes: &[u8; HELLO_LEN], at: u64, now: u64) {
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        if c.stage != Stage::WaitHello {
            self.on_extra(conn, at, now);
            return;
        }
        c.hello_at = at;
        c.epoch = c.epoch.wrapping_add(1); // the Hello deadline no longer applies
        let Ok(h) = Hello::parse(bytes) else {
            self.close_at(conn, at.saturating_add(CLOSE_DELAY_MS), true, now);
            return;
        };
        c.hello = Some(h);
        c.stage = Stage::CheckHello;
        let peer = c.peer;
        self.openings.leave(conn);
        self.push(Queue::Mac1(peer), Req::Mac1First(conn), 1, now);
    }

    fn on_init(&mut self, conn: ConnId, bytes: &[u8; INIT_LEN], at: u64, now: u64) {
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        if c.stage != Stage::Challenged {
            self.on_extra(conn, at, now);
            return;
        }
        c.epoch = c.epoch.wrapping_add(1); // the Init deadline no longer applies
        c.init_at = at;
        let Ok(init) = Init::parse(bytes) else {
            self.close_at(conn, at.saturating_add(CLOSE_DELAY_MS), true, now);
            return;
        };
        c.init = Some(Box::new(init));
        c.stage = Stage::CheckInit;
        let (peer, chain, new) = (c.peer, c.chain, c.kind == Some(Kind::New));
        if new {
            self.push(Queue::Tag(chain), Req::InitEntry(conn), 2, now);
        } else {
            self.push(Queue::Slow(peer), Req::InitEntry(conn), 2, now);
        }
    }

    fn on_extra(&mut self, conn: ConnId, at: u64, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        // Close at the instant a failure of the message before the
        // byte would close it; no Challenge, Resp or Refuse.
        let base = if c.init.is_some() {
            c.init_at
        } else if c.hello.is_some() {
            c.hello_at
        } else {
            at
        };
        self.close_at(conn, base.saturating_add(CLOSE_DELAY_MS), true, now);
    }

    fn on_first_record(&mut self, conn: ConnId, bye6: bool, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.stage != Stage::SixWait {
            return;
        }
        let chain = c.chain;
        if bye6 {
            self.block_chain(chain);
        }
        self.finish_conn(conn, now, false);
    }

    fn block_chain(&mut self, chain: usize) {
        if let Some(e) = self.chains.get_mut(chain) {
            block(&mut e.0.record);
            e.2.block();
            self.hints.clear(chain);
            self.dirty(chain);
            self.out.push(Action::Alarm { chain });
        }
    }

    /// Serve the caps and fire the timers that are due; returns the due
    /// actions and the next instant to call again.
    pub fn poll(&mut self, cx: &mut Ctx<'_>) -> Vec<Action> {
        let now = cx.raw;
        let mut wake: Option<u64>;
        loop {
            let mut progressed = false;
            wake = None;
            while let Some((&(at, k), _)) = self.timers.first_key_value() {
                if at > now {
                    break;
                }
                if let Some((conn, epoch, t)) = self.timers.remove(&(at, k)) {
                    self.fire(cx, conn, epoch, t, now);
                    progressed = true;
                }
            }
            for cap in 0..4u8 {
                loop {
                    let next = match cap {
                        0 => self.mac1_cap.next(now),
                        1 => self.tag_cap.next(now),
                        2 => self.slow_cap.next(now),
                        _ => self.hs_cap.next(now),
                    };
                    match next {
                        Next::Serve(r) => {
                            if let Some(req) = self.reqs.remove(&r) {
                                self.serve(cx, req, now);
                            }
                            progressed = true;
                        }
                        Next::Expired(r) => {
                            self.drop_req(r, now);
                            progressed = true;
                        }
                        Next::Wait(at) => {
                            if let Some(at) = at {
                                wake = Some(wake.map_or(at, |w: u64| w.min(at)));
                            }
                            break;
                        }
                    }
                }
            }
            if !progressed {
                break;
            }
        }
        let mut out = core::mem::take(&mut self.out);
        let timer = self.timers.first_key_value().map(|(&(at, _), _)| at);
        let next = match (timer, wake) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(at) = next {
            out.push(Action::Wake { at });
        }
        out
    }

    fn fire(&mut self, cx: &mut Ctx<'_>, conn: ConnId, epoch: u64, t: Timer, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if let Timer::NonEvictEnd = t {
            // The 500 ms end whatever happened since, unless the connection
            // took the chain or is read-only (then it stays).
            if c.path.is_none() {
                self.openings.set_evictable(conn, true);
            }
            return;
        }
        if c.epoch != epoch {
            return;
        }
        match t {
            Timer::Close(silent) => self.finish_conn(conn, now, silent),
            Timer::HelloDeadline => {
                if c.stage == Stage::WaitHello {
                    self.finish_conn(conn, now, true);
                }
            }
            Timer::InitDeadline => {
                if c.stage == Stage::Challenged {
                    self.finish_conn(conn, now, true);
                }
            }
            Timer::AnswerDeadline => {
                if matches!(c.stage, Stage::WaitHolder | Stage::CheckInit)
                    || (c.stage == Stage::Handshake && c.path != Some(Path::Holder))
                {
                    self.finish_conn(conn, now, true);
                }
            }
            Timer::SixDeadline => {
                if c.stage == Stage::SixWait {
                    self.finish_conn(conn, now, false);
                }
            }
            Timer::NonEvictEnd => {}
            Timer::SendChallenge => self.send_challenge(cx, conn, now),
        }
    }

    fn send_challenge(&mut self, cx: &mut Ctx<'_>, conn: ConnId, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.stage != Stage::ChallengeDue {
            return;
        }
        let (peer, seq, nonev, hello_at) = (c.peer, c.seq, c.nonevictable, c.hello_at);
        match self.openings.enter(conn, peer, seq, true, !nonev) {
            Entered::Yes => {}
            Entered::Evicted(v) => self.finish_conn(v, now, true),
            Entered::Full => {
                self.close_at(conn, hello_at.saturating_add(CLOSE_DELAY_MS), true, now);
                return;
            }
        }
        let mut challenge = [0u8; 32];
        if cx.rng.fill(&mut challenge).is_err() {
            self.close_at(conn, hello_at.saturating_add(CLOSE_DELAY_MS), true, now);
            return;
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.challenge = challenge;
            c.challenged = true;
            c.challenge_at = now;
            c.stage = Stage::Challenged;
        }
        self.out.push(Action::Challenge {
            conn,
            bytes: Challenge { challenge }.to_bytes(),
        });
        self.timer(
            conn,
            now.saturating_add(INIT_DEADLINE_MS),
            Timer::InitDeadline,
        );
        if nonev {
            self.timer(conn, now.saturating_add(NONEVICT_MS), Timer::NonEvictEnd);
        }
    }

    fn serve(&mut self, cx: &mut Ctx<'_>, req: Req, now: u64) {
        match req {
            Req::Account => {}
            Req::Mac1First(conn) => self.mac1(conn, true, now),
            Req::Mac1Rest(conn) => self.mac1(conn, false, now),
            Req::Tag(conn) => self.tag(conn, now),
            Req::Slow(conn) => self.slow(cx, conn, now),
            Req::InitEntry(conn) => self.init_entry(conn, now),
            Req::Handshake(conn) => self.handshake(cx, conn, now),
        }
    }

    fn fail_hello(&mut self, conn: ConnId, now: u64) {
        let at = self
            .conns
            .get(&conn)
            .map_or(now, |c| c.hello_at.saturating_add(CLOSE_DELAY_MS));
        self.close_at(conn, at, true, now);
    }

    fn mac1(&mut self, conn: ConnId, first: bool, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.stage != Stage::CheckHello {
            return;
        }
        let Some(h) = c.hello.as_ref() else {
            self.fail_hello(conn, now);
            return;
        };
        let range = if first {
            0..1.min(self.mac1_keys.len())
        } else {
            1..self.mac1_keys.len()
        };
        let mut found = None;
        for i in range {
            if let Some((k, mask)) = self.mac1_keys.get(i)
                && hello_mac1_ok(k, h).unwrap_or(false)
            {
                found = Some((i, *mask));
                break;
            }
        }
        match found {
            Some((i, mask)) => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.mac1 = i;
                    c.candidates = mask;
                }
                self.after_mac1(conn, now);
            }
            None if first && self.mac1_keys.len() > 1 => {
                let peer = c.peer;
                let rest = u64::try_from(self.mac1_keys.len() - 1).unwrap_or(u64::MAX);
                self.push(Queue::Mac1(peer), Req::Mac1Rest(conn), rest, now);
            }
            None => self.fail_hello(conn, now),
        }
    }

    fn candidate(&self, conn: &Conn, chain: usize) -> bool {
        self.chains
            .get(chain)
            .is_some_and(|e| conn.candidates & bit(e.0.pair) != 0)
    }

    fn after_mac1(&mut self, conn: ConnId, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        let Some(h) = c.hello.as_ref() else {
            self.fail_hello(conn, now);
            return;
        };
        let peer = c.peer;
        match self.hints.lookup(&h.hint) {
            Some(f) if self.candidate(c, f.chain) => {
                let forward = self.chains.get(f.chain).is_some_and(|e| f.n > e.2.max());
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.chain = f.chain;
                    c.n = f.n;
                }
                if forward {
                    self.push(Queue::Tag(f.chain), Req::Tag(conn), 1, now);
                } else {
                    self.push(Queue::Slow(peer), Req::Tag(conn), 1, now);
                }
            }
            _ => {
                let count = self
                    .chains
                    .iter()
                    .filter(|e| c.candidates & bit(e.0.pair) != 0)
                    .count();
                let cost = u64::try_from(count.min(SLOW_SEARCH_MAX))
                    .unwrap_or(1)
                    .saturating_add(1);
                self.push(Queue::Slow(peer), Req::Slow(conn), cost, now);
            }
        }
    }

    fn tag(&mut self, conn: ConnId, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        let (Some(h), Some(e)) = (c.hello.as_ref(), self.chains.get(c.chain)) else {
            self.fail_hello(conn, now);
            return;
        };
        if hello_tag_ok(&e.0.keys, &e.0.statics, h).unwrap_or(false) {
            let n = c.n;
            self.gate_hello(conn, n, now);
        } else {
            self.fail_hello(conn, now);
        }
    }

    fn slow(&mut self, cx: &mut Ctx<'_>, conn: ConnId, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        let Some(h) = c.hello.as_ref() else {
            self.fail_hello(conn, now);
            return;
        };
        let cands: Vec<usize> = (0..self.chains.len())
            .filter(|&i| self.candidate(c, i))
            .take(SLOW_SEARCH_MAX)
            .collect();
        let len = u64::try_from(cands.len()).unwrap_or(0);
        let start = if len == 0 {
            0
        } else {
            below(cx.rng, len).unwrap_or(0)
        };
        let mut hit = None;
        for k in 0..len {
            let idx = usize::try_from(start.wrapping_add(k) % len).unwrap_or(0);
            let Some(&chain) = cands.get(idx) else {
                continue;
            };
            let Some(e) = self.chains.get(chain) else {
                continue;
            };
            if hello_tag_ok(&e.0.keys, &e.0.statics, h).unwrap_or(false) {
                hit = Some((
                    chain,
                    hello_counter(&e.0.keys, &e.0.statics, h).ok().flatten(),
                ));
                break;
            }
        }
        match hit {
            Some((chain, Some(n))) => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.chain = chain;
                    c.n = n;
                }
                self.gate_hello(conn, n, now);
            }
            _ => self.fail_hello(conn, now),
        }
    }

    fn gate_hello(&mut self, conn: ConnId, n: u64, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        let (chain, peer, hello_at) = (c.chain, c.peer, c.hello_at);
        let Some(e) = self.chains.get_mut(chain) else {
            self.fail_hello(conn, now);
            return;
        };
        let (verdict, effect) = e.2.hello(conn, peer, n, now);
        if effect.burned {
            e.0.record.hello_counter = e.2.max();
            let (keys, statics) = (&e.0.keys, &e.0.statics);
            let computed = self
                .hints
                .set_max(chain, e.2.max(), |m| hint(keys, statics, m))
                .unwrap_or(0);
            self.dirty(chain);
            if computed > 0 {
                self.push(Queue::Tag(chain), Req::Account, u64::from(computed), now);
            }
        }
        if effect.alarm {
            self.block_chain(chain);
        }
        match verdict {
            HelloVerdict::Close => {
                self.close_at(conn, hello_at.saturating_add(CLOSE_DELAY_MS), true, now);
            }
            HelloVerdict::Challenge { nonevictable } => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.kind = Some(effect.kind);
                    c.nonevictable = nonevictable;
                    c.stage = Stage::ChallengeDue;
                }
                self.timer(
                    conn,
                    (hello_at.saturating_add(CHALLENGE_DELAY_MS)).max(now),
                    Timer::SendChallenge,
                );
            }
        }
    }

    fn prologue_of(c: &Conn) -> Option<[u8; PROLOGUE_LEN]> {
        c.hello
            .as_ref()
            .map(|h| prologue(&h.nonce_r(), &c.challenge))
    }

    fn init_entry(&mut self, conn: ConnId, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.stage != Stage::CheckInit {
            return;
        }
        let init_at = c.init_at;
        let (Some(init), Some(prol), Some(e), Some((k, _))) = (
            c.init.as_ref(),
            Self::prologue_of(c),
            self.chains.get(c.chain),
            self.mac1_keys.get(c.mac1),
        ) else {
            self.close_at(conn, init_at.saturating_add(CLOSE_DELAY_MS), true, now);
            return;
        };
        if !init_entry_ok(k, &e.0.keys, &e.0.statics, &prol, init).unwrap_or(false) {
            self.close_at(conn, init_at.saturating_add(CLOSE_DELAY_MS), true, now);
            return;
        }
        let (chain, peer) = (c.chain, c.peer);
        let Some(e) = self.chains.get_mut(chain) else {
            self.close_at(conn, init_at.saturating_add(CLOSE_DELAY_MS), true, now);
            return;
        };
        let verdict = e.2.init_tag(conn, peer, now);
        let path = match verdict {
            InitVerdict::Take => Path::Holder,
            InitVerdict::ReadOnly => Path::ReadOnly,
            InitVerdict::Blocked => Path::Blocked,
            InitVerdict::WaitHolder => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.stage = Stage::WaitHolder;
                }
                self.timer(
                    conn,
                    init_at.saturating_add(ANSWER_DEADLINE_MS),
                    Timer::AnswerDeadline,
                );
                return;
            }
            InitVerdict::Close => {
                self.close_at(conn, init_at.saturating_add(CLOSE_DELAY_MS), true, now);
                return;
            }
        };
        if let Some(c) = self.conns.get_mut(&conn) {
            c.path = Some(path);
            c.stage = Stage::Handshake;
        }
        self.openings.set_evictable(conn, false);
        // Other connections of the chain waiting for their Init are evictable again.
        let others: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(id, x)| **id != conn && x.chain == chain && x.stage == Stage::Challenged)
            .map(|(&id, _)| id)
            .collect();
        for o in others {
            self.openings.set_evictable(o, true);
        }
        self.timer(
            conn,
            init_at.saturating_add(ANSWER_DEADLINE_MS),
            Timer::AnswerDeadline,
        );
        self.push_handshake(conn, now);
    }

    fn handshake(&mut self, cx: &mut Ctx<'_>, conn: ConnId, now: u64) {
        let Some(c) = self.conns.get(&conn) else {
            return;
        };
        if c.stage != Stage::Handshake {
            return;
        }
        if now >= c.init_at.saturating_add(ANSWER_DEADLINE_MS) && c.path != Some(Path::Holder) {
            self.finish_conn(conn, now, true);
            return;
        }
        let (Some(init), Some(prol), Some(path)) = (c.init.as_ref(), Self::prologue_of(c), c.path)
        else {
            self.finish_conn(conn, now, true);
            return;
        };
        let chain = c.chain;
        let Some(e) = self.chains.get(chain) else {
            self.finish_conn(conn, now, true);
            return;
        };
        let read = Responder::read(
            cx.dev,
            e.0.pair,
            &e.0.statics,
            &prol,
            init,
            &e.0.record.cur,
            cand(&e.0.record),
        );
        let init_bytes = init.to_bytes();
        match read {
            Err(_) => self.finish_conn(conn, now, true),
            Ok(InitRead::NoPsk) => self.no_psk(conn, chain, path, &prol, &init_bytes, cx.boot, now),
            Ok(InitRead::Matched(resp)) => {
                self.matched(cx, conn, chain, path, &prol, &init_bytes, resp, now);
            }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "one step of the specification")]
    fn no_psk(
        &mut self,
        conn: ConnId,
        chain: usize,
        path: Path,
        prol: &[u8; PROLOGUE_LEN],
        init: &[u8; INIT_LEN],
        boot: u64,
        now: u64,
    ) {
        let Some(e) = self.chains.get_mut(chain) else {
            self.finish_conn(conn, now, true);
            return;
        };
        let refuse = build_refuse(&e.0.keys, &e.0.statics, prol, init).map(|r| r.to_bytes());
        let Ok(refuse) = refuse else {
            self.finish_conn(conn, now, true);
            return;
        };
        match path {
            Path::Blocked => self.finish_conn(conn, now, true),
            Path::ReadOnly => {
                if t_read_only_refuse(&mut e.0.record, &mut e.1, boot) {
                    e.2.block();
                    self.block_chain(chain);
                }
                self.out.push(Action::Refuse {
                    conn,
                    bytes: refuse,
                });
                self.finish_conn(conn, now, false);
            }
            Path::Holder => {
                if t_refuse(&mut e.0.record, &mut e.1, boot) {
                    self.block_chain(chain);
                }
                let (Some((seq, init_at)), Some(record)) = (
                    self.conns.get(&conn).map(|c| (c.seq, c.init_at)),
                    self.image(chain),
                ) else {
                    self.finish_conn(conn, now, true);
                    return;
                };
                let write = self.id();
                self.writes.insert(
                    write,
                    PendingWrite {
                        conn,
                        seq,
                        chain,
                        init_at,
                        record: None,
                    },
                );
                self.out.push(Action::Write {
                    write,
                    chain,
                    record: Box::new(record),
                    advancing: false,
                });
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.stage = Stage::WaitWrite;
                    c.pending_resp = Some(Pending {
                        write,
                        resp: None,
                        refuse: Some(refuse),
                    });
                }
            }
        }
    }

    /// Step 8, the payload of the Resp: outcome 5 for a blocked chain or an
    /// announcement not accepted (the alarm, unless already blocked), 6 for
    /// a read-only handshake, otherwise the decision of the application with
    /// the confirmation, the maximum and the address of the connection.
    fn decide(
        &self,
        cx: &mut Ctx<'_>,
        conn: ConnId,
        chain: usize,
        path: Path,
        resp: &Responder,
    ) -> Option<(RespPayload, bool)> {
        let e = self.chains.get(chain)?;
        let ann = resp.payload.confirmation;
        let m = e.2.max();
        let accepted = accepts(&e.0.record, &ann);
        if path == Path::Blocked || !accepted {
            let suspect = RespPayload {
                outcome: Outcome::Suspect,
                session: None,
                confirmation: [0; 16],
                t_max: 0,
            };
            return Some((suspect, !accepted && path != Path::Blocked));
        }
        if path == Path::ReadOnly {
            let six = RespPayload {
                outcome: Outcome::ChainBusy,
                session: None,
                confirmation: e.0.record.confirmation,
                t_max: m,
            };
            return RespPayload::parse(&six.to_bytes())
                .is_ok()
                .then_some((six, false));
        }
        if m > T_MAX_LIMIT {
            // R would refuse the maximum (section 8.7).
            return None;
        }
        let mut p = cx.admission.decide(chain, e.0.guest, &resp.payload);
        if !matches!(
            p.outcome,
            Outcome::Accepted
                | Outcome::Busy
                | Outcome::NotAllowed
                | Outcome::NothingInCommon
                | Outcome::Waiting
        ) {
            p = RespPayload {
                outcome: Outcome::NotAllowed,
                session: None,
                confirmation: [0; 16],
                t_max: 0,
            };
        }
        p.confirmation = e.0.record.confirmation;
        p.t_max = m;
        if let Some(s) = p.session.as_mut() {
            let c = self.conns.get(&conn)?;
            s.local_addr = c.local.to_resp();
            s.local_port = c.local_port;
        }
        if RespPayload::parse(&p.to_bytes()).is_err() {
            // A decision that R could not read (a session with an outcome
            // other than 0 and 4, none with them, fields out of range):
            // "not allowed", which R reads.
            p = RespPayload {
                outcome: Outcome::NotAllowed,
                session: None,
                confirmation: e.0.record.confirmation,
                t_max: m,
            };
        }
        Some((p, false))
    }

    #[allow(clippy::too_many_arguments, reason = "one step of the specification")]
    fn matched(
        &mut self,
        cx: &mut Ctx<'_>,
        conn: ConnId,
        chain: usize,
        path: Path,
        prol: &[u8; PROLOGUE_LEN],
        init: &[u8; INIT_LEN],
        resp: Responder,
        now: u64,
    ) {
        let ann = resp.payload.confirmation;
        let Some((outcome_payload, alarm)) = self.decide(cx, conn, chain, path, &resp) else {
            self.finish_conn(conn, now, true);
            return;
        };
        let outcome_payload_max = self.chains.get(chain).map_or(0, |e| e.2.max());
        if alarm {
            self.block_chain(chain);
        }
        let Some(e) = self.chains.get(chain) else {
            self.finish_conn(conn, now, true);
            return;
        };
        let psk = *crate::chain::psk_of(&e.0.record, resp.psk);
        let outcome = outcome_payload.outcome;
        let done = resp.respond(
            &e.0.keys,
            &e.0.statics,
            prol,
            init,
            &outcome_payload,
            cx.rng,
        );
        let Ok((r, keys)) = done else {
            self.finish_conn(conn, now, true);
            return;
        };
        let bytes = Box::new(r.to_bytes());
        match outcome {
            Outcome::Suspect => {
                self.out.push(Action::Resp {
                    conn,
                    bytes,
                    outcome,
                });
                self.finish_conn(conn, now, false);
            }
            Outcome::ChainBusy => {
                self.out.push(Action::Resp {
                    conn,
                    bytes,
                    outcome,
                });
                self.six(cx, conn, chain, now);
            }
            _ => {
                let rec = advanced(&e.0.record, &psk, keys.psk_next(), keys.fingerprint(), &ann);
                let Ok(mut rec) = rec else {
                    self.finish_conn(conn, now, true);
                    return;
                };
                rec.hello_counter = outcome_payload_max;
                // A confirmation being written enters this record too.
                if let Some(fp) = self.confirm_in_flight(chain) {
                    rec.confirmation = fp;
                }
                // The image: the new record with the restricting changes
                // (no other advancing write of the chain is pending).
                let record = restricted(&rec, &e.0.record, e.2.max());
                let Some((seq, init_at)) = self.conns.get(&conn).map(|c| (c.seq, c.init_at)) else {
                    return;
                };
                let write = self.id();
                self.writes.insert(
                    write,
                    PendingWrite {
                        conn,
                        seq,
                        chain,
                        init_at,
                        record: Some(Box::new(rec)),
                    },
                );
                self.out.push(Action::Write {
                    write,
                    chain,
                    record: Box::new(record),
                    advancing: true,
                });
                let session =
                    matches!(outcome, Outcome::Accepted | Outcome::Waiting).then(|| Box::new(keys));
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.stage = Stage::WaitWrite;
                    c.pending_resp = Some(Pending {
                        write,
                        resp: Some((bytes, outcome, session)),
                        refuse: None,
                    });
                }
            }
        }
    }

    /// After the Resp with outcome 6: the read-only handshake counts for
    /// the alarm of T unless the last holder was slow; the connection waits
    /// 2 s for the first record of R (BYE 6), at most three of them.
    fn six(&mut self, cx: &mut Ctx<'_>, conn: ConnId, chain: usize, now: u64) {
        let Some(e) = self.chains.get_mut(chain) else {
            return;
        };
        let slow = e.2.holder_was_slow();
        if t_read_only_six(&mut e.0.record, &mut e.1, cx.boot, slow) {
            self.block_chain(chain);
        }
        let Some(e) = self.chains.get_mut(chain) else {
            return;
        };
        if let Some(old) = e.2.six_wait(conn) {
            self.block_chain(chain);
            self.finish_conn(old, now, true);
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.stage = Stage::SixWait;
            c.epoch = c.epoch.wrapping_add(1);
        }
        self.openings.leave(conn);
        self.timer(conn, now.saturating_add(SIX_WAIT_MS), Timer::SixDeadline);
    }

    fn on_write(&mut self, write: u64, ok: bool, started: u64, ended: u64, now: u64) {
        if self.confirms.contains_key(&write) {
            self.on_confirm_write(write, ok);
            return;
        }
        let Some(w) = self.writes.remove(&write) else {
            return;
        };
        let mut failed_advancing = false;
        if let Some(e) = self.chains.get_mut(w.chain) {
            // A write that succeeded is the state, whatever became of the
            // connection that asked for it (section 6.6); a restricting
            // change made meanwhile holds.
            if let Some(rec) = w.record.as_deref() {
                if ok {
                    e.0.record = restricted(rec, &e.0.record, e.2.max());
                } else {
                    failed_advancing = true;
                }
            }
            // The hold of the chain ends with the write; the verdict on a
            // slow holder is taken here (section 16.3).
            let slow = ended.saturating_sub(w.init_at) > SLOW_HANDSHAKE_MS
                || ended.saturating_sub(started) > SLOW_WRITE_MS;
            e.2.finished(w.conn, now, slow);
        }
        if failed_advancing {
            // The record of the failed write leaves the image.
            self.dirty(w.chain);
        }
        // A confirmation that waited for this write.
        if !self.advancing_pending(w.chain)
            && let Some(fp) = self.waiting_confirms.remove(&w.chain)
        {
            self.confirm(w.chain, fp);
        }
        let same = self.conns.get(&w.conn).is_some_and(|c| c.seq == w.seq);
        if same {
            self.after_write(w.conn, w.chain, write, ok, now);
        }
        self.resume_waiting(now);
    }

    /// The connection that asked for `write`, once it ended: its Refuse or
    /// its Resp leave after a write that succeeded, otherwise it closes
    /// without an answer.
    fn after_write(&mut self, conn: ConnId, chain: usize, write: u64, ok: bool, now: u64) {
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        if c.path == Some(Path::Holder) {
            c.path = None;
        }
        let waiting = c.stage == Stage::WaitWrite
            && c.pending_resp.as_ref().is_some_and(|p| p.write == write);
        let Some(p) = (if waiting { c.pending_resp.take() } else { None }) else {
            return;
        };
        if !ok {
            self.finish_conn(conn, now, true);
            return;
        }
        if let Some(refuse) = p.refuse {
            self.out.push(Action::Refuse {
                conn,
                bytes: refuse,
            });
            self.finish_conn(conn, now, false);
            return;
        }
        if let Some((bytes, outcome, session)) = p.resp {
            self.out.push(Action::Resp {
                conn,
                bytes,
                outcome,
            });
            match session {
                Some(keys) => {
                    self.out.push(Action::Session { conn, chain, keys });
                    if let Some(c) = self.conns.remove(&conn) {
                        self.openings.leave(conn);
                        self.slots.release(c.seq);
                    }
                }
                None => self.finish_conn(conn, now, false),
            }
        }
    }
}
