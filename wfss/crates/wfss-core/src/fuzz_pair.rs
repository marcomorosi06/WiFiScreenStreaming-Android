// The two machines against each other: the machine of R
// (crate::outbound) and the machine of T (crate::ingress) on two devices of
// WFAS v3 that share a pair, joined by a simulated network and two
// simulated disks. A stream of choices drives the faults: delays, resets of
// connections, crashes of R or of T (each restarts from what its disk
// holds), writes that fail or are slow, searches that do not answer, and,
// in a quarter of the streams, a copy of the keys and of the record of R
// that opens towards T too.
//
// Without the copy these properties must hold (section 11):
//
//   H-1  no alarm on either side, no chain blocked;
//   H-2  no Refuse, and R never ends a gesture with a Refuse, an alarm, a
//        blocked chain or a maximum of T above 2^62;
//   H-3  when the write of rule 2 of R succeeds, cur and cand of R are
//        those of T;
//   H-4  after the faults, with a quiet network and quiet disks, a gesture
//        of R reaches a session (none of the faults leaves the pair stuck);
//   H-5  T is never reached through another device.
//
// Every session runs on the session machine of both sides (crate::session):
// the first records, rule 6 on both sides (the confirmation of T
// written by the ingress), BYE 6, then R closes after a while, or a fault
// ends it. With the copy, besides the machines not failing:
//
//   H-6  once T has written as its
//        confirmation the fingerprint of a session of the copy, no
//        handshake of the real R that sends its Init after that reaches a
//        session.
//
// Behind the feature `fuzz-api` (and in the tests of the crate), like
// crate::fuzz.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Fuzz entry point of the pair of machines. Not part of the API of the
//! protocol.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use wfas3_sys::Device;
use wfss_wire::chain::ChainRecord;
use wfss_wire::hs::{Flows, HELLO_LEN, INIT_LEN, InitPayload, Outcome, RespPayload, Session};

use crate::Error;
use crate::addr::Ip;
use crate::fuzz::{Choices, Det, devices};
use crate::ingress::{self, Admission, AnsweredChain, Ingress, Limits};
use crate::keys::{Mac1Key, PairInfo, PairKeys, psk0};
use crate::openings::ConnId;
use crate::outbound::{self, AttemptId, End, Outbound};
use crate::session::{self, Params, Role};

const R_IP: Ip = Ip::V4([192, 168, 1, 10]);
const C_IP: Ip = Ip::V4([192, 168, 1, 50]);
const T_IP: Ip = Ip::V4([192, 168, 1, 2]);
const STEPS: usize = 320;
/// The quiet phase at the end: at most this long for a session.
const QUIET_MS: u64 = 300_000;

/// The real R or the copy of its keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    R,
    C,
}

/// A writer: T, the real R, the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Who {
    T,
    R(Side),
}

struct Accept;

impl Admission for Accept {
    fn decide(&mut self, _chain: usize, _guest: bool, asked: &InitPayload) -> RespPayload {
        RespPayload {
            outcome: Outcome::Accepted,
            session: Some(Session {
                flows: Flows {
                    video: asked.flows.video,
                    audio: false,
                    control: false,
                },
                codec: 1,
                multicast: false,
                video_datagram: 1200,
                media_index: 77,
                audio: None,
                local_addr: [0; 16],
                local_port: 0,
            }),
            confirmation: [0; 16],
            t_max: 0,
        }
    }
}

fn request() -> InitPayload {
    InitPayload {
        flows: Flows {
            video: true,
            audio: false,
            control: false,
        },
        h265: false,
        max_width: 1920,
        max_height: 1080,
        max_fps: 30,
        max_datagram: 1400,
        media_index: 9,
        media_port: 40_000,
        multicast: false,
        confirmation: [0; 16],
    }
}

enum TEv {
    Arrive {
        conn: ConnId,
        peer: Ip,
    },
    Hello {
        conn: ConnId,
        bytes: [u8; HELLO_LEN],
    },
    Init {
        conn: ConnId,
        bytes: alloc::boxed::Box<[u8; INIT_LEN]>,
    },
    PeerClosed {
        conn: ConnId,
    },
    /// Bytes of a session of R.
    Bytes {
        conn: ConnId,
        data: Vec<u8>,
    },
}

enum REv {
    Found {
        attempt: AttemptId,
    },
    NotFound {
        attempt: AttemptId,
    },
    Connected {
        attempt: AttemptId,
    },
    ConnectFailed {
        attempt: AttemptId,
    },
    Bytes {
        attempt: AttemptId,
        data: Vec<u8>,
    },
    Closed {
        attempt: AttemptId,
    },
    Gesture,
    /// R closes its session on `conn` (BYE 0).
    CloseSession {
        conn: ConnId,
    },
}

enum Ev {
    T(u64, TEv),
    R(Side, u64, REv),
    /// The write in flight of `Who` ends.
    Disk(Who, u64),
}

struct Link {
    side: Side,
    attempt: AttemptId,
    up: bool,
    /// The last delivery instant in each direction (TCP keeps the order).
    last_rt: u64,
    last_tr: u64,
}

struct Writer {
    disk: ChainRecord,
    latest: Option<ChainRecord>,
    queue: Vec<u64>,
    /// The write in flight: the numbers it answers (every write given
    /// before it started, the contract of the writer), its image, whether it
    /// succeeds, its start.
    current: Option<(Vec<u64>, ChainRecord, bool, u64)>,
    fail_next: bool,
    slow_next: bool,
    epoch: u64,
}

impl Writer {
    fn new(disk: ChainRecord) -> Self {
        Self {
            disk,
            latest: None,
            queue: Vec::new(),
            current: None,
            fail_next: false,
            slow_next: false,
            epoch: 0,
        }
    }
}

