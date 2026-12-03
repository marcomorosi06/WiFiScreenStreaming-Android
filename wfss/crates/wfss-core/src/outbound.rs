// The machine of R on one chain (section 17 of the specification),
// sans-IO: the attempts started by a gesture and those R makes by itself,
// one at a time; the address of T (section 17.5: the search of
// WFAS v3, the remembered address after 300 ms, at most 8 Hellos to it);
// the Hello counter in blocks (section 13.1); the
// deadlines (5 s for the Challenge, 30 s for the answer); the checks of the
// Resp and of the Refuse; the outcomes and the chain rules of R (rules 1 to
// 6 of section 11, and the unseen attempt of section 17.3); the waits
// between attempts (section 17.4).
//
// The machine owns the chain record of R. Its writes go to the writer of
// the caller with the contract of crate::ingress: each `Action::Write`
// carries the whole image of the record, and the machine has at most one
// write in flight, so an image is always the state with every change made
// before it. A change that advances (rule 2, rule 6) is kept as a change and
// applied to the state when its write succeeds; a change that restricts
// (the counter limit, errors, blocked) is made in the state at once and
// written with the next write. A failed write drops its advancing changes
// and keeps the restricting ones for the next write; if it carried
// advancing changes, or a restricting change was made while it ran, the
// machine gives the writer its state once more (crate::writer drops the
// image of a failed advancing write, section 6.6).
//
// Nothing goes out on the chain before what it depends on is written: the
// Hello after its counter limit and after errors + 1 of a Refuse (rule 4,
// section 11.3); the first record after the write of rule 3.
//
// A connection that does not establish within 5 s of `Action::Connect`
// ends the attempt (an implementation choice, so that a silent remembered
// address does not hold the attempt for the minutes of a TCP timeout; it
// does not count among the 8 Hellos, which count established connections).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The machine of R on one chain.

use alloc::boxed::Box;
use alloc::vec::Vec;

use wfas3_sys::Device;
use wfss_wire::chain::ChainRecord;
use wfss_wire::hs::{
    CHALLENGE_LEN, Challenge, Hello, InitPayload, MARKER, Outcome, REFUSE_LEN, RESP_LEN, Refuse,
    Resp, RespPayload, T_REFUSE, T_RESP, prologue,
};

use crate::Error;
use crate::addr::{Ip, same_as_seen};
use crate::chain::{
    RRam, accepts, advanced, block, confirmed, psk_choice, psk_of, r_outcome_six, r_refuse,
    r_success, r_unseen,
};
use crate::consts::{
    PORT, R_ANSWER_DEADLINE_MS, R_CHALLENGE_DEADLINE_MS, R_OLD_ADDRESS_HELLOS, R_PROBE_MS,
    R_RETRY_MS, R_UNSEEN_WAIT_MS, R_WAIT_BASE_MS, R_WAIT_MAX_MS, R_WAIT_RANDOM_MS,
};
use crate::counter::{RCounter, Take};
use crate::handshake::{InitInput, Initiator, PskUsed};
use crate::keys::{Mac1Key, PairInfo, PairKeys, SessionKeys, Statics};
use crate::messages::{build_hello, refuse_ok, resp_fits};
use crate::rng::{Rng, below};
use crate::secret::Secret;

/// The number of an attempt; the caller ties its connection to it.
pub type AttemptId = u64;

/// At most this many bytes after the Resp are kept for the session while R
/// writes (T may send its first records meanwhile).
const LEFTOVER_MAX: usize = 65_536;

/// What the machine needs from the caller at each call.
pub struct Ctx<'a> {
    /// The device (WFAS v3), for the static DHs and the keys.
    pub dev: &'a Device,
    /// The random source.
    pub rng: &'a mut dyn Rng,
    /// Now, raw clock (`CLOCK_MONOTONIC_RAW`), ms.
    pub raw: u64,
    /// Now, boot clock (`CLOCK_BOOTTIME`), ms: the 120 s of a gesture.
    pub boot: u64,
}

/// An input of the machine.
pub enum Event<'a> {
    /// A gesture of the person on R, with R unlocked, asking for a session
    /// with these terms (the confirmation is written by the machine).
    Gesture {
        /// The payload of the Init.
        request: InitPayload,
    },
    /// The person stopped, the application left the foreground, or R
    /// locked: no attempt by itself any more.
    Stop,
    /// The network of R changed (its interface, its address or its
    /// gateway): the remembered address of T is forgotten.
    NetworkChanged,
    /// A verified answer of the search of WFAS v3 for this attempt. Only
    /// the first of an attempt counts.
    Found {
        /// The attempt.
        attempt: AttemptId,
        /// The address it gives.
        addr: Ip,
    },
    /// The search of WFAS v3 ended without an answer.
    NotFound {
        /// The attempt.
        attempt: AttemptId,
    },
    /// The connection of `Action::Connect` established.
    Connected {
        /// The attempt.
        attempt: AttemptId,
    },
    /// The connection did not establish.
    ConnectFailed {
        /// The attempt.
        attempt: AttemptId,
    },
    /// Bytes from T on the connection, as they arrive.
    Bytes {
        /// The attempt.
        attempt: AttemptId,
        /// The bytes.
        data: &'a [u8],
    },
    /// The connection closed or was reset.
    Closed {
        /// The attempt.
        attempt: AttemptId,
    },
    /// A write of `Action::Write` ended.
    WriteDone {
        /// The number of the write.
        write: u64,
        /// It succeeded.
        ok: bool,
    },
    /// Rule 6: in the session of this chain R verified the first valid
    /// record of T, which does not carry BYE 6.
    Confirmed {
        /// The fingerprint of that session.
        fingerprint: [u8; 16],
    },
}