/// What a run reached, for the coverage check of the unit test.
#[derive(Clone, Copy, Debug, Default)]
pub struct PairReached {
    /// Sessions of the real R.
    pub sessions: u32,
    /// Sessions of the real R in the quiet phase.
    pub quiet_sessions: u32,
    /// Connections reset.
    pub resets: u32,
    /// Crashes of R and of T.
    pub crashes: u32,
    /// Writes that failed.
    pub failed_writes: u32,
    /// Outcomes 6 that R read.
    pub sixes: u32,
    /// Alarms on R or on the copy (with the copy only).
    pub alarms: u32,
    /// Alarms on T (with the copy only).
    pub alarms_t: u32,
    /// The run had a copy.
    pub copy: bool,
    /// R was told that T was reached through another device (H-5).
    pub through_another: bool,
    /// Confirmations that T wrote (rule 6).
    pub t_confirms: u32,
    /// Confirmations that R wrote (rule 6).
    pub r_confirms: u32,
    /// T wrote the fingerprint of a session of the copy (H-6 armed).
    pub copy_confirmed: bool,
    /// Handshakes of the real R checked by H-6 (Init after it was armed).
    pub c2_checked: u32,
}

/// A session on one side of a connection.
struct Live {
    s: session::Session,
    rng: Det,
    idx: Idx,
    wake: Option<u64>,
    side: Side,
}

/// Media indices of the simulation.
struct Idx(u32);

impl session::Indices for Idx {
    fn fresh(&mut self, previous: u32) -> u32 {
        self.0 = self.0.wrapping_add(1).max(1);
        if self.0 == previous {
            self.0 = self.0.wrapping_add(1).max(1);
        }
        self.0
    }
}

struct Machine {
    out: Outbound,
    rng: Det,
    epoch: u64,
    wake: Option<u64>,
    writer: Writer,
}

pub(crate) struct Sim<'a> {
    ch: Choices<'a>,
    a: Device,
    b: Device,
    t: Ingress,
    t_rng: Det,
    t_epoch: u64,
    t_wake: Option<u64>,
    t_writer: Writer,
    limits: Limits,
    statics_t: crate::keys::Statics,
    r: Machine,
    c: Option<Machine>,
    now: u64,
    seq: u64,
    queue: BTreeMap<(u64, u64), Ev>,
    links: BTreeMap<ConnId, Link>,
    by_attempt: BTreeMap<(Side, AttemptId), ConnId>,
    next_conn: ConnId,
    faults: bool,
    quiet_from: Option<u64>,
    reached: PairReached,
    /// Sessions of T and of R (or the copy), by connection.
    t_live: BTreeMap<ConnId, Live>,
    r_live: BTreeMap<ConnId, Live>,
    /// Fingerprints of the sessions of the copy.
    copy_fps: Vec<[u8; 16]>,
    /// When T first had one of them as its confirmation (H-6).
    need_r_at: Option<u64>,
    /// When the real R sent the Init of each attempt.
    r_init_at: BTreeMap<AttemptId, u64>,
}

fn limits() -> Limits {
    Limits {
        mac1_rate: 20_000,
        tag_rate: 20_000,
        slow_rate: 20_000,
        handshake_rate: 100,
        queue: 4096,
        slots: 256,
    }
}