/// Why no more attempts are made until a new gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// A session (outcome 0 or 4) went to the caller.
    Session,
    /// T answered 1, 2 or 3: shown to the person.
    Answered(Outcome),
    /// The alarm (outcome 5, an announcement of T not accepted, the second
    /// counted outcome 6, the second Refuse).
    Alarm,
    /// The chain is blocked, or the pair suspect: nothing is opened.
    Blocked,
    /// A maximum of T above 2^62 or the end of the counters: pair again.
    Unusable,
    /// A Refuse after which rule 4 does not try again.
    Refused,
    /// A write of the chain failed.
    WriteFailed,
    /// The 120 s of the gesture are over.
    TimeUp,
    /// The person stopped.
    Stopped,
    /// The terms of the gesture do not make a valid Init payload.
    BadRequest,
}

/// An output of the machine.
pub enum Action {
    /// Write this image of the chain record of R (rule 3); answer with
    /// `Event::WriteDone`.
    Write {
        /// The number of the write.
        write: u64,
        /// The whole image of the record.
        record: Box<ChainRecord>,
        /// It carries a change that advances (rule 2 or rule 6).
        advancing: bool,
    },
    /// Start the search of WFAS v3 for the pair.
    Search {
        /// The attempt.
        attempt: AttemptId,
    },
    /// Open a TCP connection.
    Connect {
        /// The attempt.
        attempt: AttemptId,
        /// The address of T.
        addr: Ip,
        /// The port, 14114.
        port: u16,
    },
    /// Send these bytes on the connection, in one write.
    Send {
        /// The attempt.
        attempt: AttemptId,
        /// The Hello or the Init.
        bytes: Vec<u8>,
    },
    /// Close the connection.
    Close {
        /// The attempt.
        attempt: AttemptId,
    },
    /// A session: its chain write succeeded; the caller sends the first
    /// record (part 3).
    Session {
        /// The attempt, whose connection now belongs to the session.
        attempt: AttemptId,
        /// The session keys.
        keys: Box<SessionKeys>,
        /// The payload of the Resp.
        payload: Box<RespPayload>,
        /// Bytes of T that came after the Resp.
        leftover: Vec<u8>,
    },
    /// Send a first record that carries BYE 6 with these keys, then close.
    Bye6 {
        /// The attempt.
        attempt: AttemptId,
        /// The session keys of the handshake.
        keys: Box<SessionKeys>,
    },
    /// The alarm: show it; the caller marks the pair suspect in WFAS v3
    /// (`wfas3_ext_suspect`, section 11.5).
    Alarm,
    /// The chain is unusable on R (or the end of the counters): the
    /// application asks to pair again.
    Unusable,
    /// R tries again by itself from this raw instant: show it.
    Retrying {
        /// Raw instant of the next attempt at the earliest.
        at: u64,
    },
    /// No more attempts until a new gesture.
    Ended {
        /// Why.
        why: End,
    },
    /// T was reached through another device; the session goes on.
    ThroughAnother,
    /// Call `poll` at this raw instant.
    Wake {
        /// Raw instant, ms.
        at: u64,
    },
}

/// A change that advances, applied to the state when its write succeeds.
enum Change {
    /// Rule 2 (and 5: the anchor), with the counter limit after the Resp.
    Advance {
        psk: Secret<32>,
        next: Secret<32>,
        fingerprint: [u8; 16],
        announcement: [u8; 16],
        limit: Option<u64>,
    },
    /// Rule 6.
    Confirm { fingerprint: [u8; 16] },
}

fn apply(rec: &ChainRecord, c: &Change) -> Option<ChainRecord> {
    match c {
        Change::Advance {
            psk,
            next,
            fingerprint,
            announcement,
            limit,
        } => {
            let mut r =
                advanced(rec, psk.expose(), next.expose(), fingerprint, announcement).ok()?;
            if let Some(l) = *limit {
                r.hello_counter = r.hello_counter.max(l);
            }
            Some(r)
        }
        Change::Confirm { fingerprint } => confirmed(rec, fingerprint).ok().flatten(),
    }
}

/// The stage of an attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Waiting for the write of the counter limit.
    Limit,
    /// The search runs; no connection yet.
    Search,
    /// `Action::Connect` given.
    Connect,
    /// The Hello sent.
    Challenge,
    /// The Init sent.
    Answer,
    /// A Resp with outcome 0 to 4 passed; its write is pending.
    Commit,
}

/// Why an attempt ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// It failed in a way after which R tries again by itself.
    Again,
    /// It ended for good.
    Final(End),
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts of one attempt, each read on its own"
)]
struct Attempt {
    id: AttemptId,
    stage: Stage,
    request: InitPayload,
    n: u64,
    keys: PairKeys,
    mac1: Mac1Key,
    statics: Statics,
    addr: Option<Ip>,
    via_remembered: bool,
    counted: bool,
    found: bool,
    connected: bool,
    deadline: Option<u64>,
    search_mark: Option<u64>,
    hello: Option<Hello>,
    init: Option<Initiator>,
    psk: PskUsed,
    challenge_at: Option<u64>,
    buf: Vec<u8>,
    leftover: Vec<u8>,
    session: Option<(Box<SessionKeys>, Box<RespPayload>)>,
    commit_outcome: Option<Outcome>,
}

struct InFlight {
    write: u64,
    changes: Vec<Change>,
    limit: u64,
}

/// The machine of R on one chain.
pub struct Outbound {
    pair: u32,
    rec: ChainRecord,
    counter: Option<RCounter>,
    ram: RRam,
    /// Failed attempts in a row since the last Resp with outcome 0 to 4 or
    /// the last gesture.
    k: u32,
    /// Raw instant R saw the end of the last attempt, and its random delay.
    last_end: Option<(u64, u64)>,
    /// Raw instant before which no Hello leaves (5 s from the Challenge of
    /// the last unseen attempt).
    unseen_until: u64,
    gesture: Option<(u64, InitPayload)>,
    remembered: Option<Ip>,
    old_run: u32,
    /// A late verified answer moved R away from the remembered address.
    moved_to: Option<Ip>,
    /// The address of the last session, if T wrote it back.
    session_addr: Option<Ip>,
    attempt: Option<Attempt>,
    next_id: AttemptId,
    dirty: bool,
    queued: Vec<Change>,
    inflight: Option<InFlight>,
    next_write: u64,
    out: Vec<Action>,
}

fn copy_request(r: &InitPayload, confirmation: [u8; 16]) -> InitPayload {
    InitPayload {
        flows: r.flows,
        h265: r.h265,
        max_width: r.max_width,
        max_height: r.max_height,
        max_fps: r.max_fps,
        max_datagram: r.max_datagram,
        media_index: r.media_index,
        media_port: r.media_port,
        multicast: r.multicast,
        confirmation,
    }
}

/// W of section 17.4: min(2100 x 2^k, 30000) ms.
fn wait(k: u32) -> u64 {
    R_WAIT_BASE_MS
        .checked_shl(k)
        .filter(|w| *w <= R_WAIT_MAX_MS && k < 32)
        .unwrap_or(R_WAIT_MAX_MS)
}

impl Outbound {
    /// The machine for the chain of R towards T of pair `pair`, from the
    /// record loaded from the archive. A record whose counters are at their
    /// end is unusable at once.
    #[must_use]
    pub fn new(pair: u32, record: ChainRecord) -> Self {
        let counter = RCounter::load(record.hello_counter).ok();
        Self {
            pair,
            rec: record,
            counter,
            ram: RRam::default(),
            k: 0,
            last_end: None,
            unseen_until: 0,
            gesture: None,
            remembered: None,
            old_run: 0,
            moved_to: None,
            session_addr: None,
            attempt: None,
            next_id: 1,
            dirty: false,
            queued: Vec::new(),
            inflight: None,
            next_write: 1,
            out: Vec::new(),
        }
    }

    /// The chain record in the state (what is written, with the
    /// restricting changes made since).
    #[must_use]
    pub fn record(&self) -> &ChainRecord {
        &self.rec
    }

    /// The address of T that R remembers (RAM only).
    #[must_use]
    pub fn remembered(&self) -> Option<Ip> {
        self.remembered
    }

    /// One event; the actions due now, `Action::Wake` last.
    pub fn handle(&mut self, cx: &mut Ctx<'_>, ev: &Event<'_>) -> Vec<Action> {
        let now = cx.raw;
        match *ev {
            Event::Gesture { ref request } => self.on_gesture(cx, request),
            Event::Stop => self.on_stop(cx),
            Event::NetworkChanged => {
                self.remembered = None;
                self.moved_to = None;
                self.old_run = 0;
            }
            Event::Found { attempt, addr } => self.on_found(cx, attempt, addr),
            Event::NotFound { attempt } => {
                if self.is_stage(attempt, &[Stage::Search]) {
                    self.end(cx, Why::Again);
                }
            }
            Event::Connected { attempt } => self.on_connected(cx, attempt),
            Event::ConnectFailed { attempt } => {
                if self.is_stage(attempt, &[Stage::Connect]) {
                    self.end(cx, Why::Again);
                }
            }
            Event::Bytes { attempt, data } => self.on_bytes(cx, attempt, data),
            Event::Closed { attempt } => self.on_closed(cx, attempt),
            Event::WriteDone { write, ok } => self.on_write(cx, write, ok),
            Event::Confirmed { fingerprint } => {
                if let Some(a) = self.session_addr.take() {
                    self.remembered = Some(a);
                    self.old_run = 0;
                }
                self.queued.push(Change::Confirm { fingerprint });
                self.kick();
            }
        }
        self.try_start(cx);
        self.finish(now)
    }