impl<'a> Sim<'a> {
    #[allow(
        clippy::many_single_char_names,
        reason = "the devices a and b and the machines t, r, c of the comments"
    )]
    fn new(data: &'a [u8]) -> Result<Self, Error> {
        let mut ch = Choices { data, at: 0 };
        let (a, b) = devices()?;
        let statics_t = PairInfo::read(&b, 0)?.answers();
        let p0 = psk0(&b, 0, &statics_t)?;
        let record = ChainRecord::new(p0.expose())?;
        let now = 1_000_000;
        let chain = AnsweredChain {
            pair: 0,
            statics: statics_t,
            keys: PairKeys::derive(&b, 0)?,
            record: record.duplicate(),
            guest: false,
        };
        let mac1: Vec<(Mac1Key, u64)> = Mac1Key::incoming(&b, 0)?.into_iter().collect();
        let t = Ingress::new(limits(), alloc::vec![chain], mac1, now)?;
        let copy = ch.below(4) == 0;
        let r = Machine {
            out: Outbound::new(0, record.duplicate()),
            rng: Det::new(b"pair R")?,
            epoch: 0,
            wake: None,
            writer: Writer::new(record.duplicate()),
        };
        let c = if copy {
            Some(Machine {
                out: Outbound::new(0, record.duplicate()),
                rng: Det::new(b"pair copy")?,
                epoch: 0,
                wake: None,
                writer: Writer::new(record.duplicate()),
            })
        } else {
            None
        };
        let mut sim = Self {
            ch,
            a,
            b,
            t,
            t_rng: Det::new(b"pair T")?,
            t_epoch: 0,
            t_wake: None,
            t_writer: Writer::new(record),
            limits: limits(),
            statics_t,
            r,
            c,
            now,
            seq: 0,
            queue: BTreeMap::new(),
            links: BTreeMap::new(),
            by_attempt: BTreeMap::new(),
            next_conn: 1,
            faults: true,
            quiet_from: None,
            reached: PairReached {
                copy,
                ..PairReached::default()
            },
            t_live: BTreeMap::new(),
            r_live: BTreeMap::new(),
            copy_fps: Vec::new(),
            need_r_at: None,
            r_init_at: BTreeMap::new(),
        };
        sim.at(10, Ev::R(Side::R, 0, REv::Gesture));
        if copy {
            sim.at(500, Ev::R(Side::C, 0, REv::Gesture));
        }
        Ok(sim)
    }

    fn at(&mut self, delay: u64, ev: Ev) {
        self.seq = self.seq.wrapping_add(1);
        self.queue
            .insert((self.now.saturating_add(delay), self.seq), ev);
    }

    /// A network delay: mostly short, sometimes long.
    fn delay(&mut self) -> u64 {
        if self.faults && self.ch.below(16) == 0 {
            300 + self.ch.below64(700)
        } else {
            1 + self.ch.below64(20)
        }
    }

    fn machine(&mut self, side: Side) -> Option<&mut Machine> {
        match side {
            Side::R => Some(&mut self.r),
            Side::C => self.c.as_mut(),
        }
    }

    // ----- T -----------------------------------------------------------

    fn t_call(&mut self, ev: Option<&ingress::Event<'_>>) {
        let mut admit = Accept;
        let mut cx = ingress::Ctx {
            dev: &self.b,
            rng: &mut self.t_rng,
            admission: &mut admit,
            raw: self.now,
            boot: self.now,
        };
        let out = match ev {
            Some(e) => self.t.handle(&mut cx, e),
            None => self.t.poll(&mut cx),
        };
        self.t_wake = None;
        for a in out {
            self.t_action(a);
        }
    }

    fn t_action(&mut self, a: ingress::Action) {
        match a {
            ingress::Action::Challenge { conn, bytes } => self.send_to_r(conn, bytes.to_vec()),
            ingress::Action::Resp {
                conn,
                bytes,
                outcome,
            } => {
                if outcome == Outcome::ChainBusy {
                    self.reached.sixes = self.reached.sixes.saturating_add(1);
                }
                self.send_to_r(conn, bytes.to_vec());
            }
            ingress::Action::Refuse { conn, bytes } => {
                assert!(self.c.is_some(), "H-2: a Refuse to an honest R");
                self.send_to_r(conn, bytes.to_vec());
            }
            ingress::Action::Close { conn, .. } => {
                let d = self.delay();
                if let Some(l) = self.links.get_mut(&conn)
                    && l.up
                {
                    l.up = false;
                    let (side, attempt) = (l.side, l.attempt);
                    let at = l.last_tr.max(self.now.saturating_add(d));
                    l.last_tr = at;
                    let epoch = self.side_epoch(side);
                    self.seq = self.seq.wrapping_add(1);
                    self.queue
                        .insert((at, self.seq), Ev::R(side, epoch, REv::Closed { attempt }));
                }
            }
            ingress::Action::Write { write, record, .. } => {
                self.t_writer.latest = Some(*record);
                self.t_writer.queue.push(write);
                self.start_write(Who::T);
            }
            ingress::Action::Dirty { record, .. } => self.t_writer.latest = Some(*record),
            ingress::Action::Session { conn, keys, .. } => self.t_session(conn, &keys),
            ingress::Action::Alarm { .. } => {
                assert!(self.c.is_some(), "H-1: an alarm on T without a copy");
                self.reached.alarms_t = self.reached.alarms_t.saturating_add(1);
            }
            ingress::Action::Wake { at } => self.t_wake = Some(at),
        }
    }

    fn side_epoch(&self, side: Side) -> u64 {
        match side {
            Side::R => self.r.epoch,
            Side::C => self.c.as_ref().map_or(0, |m| m.epoch),
        }
    }

    /// Bytes of T on connection `conn`, in order, if it is up.
    fn send_to_r(&mut self, conn: ConnId, bytes: Vec<u8>) {
        let d = self.delay();
        let split = self.faults && self.ch.below(4) == 0;
        let Some(l) = self.links.get_mut(&conn) else {
            return;
        };
        if !l.up {
            return;
        }
        let (side, attempt) = (l.side, l.attempt);
        let at = l.last_tr.max(self.now.saturating_add(d));
        l.last_tr = at;
        let epoch = self.side_epoch(side);
        let mut parts = Vec::new();
        if split && bytes.len() > 1 {
            let mid = bytes.len() / 2;
            parts.push(bytes.get(..mid).map(<[u8]>::to_vec).unwrap_or_default());
            parts.push(bytes.get(mid..).map(<[u8]>::to_vec).unwrap_or_default());
        } else {
            parts.push(bytes);
        }
        for data in parts {
            self.seq = self.seq.wrapping_add(1);
            self.queue.insert(
                (at, self.seq),
                Ev::R(side, epoch, REv::Bytes { attempt, data }),
            );
        }
    }

    fn t_event(&mut self, ev: TEv) {
        let now = self.now;
        match ev {
            TEv::Arrive { conn, peer } => {
                let e = ingress::Event::Arrive {
                    conn,
                    peer,
                    local: T_IP,
                    local_port: crate::consts::PORT,
                    interface_ok: true,
                    at: now,
                };
                self.t_call(Some(&e));
            }
            TEv::Hello { conn, bytes } => {
                let e = ingress::Event::Hello {
                    conn,
                    bytes: &bytes,
                    at: now,
                };
                self.t_call(Some(&e));
            }
            TEv::Init { conn, bytes } => {
                let e = ingress::Event::Init {
                    conn,
                    bytes: &bytes,
                    at: now,
                };
                self.t_call(Some(&e));
            }
            TEv::PeerClosed { conn } => {
                if self.t_live.contains_key(&conn) {
                    self.live_event(true, conn, &session::Event::PeerClosed);
                } else {
                    self.t_call(Some(&ingress::Event::PeerClosed { conn }));
                }
            }
            TEv::Bytes { conn, data } => {
                if self.t_live.contains_key(&conn) {
                    self.live_event(true, conn, &session::Event::Bytes(&data));
                } else {
                    // A record of R on a connection that is not a session of
                    // T: the first record after an outcome 6, with BYE 6.
                    self.t_call(Some(&ingress::Event::FirstRecord { conn, bye6: true }));
                }
            }
        }
    }

    // ----- sessions --------------------------------------------------------

    /// T after its Resp with outcome 0: the session of `conn`.
    fn t_session(&mut self, conn: ConnId, keys: &crate::keys::SessionKeys) {
        let req = request();
        let p = Params {
            role: Role::T,
            control: false,
            waiting: false,
            guest: false,
            video: true,
            audio: false,
            codec: 1,
            own_index: 77,
            peer_index: req.media_index,
            limits: session::Limits {
                max_width: req.max_width,
                max_height: req.max_height,
                max_fps: req.max_fps,
                max_datagram: req.max_datagram,
                h265: req.h265,
            },
        };
        self.start_live(true, conn, Side::R, p, keys);
    }

    fn start_live(
        &mut self,
        t_side: bool,
        conn: ConnId,
        side: Side,
        p: Params,
        keys: &crate::keys::SessionKeys,
    ) {
        let label = [u8::from(t_side), 0, 0, 0];
        let Ok(mut rng) = Det::new(&[label.as_slice(), &conn.to_be_bytes()].concat()) else {
            return;
        };
        let mut idx = Idx(if t_side { 5000 } else { 1000 });
        let mut cx = session::Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: self.now,
            writable: true,
        };
        let Ok(mut s) = session::Session::new(p, keys, &mut cx) else {
            return;
        };
        let acts = s.poll(&mut cx);
        let live = Live {
            s,
            rng,
            idx,
            wake: None,
            side,
        };
        if t_side {
            self.t_live.insert(conn, live);
        } else {
            self.r_live.insert(conn, live);
        }
        self.live_actions(t_side, conn, acts);
    }

    fn live_event(&mut self, t_side: bool, conn: ConnId, ev: &session::Event<'_>) {
        let now = self.now;
        let lives = if t_side {
            &mut self.t_live
        } else {
            &mut self.r_live
        };
        let Some(l) = lives.get_mut(&conn) else {
            return;
        };
        let mut cx = session::Ctx {
            rng: &mut l.rng,
            indices: &mut l.idx,
            raw: now,
            writable: true,
        };
        let acts = l.s.handle(&mut cx, ev);
        l.wake = None;
        self.live_actions(t_side, conn, acts);
    }

    fn live_poll(&mut self, t_side: bool, conn: ConnId) {
        let now = self.now;
        let lives = if t_side {
            &mut self.t_live
        } else {
            &mut self.r_live
        };
        let Some(l) = lives.get_mut(&conn) else {
            return;
        };
        let mut cx = session::Ctx {
            rng: &mut l.rng,
            indices: &mut l.idx,
            raw: now,
            writable: true,
        };
        let acts = l.s.poll(&mut cx);
        l.wake = None;
        self.live_actions(t_side, conn, acts);
    }

    fn live_actions(&mut self, t_side: bool, conn: ConnId, acts: Vec<session::Action>) {
        for a in acts {
            match a {
                session::Action::Send(rec) => {
                    if t_side {
                        self.send_to_r(conn, rec.to_vec());
                    } else {
                        self.session_to_t(conn, rec.to_vec());
                    }
                }
                session::Action::Confirm { fingerprint } => {
                    if t_side {
                        self.reached.t_confirms = self.reached.t_confirms.saturating_add(1);
                        self.t_call(Some(&ingress::Event::Confirmed {
                            chain: 0,
                            fingerprint,
                        }));
                    } else if let Some(side) = self.r_live.get(&conn).map(|l| l.side) {
                        self.reached.r_confirms = self.reached.r_confirms.saturating_add(1);
                        self.r_call(side, Some(&outbound::Event::Confirmed { fingerprint }));
                    }
                }
                session::Action::Bye6 => {
                    self.t_call(Some(&ingress::Event::Bye6 { chain: 0 }));
                }
                session::Action::Ended(_) => {
                    let lives = if t_side {
                        &mut self.t_live
                    } else {
                        &mut self.r_live
                    };
                    lives.remove(&conn);
                    self.close_link(conn, t_side);
                }
                session::Action::Wake { at } => {
                    let lives = if t_side {
                        &mut self.t_live
                    } else {
                        &mut self.r_live
                    };
                    if let Some(l) = lives.get_mut(&conn) {
                        l.wake = Some(at);
                    }
                }
                session::Action::Frame(_)
                | session::Action::RecordIn(_)
                | session::Action::EntryKey(_)
                | session::Action::EntryKeyAck(_)
                | session::Action::Forget
                | session::Action::MediaKeys(_) => {}
            }
        }
    }

    /// A session closed its side of `conn`: the other side sees the close
    /// after what was sent.
    fn close_link(&mut self, conn: ConnId, from_t: bool) {
        let d = self.delay();
        let Some(l) = self.links.get_mut(&conn) else {
            return;
        };
        if !l.up {
            return;
        }
        l.up = false;
        let (side, attempt) = (l.side, l.attempt);
        if from_t {
            let at = l.last_tr.max(self.now.saturating_add(d));
            l.last_tr = at;
            let epoch = self.side_epoch(side);
            self.seq = self.seq.wrapping_add(1);
            self.queue
                .insert((at, self.seq), Ev::R(side, epoch, REv::Closed { attempt }));
        } else {
            let at = l.last_rt.max(self.now.saturating_add(d));
            l.last_rt = at;
            let t_epoch = self.t_epoch;
            self.seq = self.seq.wrapping_add(1);
            self.queue
                .insert((at, self.seq), Ev::T(t_epoch, TEv::PeerClosed { conn }));
        }
    }

    /// Bytes of a session of R towards T, in order, if the link is up.
    fn session_to_t(&mut self, conn: ConnId, data: Vec<u8>) {
        let d = self.delay();
        let Some(l) = self.links.get_mut(&conn) else {
            return;
        };
        if !l.up {
            return;
        }
        let at = l.last_rt.max(self.now.saturating_add(d));
        l.last_rt = at;
        let t_epoch = self.t_epoch;
        self.seq = self.seq.wrapping_add(1);
        self.queue
            .insert((at, self.seq), Ev::T(t_epoch, TEv::Bytes { conn, data }));
    }

    // ----- R and the copy ------------------------------------------------

    fn r_call(&mut self, side: Side, ev: Option<&outbound::Event<'_>>) {
        let now = self.now;
        let dev = &self.a;
        let m = match side {
            Side::R => &mut self.r,
            Side::C => match self.c.as_mut() {
                Some(c) => c,
                None => return,
            },
        };
        let mut cx = outbound::Ctx {
            dev,
            rng: &mut m.rng,
            raw: now,
            boot: now,
        };
        let out = match ev {
            Some(e) => m.out.handle(&mut cx, e),
            None => m.out.poll(&mut cx),
        };
        m.wake = None;
        for a in out {
            self.r_action(side, a);
        }
    }

    fn r_action(&mut self, side: Side, a: outbound::Action) {
        let epoch = self.side_epoch(side);
        let honest = self.c.is_none();
        match a {
            outbound::Action::Write { write, record, .. } => {
                if let Some(m) = self.machine(side) {
                    m.writer.latest = Some(*record);
                    m.writer.queue.push(write);
                }
                self.start_write(Who::R(side));
            }
            outbound::Action::Search { attempt } => {
                let none = self.faults && self.ch.below(8) == 0;
                if none {
                    self.at(3000, Ev::R(side, epoch, REv::NotFound { attempt }));
                } else {
                    let d = 5 + self.ch.below64(60);
                    self.at(d, Ev::R(side, epoch, REv::Found { attempt }));
                }
            }
            outbound::Action::Connect { attempt, addr, .. } => {
                let d = self.delay();
                if addr == T_IP {
                    let conn = self.next_conn;
                    self.next_conn = self.next_conn.wrapping_add(1);
                    let at = self.now.saturating_add(d);
                    self.links.insert(
                        conn,
                        Link {
                            side,
                            attempt,
                            up: true,
                            last_rt: at,
                            last_tr: at,
                        },
                    );
                    self.by_attempt.insert((side, attempt), conn);
                    let peer = if side == Side::R { R_IP } else { C_IP };
                    let t_epoch = self.t_epoch;
                    self.at(d, Ev::T(t_epoch, TEv::Arrive { conn, peer }));
                    self.at(d, Ev::R(side, epoch, REv::Connected { attempt }));
                } else {
                    self.at(d, Ev::R(side, epoch, REv::ConnectFailed { attempt }));
                }
            }
            outbound::Action::Send { attempt, bytes } => self.send_to_t(side, attempt, &bytes),
            outbound::Action::Close { attempt } => self.r_close(side, attempt),
            outbound::Action::Session {
                attempt,
                keys,
                payload,
                leftover,
            } => self.session(side, attempt, &keys, &payload, &leftover),
            outbound::Action::Bye6 { attempt, keys } => {
                assert!(!honest, "H-1: BYE 6 from an honest R");
                if let Some(&conn) = self.by_attempt.get(&(side, attempt))
                    && let Ok(rec) = session::bye6_record(&keys)
                {
                    self.session_to_t(conn, rec.to_vec());
                }
                self.r_close(side, attempt);
            }
            outbound::Action::Alarm => {
                assert!(!honest, "H-1: an alarm on R without a copy");
                self.reached.alarms = self.reached.alarms.saturating_add(1);
            }
            outbound::Action::Unusable => assert!(!honest, "H-2: unusable between honest sides"),
            outbound::Action::Ended { why } => self.ended(side, why),
            outbound::Action::ThroughAnother => self.reached.through_another = true,
            outbound::Action::Retrying { .. } => {}
            outbound::Action::Wake { at } => {
                if let Some(m) = self.machine(side) {
                    m.wake = Some(at);
                }
            }
        }
    }

    /// A session of `side` after its write of rule 3: the session machine
    /// of R on its connection, which R closes after a while.
    fn session(
        &mut self,
        side: Side,
        attempt: AttemptId,
        keys: &crate::keys::SessionKeys,
        payload: &RespPayload,
        leftover: &[u8],
    ) {
        if side == Side::R {
            self.reached.sessions = self.reached.sessions.saturating_add(1);
            if self.quiet_from.is_some() {
                self.reached.quiet_sessions = self.reached.quiet_sessions.saturating_add(1);
            }
            // H-6: an Init sent after T wrote a confirmation of the copy
            // never reaches a session.
            if let (Some(armed), Some(&sent)) = (self.need_r_at, self.r_init_at.get(&attempt)) {
                assert!(sent < armed, "H-6: the real R reached a session");
            }
        } else {
            self.copy_fps.push(*keys.fingerprint());
        }
        let Some(&conn) = self.by_attempt.get(&(side, attempt)) else {
            return;
        };
        let Some(p) = Params::from_handshake(Role::R, &request(), payload, false) else {
            return;
        };
        self.start_live(false, conn, side, p, keys);
        if !leftover.is_empty() {
            self.live_event(false, conn, &session::Event::Bytes(leftover));
        }
        let hold = 50 + self.ch.below64(3000);
        let epoch = self.side_epoch(side);
        self.at(hold, Ev::R(side, epoch, REv::CloseSession { conn }));
    }

    /// A gesture ended: H-2, then the person tries again a little later.
    fn ended(&mut self, side: Side, why: End) {
        if self.c.is_none() {
            assert!(
                !matches!(
                    why,
                    End::Refused | End::Alarm | End::Blocked | End::Unusable | End::BadRequest
                ),
                "H-2: {why:?}"
            );
        }
        let again = 3000 + self.ch.below64(20_000);
        let in_quiet_copy = side == Side::C && self.quiet_from.is_some();
        if !in_quiet_copy && why != End::Session {
            let epoch = self.side_epoch(side);
            self.at(again, Ev::R(side, epoch, REv::Gesture));
        }
    }

    fn send_to_t(&mut self, side: Side, attempt: AttemptId, bytes: &[u8]) {
        let d = self.delay();
        let Some(&conn) = self.by_attempt.get(&(side, attempt)) else {
            return;
        };
        let Some(l) = self.links.get_mut(&conn) else {
            return;
        };
        if !l.up {
            return;
        }
        let at = l.last_rt.max(self.now.saturating_add(d));
        l.last_rt = at;
        let t_epoch = self.t_epoch;
        let ev = if let Ok(h) = <[u8; HELLO_LEN]>::try_from(bytes) {
            TEv::Hello { conn, bytes: h }
        } else if let Ok(i) = <[u8; INIT_LEN]>::try_from(bytes) {
            if side == Side::R {
                self.r_init_at.insert(attempt, self.now);
                if self.need_r_at.is_some() {
                    self.reached.c2_checked = self.reached.c2_checked.saturating_add(1);
                }
            }
            TEv::Init {
                conn,
                bytes: alloc::boxed::Box::new(i),
            }
        } else {
            return;
        };
        self.seq = self.seq.wrapping_add(1);
        self.queue.insert((at, self.seq), Ev::T(t_epoch, ev));
    }

    fn r_close(&mut self, side: Side, attempt: AttemptId) {
        let Some(&conn) = self.by_attempt.get(&(side, attempt)) else {
            return;
        };
        let d = self.delay();
        if let Some(l) = self.links.get_mut(&conn)
            && l.up
        {
            l.up = false;
            let at = l.last_rt.max(self.now.saturating_add(d));
            l.last_rt = at;
            let t_epoch = self.t_epoch;
            self.seq = self.seq.wrapping_add(1);
            self.queue
                .insert((at, self.seq), Ev::T(t_epoch, TEv::PeerClosed { conn }));
        }
    }

    fn r_event(&mut self, side: Side, ev: REv) {
        match ev {
            REv::Gesture => {
                let e = outbound::Event::Gesture { request: request() };
                self.r_call(side, Some(&e));
            }
            REv::Found { attempt } => {
                self.r_call(
                    side,
                    Some(&outbound::Event::Found {
                        attempt,
                        addr: T_IP,
                    }),
                );
            }
            REv::NotFound { attempt } => {
                self.r_call(side, Some(&outbound::Event::NotFound { attempt }));
            }
            REv::Connected { attempt } => {
                self.r_call(side, Some(&outbound::Event::Connected { attempt }));
            }
            REv::ConnectFailed { attempt } => {
                self.r_call(side, Some(&outbound::Event::ConnectFailed { attempt }));
            }
            REv::Bytes { attempt, data } => {
                if let Some(conn) = self.live_conn(side, attempt) {
                    self.live_event(false, conn, &session::Event::Bytes(&data));
                } else {
                    self.r_call(
                        side,
                        Some(&outbound::Event::Bytes {
                            attempt,
                            data: &data,
                        }),
                    );
                }
            }
            REv::Closed { attempt } => {
                if let Some(conn) = self.live_conn(side, attempt) {
                    self.live_event(false, conn, &session::Event::PeerClosed);
                } else {
                    self.r_call(side, Some(&outbound::Event::Closed { attempt }));
                }
            }
            REv::CloseSession { conn } => {
                self.live_event(false, conn, &session::Event::Close(0));
            }
        }
    }

    /// The connection of a live session of `side` for `attempt`.
    fn live_conn(&self, side: Side, attempt: AttemptId) -> Option<ConnId> {
        let conn = *self.by_attempt.get(&(side, attempt))?;
        self.r_live
            .get(&conn)
            .is_some_and(|l| l.side == side)
            .then_some(conn)
    }

    // ----- disks ---------------------------------------------------------

    fn writer(&mut self, who: Who) -> Option<&mut Writer> {
        match who {
            Who::T => Some(&mut self.t_writer),
            Who::R(side) => self.machine(side).map(|m| &mut m.writer),
        }
    }

    fn start_write(&mut self, who: Who) {
        let now = self.now;
        let slow_pick = self.ch.below64(25) * 240;
        let fast_pick = self.ch.below64(20);
        let Some(w) = self.writer(who) else {
            return;
        };
        if w.current.is_some() || w.queue.is_empty() {
            return;
        }
        let writes = core::mem::take(&mut w.queue);
        let image = w
            .latest
            .as_ref()
            .map_or_else(|| w.disk.duplicate(), ChainRecord::duplicate);
        let ok = !w.fail_next;
        let dur = if w.slow_next {
            200 + slow_pick
        } else {
            1 + fast_pick
        };
        w.fail_next = false;
        w.slow_next = false;
        w.current = Some((writes, image, ok, now));
        let epoch = w.epoch;
        self.at(dur, Ev::Disk(who, epoch));
    }

    fn disk_done(&mut self, who: Who) {
        let now = self.now;
        let Some(w) = self.writer(who) else {
            return;
        };
        let Some((writes, image, ok, started)) = w.current.take() else {
            return;
        };
        let landed_confirmation = image.confirmation;
        if ok {
            w.disk = image;
        }
        if !ok {
            self.reached.failed_writes = self.reached.failed_writes.saturating_add(1);
        }
        match who {
            Who::T => {
                // H-6 is armed by what reached the disk of T.
                if ok && self.need_r_at.is_none() && self.copy_fps.contains(&landed_confirmation) {
                    self.need_r_at = Some(now);
                    self.reached.copy_confirmed = true;
                }
                for write in writes {
                    let e = ingress::Event::WriteDone {
                        write,
                        ok,
                        started,
                        ended: now,
                    };
                    self.t_call(Some(&e));
                }
            }
            Who::R(side) => {
                let cand_before = self.machine(side).map(|m| m.out.record().cand);
                for write in writes {
                    self.r_call(side, Some(&outbound::Event::WriteDone { write, ok }));
                }
                // H-3: after the write of rule 2 of the real R, the chains
                // are aligned.
                if side == Side::R
                    && self.c.is_none()
                    && ok
                    && cand_before.is_some_and(|c| c != self.r.out.record().cand)
                    && let Some(t) = self.t.record(0)
                {
                    let r = self.r.out.record();
                    assert!(
                        r.cur == t.cur && r.cand == t.cand,
                        "H-3: the chains are not aligned"
                    );
                }
            }
        }
        self.start_write(who);
    }

    // ----- faults ----------------------------------------------------------

    fn reset_some_link(&mut self) {
        let up: Vec<ConnId> = self
            .links
            .iter()
            .filter(|(_, l)| l.up)
            .map(|(&c, _)| c)
            .collect();
        let Some(conn) = self.ch.pick(&up) else {
            return;
        };
        self.reached.resets = self.reached.resets.saturating_add(1);
        self.reset(conn);
    }

    fn reset(&mut self, conn: ConnId) {
        let Some(l) = self.links.get_mut(&conn) else {
            return;
        };
        if !l.up {
            return;
        }
        l.up = false;
        let (side, attempt) = (l.side, l.attempt);
        let epoch = self.side_epoch(side);
        let t_epoch = self.t_epoch;
        self.at(1, Ev::R(side, epoch, REv::Closed { attempt }));
        self.at(1, Ev::T(t_epoch, TEv::PeerClosed { conn }));
    }

    fn crash_r(&mut self, side: Side) {
        let landed = self.ch.below(2) == 0;
        let again = 1000 + self.ch.below64(9000);
        let Some(m) = self.machine(side) else {
            return;
        };
        // The write in flight reached the disk or not; nothing else did.
        if let Some((_, image, ok, _)) = m.writer.current.take()
            && ok
            && landed
        {
            m.writer.disk = image;
        }
        m.writer.queue.clear();
        m.writer.latest = None;
        m.writer.epoch = m.writer.epoch.wrapping_add(1);
        m.out = Outbound::new(0, m.writer.disk.duplicate());
        m.epoch = m.epoch.wrapping_add(1);
        m.wake = None;
        let epoch = m.epoch;
        self.r_live.retain(|_, l| l.side != side);
        let conns: Vec<ConnId> = self
            .links
            .iter()
            .filter(|(_, l)| l.up && l.side == side)
            .map(|(&c, _)| c)
            .collect();
        for conn in conns {
            if let Some(l) = self.links.get_mut(&conn) {
                l.up = false;
            }
            let t_epoch = self.t_epoch;
            self.at(1, Ev::T(t_epoch, TEv::PeerClosed { conn }));
        }
        self.reached.crashes = self.reached.crashes.saturating_add(1);
        self.at(again, Ev::R(side, epoch, REv::Gesture));
    }

    fn crash_t(&mut self) -> Result<(), Error> {
        let landed = self.ch.below(2) == 0;
        if let Some((_, image, ok, _)) = self.t_writer.current.take()
            && ok
            && landed
        {
            self.t_writer.disk = image;
        }
        self.t_writer.queue.clear();
        self.t_writer.latest = None;
        self.t_writer.epoch = self.t_writer.epoch.wrapping_add(1);
        let chain = AnsweredChain {
            pair: 0,
            statics: self.statics_t,
            keys: PairKeys::derive(&self.b, 0)?,
            record: self.t_writer.disk.duplicate(),
            guest: false,
        };
        let mac1: Vec<(Mac1Key, u64)> = Mac1Key::incoming(&self.b, 0)?.into_iter().collect();
        self.t = Ingress::new(self.limits, alloc::vec![chain], mac1, self.now)?;
        self.t_epoch = self.t_epoch.wrapping_add(1);
        self.t_wake = None;
        self.t_live.clear();
        let conns: Vec<(ConnId, Side, AttemptId)> = self
            .links
            .iter()
            .filter(|(_, l)| l.up)
            .map(|(&c, l)| (c, l.side, l.attempt))
            .collect();
        for (conn, side, attempt) in conns {
            if let Some(l) = self.links.get_mut(&conn) {
                l.up = false;
            }
            let epoch = self.side_epoch(side);
            self.at(1, Ev::R(side, epoch, REv::Closed { attempt }));
        }
        self.reached.crashes = self.reached.crashes.saturating_add(1);
        Ok(())
    }

    // ----- the clock -------------------------------------------------------

    fn next_instant(&self) -> Option<u64> {
        let q = self.queue.keys().next().map(|k| k.0);
        let wakes = [
            q,
            self.t_wake,
            self.r.wake,
            self.c.as_ref().and_then(|m| m.wake),
            self.t_live.values().filter_map(|l| l.wake).min(),
            self.r_live.values().filter_map(|l| l.wake).min(),
        ];
        wakes.into_iter().flatten().min()
    }

    /// One instant: every event due, then the machines whose wake is due.
    fn step(&mut self) -> bool {
        let Some(at) = self.next_instant() else {
            return false;
        };
        self.now = self.now.max(at);
        while let Some((&key, _)) = self.queue.iter().next() {
            if key.0 > self.now {
                break;
            }
            let Some(ev) = self.queue.remove(&key) else {
                break;
            };
            self.deliver(ev);
        }
        if self.t_wake.is_some_and(|w| w <= self.now) {
            self.t_wake = None;
            self.t_call(None);
        }
        if self.r.wake.is_some_and(|w| w <= self.now) {
            self.r.wake = None;
            self.r_call(Side::R, None);
        }
        if self
            .c
            .as_ref()
            .is_some_and(|m| m.wake.is_some_and(|w| w <= self.now))
        {
            if let Some(m) = self.c.as_mut() {
                m.wake = None;
            }
            self.r_call(Side::C, None);
        }
        let now = self.now;
        let due_t: Vec<ConnId> = self
            .t_live
            .iter()
            .filter(|(_, l)| l.wake.is_some_and(|w| w <= now))
            .map(|(&c, _)| c)
            .collect();
        for conn in due_t {
            self.live_poll(true, conn);
        }
        let due_r: Vec<ConnId> = self
            .r_live
            .iter()
            .filter(|(_, l)| l.wake.is_some_and(|w| w <= now))
            .map(|(&c, _)| c)
            .collect();
        for conn in due_r {
            self.live_poll(false, conn);
        }
        true
    }

    fn deliver(&mut self, ev: Ev) {
        match ev {
            Ev::T(epoch, e) => {
                if epoch == self.t_epoch {
                    self.t_event(e);
                }
            }
            Ev::R(side, epoch, e) => {
                if epoch == self.side_epoch(side) {
                    self.r_event(side, e);
                }
            }
            Ev::Disk(who, epoch) => {
                if self.writer(who).is_some_and(|w| w.epoch == epoch) {
                    self.disk_done(who);
                }
            }
        }
    }

    fn run_for(&mut self, ms: u64) {
        let until = self.now.saturating_add(ms);
        let mut guard = 0u32;
        while self.next_instant().is_some_and(|t| t <= until) && guard < 200_000 {
            guard = guard.saturating_add(1);
            if !self.step() {
                break;
            }
        }
        self.now = self.now.max(until);
    }

    fn fault(&mut self) -> Result<(), Error> {
        match self.ch.below(40) {
            0..=23 => {
                let _ = self.step();
            }
            24..=26 => self.reset_some_link(),
            27 => self.crash_r(Side::R),
            28 => self.crash_t()?,
            29 | 30 => {
                let who = [Who::T, Who::R(Side::R)];
                if let Some(w) = self.ch.pick(&who).and_then(|w| self.writer(w)) {
                    w.fail_next = true;
                }
            }
            31 | 32 => {
                let who = [Who::T, Who::R(Side::R)];
                if let Some(w) = self.ch.pick(&who).and_then(|w| self.writer(w)) {
                    w.slow_next = true;
                }
            }
            33 => {
                if self.c.is_some() {
                    self.crash_r(Side::C);
                }
            }
            _ => {
                let ms = 100 + self.ch.below64(30) * 100;
                self.run_for(ms);
            }
        }
        Ok(())
    }
}