    /// The timers due at `cx.raw`; the actions due now, `Action::Wake`
    /// last.
    pub fn poll(&mut self, cx: &mut Ctx<'_>) -> Vec<Action> {
        let now = cx.raw;
        if let Some(a) = self.attempt.as_mut()
            && a.search_mark.is_some_and(|t| t <= now)
        {
            a.search_mark = None;
            if a.stage == Stage::Search && !a.found {
                let remembered = self
                    .remembered
                    .filter(|_| self.old_run < R_OLD_ADDRESS_HELLOS);
                if let Some(addr) = remembered {
                    self.connect(now, addr, true);
                }
            }
        }
        if self
            .attempt
            .as_ref()
            .is_some_and(|a| a.deadline.is_some_and(|t| t <= now))
        {
            self.on_deadline(cx);
        }
        self.try_start(cx);
        self.finish(now)
    }

    fn finish(&mut self, now: u64) -> Vec<Action> {
        let mut at: Option<u64> = None;
        let mut put = |t: u64| {
            let t = t.max(now.saturating_add(1));
            at = Some(at.map_or(t, |a| a.min(t)));
        };
        if let Some(a) = self.attempt.as_ref() {
            if let Some(t) = a.search_mark {
                put(t);
            }
            if let Some(t) = a.deadline {
                put(t);
            }
        } else if self.gesture.is_some() && self.earliest() > now {
            put(self.earliest());
        }
        let mut out = core::mem::take(&mut self.out);
        if let Some(t) = at {
            out.push(Action::Wake { at: t });
        }
        out
    }

    fn is_stage(&self, attempt: AttemptId, stages: &[Stage]) -> bool {
        self.attempt
            .as_ref()
            .is_some_and(|a| a.id == attempt && stages.contains(&a.stage))
    }

    /// The raw instant from which the next Hello may leave: W(k) + U after
    /// the end of the last attempt, and 5 s after the Challenge of the last
    /// unseen attempt.
    fn earliest(&self) -> u64 {
        let after_end = self.last_end.map_or(0, |(end, u)| {
            end.saturating_add(wait(self.k)).saturating_add(u)
        });
        after_end.max(self.unseen_until)
    }

    fn on_gesture(&mut self, cx: &mut Ctx<'_>, request: &InitPayload) {
        if self.attempt.is_some() {
            return;
        }
        if self.counter.is_none() {
            self.out.push(Action::Unusable);
            self.out.push(Action::Ended { why: End::Unusable });
            return;
        }
        if self.rec.blocked {
            self.out.push(Action::Ended { why: End::Blocked });
            return;
        }
        let probe = copy_request(request, [0; 16]);
        if InitPayload::parse(&probe.to_bytes()).is_err() {
            self.out.push(Action::Ended {
                why: End::BadRequest,
            });
            return;
        }
        self.k = 0;
        self.gesture = Some((cx.boot, probe));
    }

    fn on_stop(&mut self, cx: &mut Ctx<'_>) {
        self.gesture = None;
        let stoppable = self
            .attempt
            .as_ref()
            .is_some_and(|a| !matches!(a.stage, Stage::Commit | Stage::Limit));
        if stoppable {
            self.fail_no_answer(cx);
            self.end(cx, Why::Final(End::Stopped));
        }
    }