/// Run the stream and return what it reached.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
#[must_use]
pub fn run(data: &[u8]) -> PairReached {
    let sim = Sim::new(data);
    assert!(sim.is_ok(), "the two devices and the machines are built");
    let Ok(mut sim) = sim else {
        return PairReached::default();
    };
    let mut steps = 0;
    while sim.ch.left() && steps < STEPS {
        assert!(sim.fault().is_ok(), "a crash of T restarts it");
        steps += 1;
    }
    // The quiet phase: no more faults, the writes that were to fail
    // succeed, a gesture of R.
    sim.faults = false;
    sim.t_writer.fail_next = false;
    sim.r.writer.fail_next = false;
    sim.quiet_from = Some(sim.now);
    let epoch = sim.r.epoch;
    sim.at(1000, Ev::R(Side::R, epoch, REv::Gesture));
    let end = sim.now.saturating_add(QUIET_MS);
    while sim.now < end && sim.reached.quiet_sessions == 0 {
        if !sim.step() {
            break;
        }
    }
    assert!(
        !sim.reached.through_another,
        "H-5: T reached through another device"
    );
    if !sim.reached.copy {
        assert!(
            sim.reached.quiet_sessions > 0,
            "H-4: no session after the faults"
        );
    }
    sim.reached
}

/// The fuzz target.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn pair(data: &[u8]) {
    let _ = run(data);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    extern crate std;

    use alloc::vec::Vec;

    use super::{PairReached, run};
    use wfas3_sys::tp;

    fn stream(i: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut d = [0u8; 32];
        tp::sha256(&[b"pair".as_slice(), &i.to_be_bytes()].concat(), &mut d).unwrap();
        let len = 32 + usize::from(u16::from_be_bytes([d[0], d[1]]) % 400);
        let mut j = 0u32;
        while out.len() < len {
            let mut m = [0u8; 12];
            m[..4].copy_from_slice(b"pair");
            m[4..8].copy_from_slice(&i.to_be_bytes());
            m[8..].copy_from_slice(&j.to_be_bytes());
            tp::sha256(&m, &mut d).unwrap();
            out.extend_from_slice(&d);
            j += 1;
        }
        out.truncate(len);
        out
    }

    /// A finding of the fuzzer: the first record of a
    /// session of the real R, late behind a slow write of R, reached T after
    /// T had confirmed a more recent session of the copy, and took its place
    /// as the confirmation; the real R then reached a session (H-6).
    /// Section 11.3 closes it.
    #[test]
    fn the_late_first_record_of_an_older_session() {
        let hex = [
            "18001c1d1f012705001c1dff00000046ffff201b0201fc0018001b00231c1d00",
            "1f013f27012705003f18003f1b001c21001f002709001800210000270900210d",
            "001f01270005",
        ]
        .concat();
        let data: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let r = run(&data);
        assert!(r.copy_confirmed && r.c2_checked > 0, "{r:?}");
    }

    #[test]
    fn deterministic_pair_streams() {
        let mut all = PairReached::default();
        let mut copies = 0;
        let mut armed = 0;
        for i in 0..120 {
            let r = run(&stream(i));
            all.sessions += r.sessions;
            all.quiet_sessions += r.quiet_sessions;
            all.resets += r.resets;
            all.crashes += r.crashes;
            all.failed_writes += r.failed_writes;
            all.sixes += r.sixes;
            all.alarms += r.alarms;
            all.alarms_t += r.alarms_t;
            all.t_confirms += r.t_confirms;
            all.r_confirms += r.r_confirms;
            all.c2_checked += r.c2_checked;
            copies += u32::from(r.copy);
            armed += u32::from(r.copy_confirmed);
        }
        assert!(all.quiet_sessions >= 80, "{all:?}");
        assert!(
            all.resets > 20 && all.crashes > 20 && all.failed_writes > 10,
            "{all:?}"
        );
        assert!(copies > 10, "{copies}");
        // Rule 6 on both sides, and H-6 armed and checked.
        assert!(all.t_confirms > 50 && all.r_confirms > 50, "{all:?}");
        assert!(armed > 3 && all.c2_checked > 5, "{armed} {all:?}");
        // With the copy the alarm comes, on both sides.
        assert!(all.alarms > 0 && all.alarms_t > 0, "{all:?}");
    }
}