    /// Start the next attempt if one is due: a gesture is active, its 120 s
    /// are not over for an attempt by itself, the waits are over, and the
    /// writer is idle with nothing left to write.
    fn try_start(&mut self, cx: &mut Ctx<'_>) {
        if self.attempt.is_some() {
            return;
        }
        let Some((at_boot, request)) = self.gesture.as_ref() else {
            return;
        };
        let by_itself = self.last_end.is_some() && self.k > 0;
        if by_itself && cx.boot.saturating_sub(*at_boot) >= R_RETRY_MS {
            self.gesture = None;
            self.out.push(Action::Ended { why: End::TimeUp });
            return;
        }
        let request = copy_request(request, [0; 16]);
        if self.rec.blocked {
            self.gesture = None;
            self.out.push(Action::Ended { why: End::Blocked });
            return;
        }
        if self.earliest() > cx.raw || self.inflight.is_some() {
            return;
        }
        // A pair that WFAS v3 marked suspect is a blocked chain (11.5).
        let info = PairInfo::read(cx.dev, self.pair);
        let keys = PairKeys::derive(cx.dev, self.pair);
        let mac1 = Mac1Key::out(cx.dev, self.pair);
        let (Ok(info), Ok(keys), Ok(mac1)) = (info, keys, mac1) else {
            self.gesture = None;
            self.out.push(Action::Ended { why: End::Blocked });
            return;
        };
        if info.suspect {
            self.gesture = None;
            self.out.push(Action::Ended { why: End::Blocked });
            return;
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.attempt = Some(Attempt {
            id,
            stage: Stage::Limit,
            request,
            n: 0,
            keys,
            mac1,
            statics: info.opens(),
            addr: None,
            via_remembered: false,
            counted: false,
            found: false,
            connected: false,
            deadline: None,
            search_mark: None,
            hello: None,
            init: None,
            psk: PskUsed::Cur,
            challenge_at: None,
            buf: Vec::new(),
            leftover: Vec::new(),
            session: None,
            commit_outcome: None,
        });
        if self.dirty || !self.queued.is_empty() {
            // What is left to write goes first (errors + 1 of a Refuse, a
            // confirmation, a limit): a failure ends the gesture.
            self.kick();
            return;
        }
        self.take_counter(cx);
    }

    /// Section 13.1: the counter of the Hello, after the write of its limit
    /// when it goes past the one written.
    fn take_counter(&mut self, cx: &mut Ctx<'_>) {
        if self.gesture.is_none() {
            self.end(cx, Why::Final(End::Stopped));
            return;
        }
        let Some(counter) = self.counter.as_mut() else {
            self.unusable(cx);
            return;
        };
        match counter.take() {
            Ok(Take::Ready(n)) => {
                if let Some(a) = self.attempt.as_mut() {
                    a.n = n;
                }
                self.search(cx.raw);
            }
            Ok(Take::WriteLimit(l)) => {
                self.rec.hello_counter = self.rec.hello_counter.max(l);
                self.dirty = true;
                self.kick();
            }
            Err(_) => self.unusable(cx),
        }
    }

    fn search(&mut self, now: u64) {
        let moved = self.moved_to.take();
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        if let Some(addr) = moved {
            // The continuation of an attempt that a late verified answer
            // moved away from the remembered address.
            a.found = true;
            self.connect(now, addr, false);
            return;
        }
        a.stage = Stage::Search;
        a.search_mark = Some(now.saturating_add(R_PROBE_MS));
        let attempt = a.id;
        self.out.push(Action::Search { attempt });
    }

    fn connect(&mut self, now: u64, addr: Ip, via_remembered: bool) {
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        a.stage = Stage::Connect;
        a.addr = Some(addr);
        a.via_remembered = via_remembered;
        a.deadline = Some(now.saturating_add(R_CHALLENGE_DEADLINE_MS));
        let attempt = a.id;
        self.out.push(Action::Connect {
            attempt,
            addr,
            port: PORT,
        });
    }

    fn on_found(&mut self, cx: &mut Ctx<'_>, attempt: AttemptId, addr: Ip) {
        let now = cx.raw;
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        if a.id != attempt || a.found {
            return;
        }
        a.found = true;
        match a.stage {
            Stage::Search => {
                a.search_mark = None;
                self.connect(now, addr, false);
            }
            Stage::Connect | Stage::Challenge if a.via_remembered && a.addr != Some(addr) => {
                // Only the first verified answer counts, and it only moves R
                // away from the remembered address, before the Init.
                if a.counted {
                    self.old_run = self.old_run.saturating_sub(1);
                }
                self.remembered = None;
                self.moved_to = Some(addr);
                if a.stage == Stage::Challenge {
                    self.silent_attempt();
                }
                self.end(cx, Why::Again);
            }
            _ => {}
        }
    }

    fn on_connected(&mut self, cx: &mut Ctx<'_>, attempt: AttemptId) {
        let now = cx.raw;
        if !self.is_stage(attempt, &[Stage::Connect]) {
            return;
        }
        let mut random = [0u8; 8];
        if cx.rng.fill(&mut random).is_err() {
            self.end(cx, Why::Again);
            return;
        }
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        a.connected = true;
        if a.via_remembered {
            a.counted = true;
            self.old_run = self.old_run.saturating_add(1);
        }
        let Ok(h) = build_hello(&a.keys, &a.mac1, &a.statics, a.n, &random) else {
            self.end(cx, Why::Again);
            return;
        };
        let bytes = h.to_bytes().to_vec();
        a.hello = Some(h);
        a.stage = Stage::Challenge;
        a.deadline = Some(now.saturating_add(R_CHALLENGE_DEADLINE_MS));
        self.out.push(Action::Send { attempt, bytes });
    }

    fn on_bytes(&mut self, cx: &mut Ctx<'_>, attempt: AttemptId, data: &[u8]) {
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        if a.id != attempt {
            return;
        }
        match a.stage {
            Stage::Challenge => {
                a.buf.extend_from_slice(data);
                if a.buf.len() > CHALLENGE_LEN {
                    // A byte other than a Challenge closes.
                    self.silent_attempt();
                    self.end(cx, Why::Again);
                } else if a.buf.len() == CHALLENGE_LEN {
                    self.on_challenge(cx);
                }
            }
            Stage::Answer => {
                a.buf.extend_from_slice(data);
                self.on_answer_bytes(cx);
            }
            Stage::Commit => {
                if a.leftover.len().saturating_add(data.len()) > LEFTOVER_MAX {
                    a.leftover.clear();
                    a.session = None;
                } else {
                    a.leftover.extend_from_slice(data);
                }
            }
            Stage::Limit | Stage::Search | Stage::Connect => {}
        }
    }

    fn on_challenge(&mut self, cx: &mut Ctx<'_>) {
        let now = cx.raw;
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        let ch = <[u8; CHALLENGE_LEN]>::try_from(a.buf.as_slice())
            .ok()
            .and_then(|b| Challenge::parse(&b).ok());
        a.buf.clear();
        let (Some(ch), Some(h)) = (ch, a.hello.as_ref()) else {
            self.silent_attempt();
            self.end(cx, Why::Again);
            return;
        };
        if let Some(c) = self.counter.as_mut() {
            c.challenge();
        }
        let prol = prologue(&h.nonce_r(), &ch.challenge);
        let used = psk_choice(&self.rec, &self.ram);
        let payload = copy_request(&a.request, self.rec.confirmation);
        let input = InitInput {
            pair: self.pair,
            statics: a.statics,
            prologue: &prol,
            psk: psk_of(&self.rec, used),
            payload: &payload,
            keys: &a.keys,
            mac1: &a.mac1,
        };
        let started = Initiator::start(cx.dev, &input, cx.rng);
        let Ok((init, state)) = started else {
            self.end(cx, Why::Again);
            return;
        };
        let attempt = a.id;
        a.psk = used;
        a.init = Some(state);
        a.challenge_at = Some(now);
        a.stage = Stage::Answer;
        a.deadline = Some(now.saturating_add(R_ANSWER_DEADLINE_MS));
        self.out.push(Action::Send {
            attempt,
            bytes: init.to_bytes().to_vec(),
        });
    }

    fn on_answer_bytes(&mut self, cx: &mut Ctx<'_>) {
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        let Some(head) = a.buf.first_chunk::<4>().copied() else {
            return;
        };
        let len = match head {
            [MARKER, T_RESP, 0, 0] => RESP_LEN,
            [MARKER, T_REFUSE, 0, 0] => REFUSE_LEN,
            _ => {
                self.fail_no_answer(cx);
                self.end(cx, Why::Again);
                return;
            }
        };
        if a.buf.len() < len {
            return;
        }
        let after = a.buf.split_off(len);
        let msg = core::mem::take(&mut a.buf);
        if len == RESP_LEN {
            if after.len() > LEFTOVER_MAX {
                self.fail_no_answer(cx);
                self.end(cx, Why::Again);
                return;
            }
            a.leftover = after;
            let parsed = <[u8; RESP_LEN]>::try_from(msg.as_slice())
                .ok()
                .and_then(|b| Resp::parse(&b).ok());
            self.on_resp(cx, parsed);
        } else {
            let refuse = <[u8; REFUSE_LEN]>::try_from(msg.as_slice())
                .ok()
                .and_then(|b| Refuse::parse(&b).ok());
            self.on_refuse(cx, refuse);
        }
    }

    /// The attempt ended without an answer: unseen if its Init left,
    /// silent if its connection opened and no Challenge came.
    fn fail_no_answer(&mut self, _cx: &mut Ctx<'_>) {
        let Some(a) = self.attempt.as_ref() else {
            return;
        };
        if a.stage == Stage::Answer {
            self.unseen();
        } else if a.connected && a.stage == Stage::Challenge {
            self.silent_attempt();
        }
    }

    fn silent_attempt(&mut self) {
        if let Some(c) = self.counter.as_mut()
            && c.silent().is_err()
        {
            self.counter = None;
        }
    }

    /// An Init sent and no valid answer seen: the attempt is unseen,
    /// and the next Hello waits 5 s from its Challenge.
    fn unseen(&mut self) {
        r_unseen(&mut self.ram);
        if let Some(c) = self.attempt.as_ref().and_then(|a| a.challenge_at) {
            self.unseen_until = self.unseen_until.max(c.saturating_add(R_UNSEEN_WAIT_MS));
        }
    }

    fn on_resp(&mut self, cx: &mut Ctx<'_>, resp: Option<Resp>) {
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        let (Some(resp), Some(state)) = (resp, a.init.take()) else {
            self.unseen();
            self.end(cx, Why::Again);
            return;
        };
        let done = match state.finish(cx.dev, self.pair, &a.keys, &resp) {
            Ok(d) => d,
            Err(Error::Exhausted) => {
                // Nothing is written, nothing is sent.
                self.unusable(cx);
                return;
            }
            Err(_) => {
                self.unseen();
                self.end(cx, Why::Again);
                return;
            }
        };
        if !resp_fits(&a.request, &done.payload) {
            // Section 17.2: R closes without sending and without writing.
            self.unseen();
            self.end(cx, Why::Again);
            return;
        }
        // A Resp that passed its checks: the 8 Hellos start again, and the
        // counter moves past the maximum of T.
        self.old_run = 0;
        let outcome = done.payload.outcome;
        if let Some(c) = self.counter.as_mut()
            && c.resp(done.payload.t_max).is_err()
        {
            self.unusable(cx);
            return;
        }
        if outcome == Outcome::Suspect {
            self.alarm(cx, None);
            return;
        }
        if !accepts(&self.rec, &done.payload.confirmation) {
            self.alarm(cx, Some(Box::new(done.keys)));
            return;
        }
        if outcome == Outcome::ChainBusy {
            if r_outcome_six(&mut self.rec, &mut self.ram) {
                self.alarm(cx, Some(Box::new(done.keys)));
                return;
            }
            // Only the counter is written (section 13.1).
            if let Some(l) = self.counter.as_ref().and_then(RCounter::limit_after_resp) {
                self.rec.hello_counter = self.rec.hello_counter.max(l);
                self.dirty = true;
                self.kick();
            }
            self.end(cx, Why::Again);
            return;
        }
        self.advance(cx, done.keys, done.payload);
    }

    /// Outcomes 0 to 4: rule 2, written before anything is sent (rule 3);
    /// the address that T saw.
    fn advance(&mut self, cx: &mut Ctx<'_>, keys: SessionKeys, payload: RespPayload) {
        r_success(&mut self.ram);
        self.k = 0;
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        let limit = self.counter.as_ref().and_then(RCounter::limit_after_resp);
        self.queued.push(Change::Advance {
            psk: Secret::new(*psk_of(&self.rec, a.psk)),
            next: Secret::new(*keys.psk_next()),
            fingerprint: *keys.fingerprint(),
            announcement: payload.confirmation,
            limit,
        });
        self.session_addr = None;
        if let (Some(s), Some(addr)) = (payload.session.as_ref(), a.addr) {
            if same_as_seen(addr, PORT, &s.local_addr, s.local_port) {
                self.session_addr = Some(addr);
            } else {
                // The session goes on; neither address is remembered.
                if self.remembered == Some(addr) {
                    self.remembered = None;
                }
                self.out.push(Action::ThroughAnother);
            }
        }
        a.stage = Stage::Commit;
        a.deadline = None;
        a.commit_outcome = Some(payload.outcome);
        a.session = Some((Box::new(keys), Box::new(payload)));
        self.kick();
        if !self.advance_pending() {
            // The change could not be applied: nothing was written.
            self.after_commit(cx, false);
        }
    }

    /// A change of rule 2 is queued or in its write.
    fn advance_pending(&self) -> bool {
        let is = |c: &Change| matches!(c, Change::Advance { .. });
        self.queued.iter().any(is)
            || self
                .inflight
                .as_ref()
                .is_some_and(|f| f.changes.iter().any(is))
    }

    fn on_refuse(&mut self, cx: &mut Ctx<'_>, refuse: Option<Refuse>) {
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        let ok = match (refuse, a.init.as_ref()) {
            (Some(r), Some(state)) => refuse_ok(
                &a.keys,
                &a.statics,
                state.prologue(),
                state.init_bytes(),
                &r,
            )
            .unwrap_or(false),
            _ => false,
        };
        if !ok {
            // Any failure closes without writing.
            self.unseen();
            self.end(cx, Why::Again);
            return;
        }
        a.init = None;
        let used = a.psk;
        // Rule 4: errors + 1, written before R sends anything more on the
        // chain (the next attempt waits for it).
        let alarm = r_refuse(&mut self.rec, &mut self.ram, used);
        self.dirty = true;
        self.kick();
        if alarm {
            self.alarm(cx, None);
        } else if self.ram.retry_cur {
            self.end(cx, Why::Again);
        } else {
            self.end(cx, Why::Final(End::Refused));
        }
    }

    fn on_closed(&mut self, cx: &mut Ctx<'_>, attempt: AttemptId) {
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        if a.id != attempt {
            return;
        }
        match a.stage {
            Stage::Commit => {
                // The write goes on (T wrote too); no session will follow.
                a.connected = false;
                a.session = None;
            }
            Stage::Connect => {
                a.connected = false;
                self.end(cx, Why::Again);
            }
            Stage::Challenge | Stage::Answer => {
                // Silent or unseen is decided on the open connection.
                self.fail_no_answer(cx);
                if let Some(a) = self.attempt.as_mut() {
                    a.connected = false;
                }
                self.end(cx, Why::Again);
            }
            Stage::Limit | Stage::Search => {}
        }
    }

    fn on_deadline(&mut self, cx: &mut Ctx<'_>) {
        let Some(stage) = self.attempt.as_ref().map(|a| a.stage) else {
            return;
        };
        match stage {
            Stage::Connect => self.end(cx, Why::Again),
            Stage::Challenge | Stage::Answer => {
                self.fail_no_answer(cx);
                self.end(cx, Why::Again);
            }
            Stage::Limit | Stage::Search | Stage::Commit => {
                if let Some(a) = self.attempt.as_mut() {
                    a.deadline = None;
                }
            }
        }
    }

    /// The alarm: the chain blocked (a restricting write), shown; with the
    /// keys of a Resp, a first record with BYE 6.
    fn alarm(&mut self, cx: &mut Ctx<'_>, keys: Option<Box<SessionKeys>>) {
        block(&mut self.rec);
        self.dirty = true;
        self.kick();
        self.out.push(Action::Alarm);
        if let (Some(keys), Some(a)) = (keys, self.attempt.as_mut()) {
            a.connected = false;
            let attempt = a.id;
            self.out.push(Action::Bye6 { attempt, keys });
        }
        self.end(cx, Why::Final(End::Alarm));
    }

    fn unusable(&mut self, cx: &mut Ctx<'_>) {
        self.counter = None;
        self.out.push(Action::Unusable);
        self.end(cx, Why::Final(End::Unusable));
    }

    /// The attempt ends at `cx.raw`, the instant R sees its end.
    fn end(&mut self, cx: &mut Ctx<'_>, why: Why) {
        let now = cx.raw;
        let Some(a) = self.attempt.take() else {
            return;
        };
        if a.connected || a.stage == Stage::Connect {
            self.out.push(Action::Close { attempt: a.id });
        }
        // An attempt fails unless it ended with a Resp with outcome 0 to 4.
        if a.commit_outcome.is_some() {
            self.k = 0;
        } else {
            self.k = self.k.saturating_add(1);
        }
        if a.counted && self.old_run >= R_OLD_ADDRESS_HELLOS {
            // The 8th Hello in a row towards it without a Resp.
            self.remembered = None;
        }
        let u = below(cx.rng, R_WAIT_RANDOM_MS).unwrap_or(R_WAIT_RANDOM_MS - 1);
        self.last_end = Some((now, u));
        let why = match (why, self.gesture.as_ref()) {
            (Why::Again, Some((at_boot, _))) if cx.boot.saturating_sub(*at_boot) >= R_RETRY_MS => {
                Why::Final(End::TimeUp)
            }
            (Why::Again, None) => Why::Final(End::Stopped),
            (w, _) => w,
        };
        match why {
            Why::Again => {
                let at = self.earliest().max(now);
                self.out.push(Action::Retrying { at });
            }
            Why::Final(e) => {
                self.gesture = None;
                self.moved_to = None;
                self.out.push(Action::Ended { why: e });
            }
        }
    }

    /// The writer: one write at a time, with the image of the state and
    /// every change waiting.
    fn kick(&mut self) {
        if self.inflight.is_some() || (!self.dirty && self.queued.is_empty()) {
            return;
        }
        let changes = core::mem::take(&mut self.queued);
        let mut image = self.rec.duplicate();
        let mut kept = Vec::with_capacity(changes.len());
        for c in changes {
            if let Some(next) = apply(&image, &c) {
                image = next;
                kept.push(c);
            }
        }
        let write = self.next_write;
        self.next_write = self.next_write.wrapping_add(1);
        self.dirty = false;
        let limit = image.hello_counter;
        let advancing = !kept.is_empty();
        self.inflight = Some(InFlight {
            write,
            changes: kept,
            limit,
        });
        self.out.push(Action::Write {
            write,
            record: Box::new(image),
            advancing,
        });
    }

    fn on_write(&mut self, cx: &mut Ctx<'_>, write: u64, ok: bool) {
        let Some(f) = self.inflight.take_if(|f| f.write == write) else {
            return;
        };
        let advanced_now = f
            .changes
            .iter()
            .any(|c| matches!(c, Change::Advance { .. }));
        // A failed write that carried advancing changes, or a restricting
        // change made while it ran: the writer must get the state again
        // (section 6.6), once.
        let give_again = !ok && (!f.changes.is_empty() || self.dirty);
        if ok {
            for c in &f.changes {
                if let Some(next) = apply(&self.rec, c) {
                    self.rec = next;
                }
            }
            if let Some(counter) = self.counter.as_mut() {
                counter.written(f.limit);
            }
        } else {
            // The advancing changes are dropped; the restricting ones stay
            // in the state and go with the next write.
            self.dirty = true;
        }
        let stage = self.attempt.as_ref().map(|a| a.stage);
        match stage {
            Some(Stage::Limit) => {
                if ok {
                    self.take_counter(cx);
                } else {
                    self.end(cx, Why::Final(End::WriteFailed));
                }
            }
            Some(Stage::Commit) if advanced_now => self.after_commit(cx, ok),
            _ => {}
        }
        // After a failure only a change that someone waits for is tried
        // again (it fails or succeeds once), and the state once if the
        // writer holds an image it must drop or lacks a restricting change
        // (section 6.6): a write of the state alone that fails is not
        // given again, so a broken disk is not written in a loop.
        if ok || give_again || self.advance_pending() {
            self.kick();
        }
    }

    /// The write of rule 3 after a Resp with outcome 0 to 4 ended.
    fn after_commit(&mut self, cx: &mut Ctx<'_>, ok: bool) {
        let Some(a) = self.attempt.as_mut() else {
            return;
        };
        let outcome = a.commit_outcome.unwrap_or(Outcome::NotAllowed);
        if !ok {
            a.session = None;
            self.session_addr = None;
            self.end(cx, Why::Final(End::WriteFailed));
            return;
        }
        if matches!(outcome, Outcome::Accepted | Outcome::Waiting)
            && let Some((keys, payload)) = a.session.take()
            && a.connected
        {
            let attempt = a.id;
            let leftover = core::mem::take(&mut a.leftover);
            // The connection now belongs to the session.
            a.connected = false;
            self.out.push(Action::Session {
                attempt,
                keys,
                payload,
                leftover,
            });
            self.end(cx, Why::Final(End::Session));
            return;
        }
        self.session_addr = None;
        self.end(cx, Why::Final(End::Answered(outcome)));
    }
}
