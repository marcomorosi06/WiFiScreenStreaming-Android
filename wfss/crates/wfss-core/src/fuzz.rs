// Entry point of the fuzz target of the connection machine of T
// (fuzz/fuzz_targets/ingress.rs). The bytes are a stream of choices that
// drive one whole ingress: two devices of WFAS v3 share a pair; R builds
// real Hellos and Inits with the functions of the core, and also changed
// ones (one bit flipped), repeats, old and far counters; connections arrive
// from local and foreign addresses, send extra bytes, close; writes end in
// any order, succeed or fail; the clock moves by small and large steps,
// with or without a call at every instant the machine asked for. After
// every call these properties must hold:
//
//   P-1  nothing for a connection after its Close or its Session, nothing
//        for a connection that never arrived, at most one Close each;
//   P-2  a Challenge never before the arrival of its Hello + 10 ms;
//   P-3  at most one advancing write pending (the holder keeps the chain
//        until its write ends);
//   P-4  a Resp with an outcome from 0 to 4 leaves only in the call that
//        handled a write that succeeded;
//   P-5  the images of the record and the record of the state never lower
//        the maximum of the Hello counter and never unblock the chain;
//   P-6  every Resp and every Refuse to an Init of R verifies on R, and the
//        session keys of the two sides are the same;
//   P-7  a changed Init gets neither a Resp nor a Refuse, and a changed
//        Hello no Challenge;
//   P-8  the instant asked with `Action::Wake` is after the call.
//
// Behind the feature `fuzz-api` (and in the tests of the crate): never part
// of a build of the library. It builds the pair record of WFAS v3 as the
// boundary tests of wfas3-sys do; WFSS itself never reads those records.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Fuzz entry point of the connection machine. Not part of the API of the
//! protocol.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use wfas3_sys::consts::{DEVICE_RECORD_LEN, PAIR_RECORD_LEN, SEED_LEN};
use wfas3_sys::{Device, tp};
use wfss_wire::chain::ChainRecord;
use wfss_wire::hs::{
    Challenge, Flows, Hello, INIT_LEN, InitPayload, Outcome, Refuse, Resp, RespPayload, Session,
    prologue,
};

use crate::Error;
use crate::addr::Ip;
use crate::consts::CHALLENGE_DELAY_MS;
use crate::handshake::{InitInput, Initiator};
use crate::ingress::{Action, Admission, AnsweredChain, Ctx, Event, Ingress, Limits};
use crate::keys::{Mac1Key, PairInfo, PairKeys, Statics, psk0};
use crate::messages::{build_hello, refuse_ok};
use crate::openings::ConnId;
use crate::rng::Rng;

const R_IP: Ip = Ip::V4([192, 168, 1, 10]);
const T_IP: Ip = Ip::V4([192, 168, 1, 2]);
const T_IP6: Ip = Ip::V6([0xFE, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
const PEERS: [Ip; 6] = [
    R_IP,
    Ip::V4([192, 168, 1, 11]),
    Ip::V4([192, 168, 1, 12]),
    Ip::V4([10, 0, 0, 5]),
    Ip::V4([8, 8, 8, 8]),
    Ip::V6([0xFE, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10]),
];
/// At most this many choices per stream.
const STEPS: usize = 256;

/// SHA-256(seed || u64 counter) blocks: deterministic, so a stream always
/// drives the same run. Never a random source of the protocol.
pub(crate) struct Det {
    seed: [u8; 32],
    counter: u64,
    buf: [u8; 32],
    used: usize,
}

impl Det {
    pub(crate) fn new(label: &[u8]) -> Result<Self, Error> {
        let mut seed = [0u8; 32];
        tp::sha256(label, &mut seed)?;
        Ok(Self {
            seed,
            counter: 0,
            buf: [0; 32],
            used: 32,
        })
    }
}

impl Rng for Det {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), Error> {
        for b in out {
            if self.used >= 32 {
                let mut m = [0u8; 40];
                let (s, c) = m.split_at_mut(32);
                s.copy_from_slice(&self.seed);
                c.copy_from_slice(&self.counter.to_be_bytes());
                tp::sha256(&m, &mut self.buf)?;
                self.counter = self.counter.wrapping_add(1);
                self.used = 0;
            }
            *b = self.buf.get(self.used).copied().unwrap_or(0);
            self.used = self.used.saturating_add(1);
        }
        Ok(())
    }
}

/// The stream of choices; zeros once it is over.
pub(crate) struct Choices<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) at: usize,
}

impl Choices<'_> {
    pub(crate) fn left(&self) -> bool {
        self.at < self.data.len()
    }

    pub(crate) fn byte(&mut self) -> u8 {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at = self.at.saturating_add(1);
        b
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        usize::from(self.byte()) % n.max(1)
    }

    pub(crate) fn below64(&mut self, n: u64) -> u64 {
        u64::from(self.byte()) % n.max(1)
    }

    pub(crate) fn pick<T: Copy>(&mut self, v: &[T]) -> Option<T> {
        if v.is_empty() {
            None
        } else {
            let i = self.below(v.len());
            v.get(i).copied()
        }
    }
}

fn put(r: &mut [u8], at: usize, src: &[u8]) {
    if let Some(d) = at.checked_add(src.len()).and_then(|end| r.get_mut(at..end)) {
        d.copy_from_slice(src);
    }
}

/// The pair record of WFAS v3 as the boundary tests of wfas3-sys build it.
fn pair_record(
    own_priv: &[u8; 32],
    peer_pub: &[u8; 32],
    peer_entry: &[u8],
    own_entry: &[u8],
) -> [u8; PAIR_RECORD_LEN] {
    let mut r = [0u8; PAIR_RECORD_LEN];
    put(&mut r, 0, &[1]);
    put(&mut r, 2, &[1]);
    put(&mut r, 4, own_priv);
    put(&mut r, 36, peer_pub);
    put(&mut r, 68, &[0x33; 32]);
    put(&mut r, 100, &[0x44; 32]);
    put(&mut r, 196, peer_entry.get(..32).unwrap_or(&[]));
    put(&mut r, 228, own_entry.get(..32).unwrap_or(&[]));
    put(&mut r, 284, &[0x55; 16]);
    put(&mut r, 308, &[0x55; 16]);
    r
}

/// Device R and device T sharing pair slot 0.
pub(crate) fn devices() -> Result<(Device, Device), Error> {
    wfas3_sys::selftest()?;
    let mut a = Device::new()?;
    let mut b = Device::new()?;
    let mut rec_a = [0u8; DEVICE_RECORD_LEN];
    let mut rec_b = [0u8; DEVICE_RECORD_LEN];
    a.init(&[1u8; SEED_LEN], &mut rec_a, false, 1_000_000)?;
    b.init(&[2u8; SEED_LEN], &mut rec_b, false, 1_000_000)?;
    let (priv_a, priv_b) = ([0x11u8; 32], [0x22u8; 32]);
    let (mut pub_a, mut pub_b) = ([0u8; 32], [0u8; 32]);
    tp::x25519_public(&priv_a, &mut pub_a);
    tp::x25519_public(&priv_b, &mut pub_b);
    a.pair_import(0, &pair_record(&priv_a, &pub_b, &rec_b, &rec_a))?;
    b.pair_import(0, &pair_record(&priv_b, &pub_a, &rec_a, &rec_b))?;
    Ok((a, b))
}

/// The decision of the application, from the stream: every outcome, the
/// two outcomes that are not its own (5 and 6), and sessions with the
/// wrong outcomes; the machine must turn them into payloads R reads.
struct Admit(u8);

impl Admission for Admit {
    fn decide(&mut self, _chain: usize, _guest: bool, asked: &InitPayload) -> RespPayload {
        let outcome = match self.0 % 8 {
            0 | 1 => Outcome::Accepted,
            2 => Outcome::Busy,
            3 => Outcome::NotAllowed,
            4 => Outcome::NothingInCommon,
            5 => Outcome::Waiting,
            6 => Outcome::Suspect,
            _ => Outcome::ChainBusy,
        };
        let right = matches!(outcome, Outcome::Accepted | Outcome::Waiting);
        let wrong = self.0 & 0xE0 == 0xE0;
        let session = (right != wrong).then_some(Session {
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
        });
        RespPayload {
            outcome,
            session,
            confirmation: [0; 16],
            t_max: 0,
        }
    }
}

/// What the driver knows of one connection.
#[derive(Default)]
struct Seen {
    hello_at: Option<u64>,
    hello: Option<Hello>,
    changed: bool,
    challenge: Option<[u8; 32]>,
    init_sent: bool,
    init: Option<Initiator>,
    fingerprint: Option<[u8; 16]>,
    done: bool,
}

/// What a run reached, for the coverage check of the unit test.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reached {
    /// Challenges sent.
    pub challenges: u32,
    /// Sessions.
    pub sessions: u32,
    /// Resps with outcome 6.
    pub sixes: u32,
    /// Refuses.
    pub refuses: u32,
    /// Alarms.
    pub alarms: u32,
    /// Writes that failed.
    pub failed_writes: u32,
}

struct Run<'a> {
    ch: Choices<'a>,
    r: Device,
    t: Device,
    r_keys: PairKeys,
    r_mac1: Mac1Key,
    r_st: Statics,
    ingress: Ingress,
    r_rng: Det,
    t_rng: Det,
    admit: u8,
    now: u64,
    wake: Option<u64>,
    next_conn: ConnId,
    seen: BTreeMap<ConnId, Seen>,
    sent: Vec<u64>,
    r_n: u64,
    writes: BTreeMap<u64, (bool, u64)>,
    image_max: u64,
    image_blocked: bool,
    state_max: u64,
    state_blocked: bool,
    /// A slow disk: a write ends at one choice in four only.
    slow_disk: bool,
    reached: Reached,
}

/// The connection an action names: it arrived, and it neither closed nor
/// became a session (P-1).
fn live(seen: &mut BTreeMap<ConnId, Seen>, conn: ConnId) -> &mut Seen {
    let s = seen.get_mut(&conn);
    assert!(
        s.is_some(),
        "P-1: an action for a connection that never arrived"
    );
    let Some(s) = s else {
        unreachable!();
    };
    assert!(!s.done, "P-1: an action after the Close or the Session");
    s
}

impl<'a> Run<'a> {
    fn new(data: &'a [u8]) -> Result<Self, Error> {
        let mut ch = Choices { data, at: 0 };
        let (r, t) = devices()?;
        let r_keys = PairKeys::derive(&r, 0)?;
        let r_mac1 = Mac1Key::out(&r, 0)?;
        let r_st = PairInfo::read(&r, 0)?.opens();
        let t_st = PairInfo::read(&t, 0)?.answers();
        let p0 = psk0(&t, 0, &t_st)?;
        let mut record = ChainRecord::new(p0.expose())?;
        let start_max = ch.pick(&[0u64, 0, 40, 1 << 30]).unwrap_or(0);
        record.hello_counter = start_max;
        record.blocked = ch.below(16) == 0;
        let chain = AnsweredChain {
            pair: 0,
            statics: t_st,
            keys: PairKeys::derive(&t, 0)?,
            record,
            guest: ch.below(4) == 0,
        };
        let limits = if ch.below(4) == 0 {
            Limits {
                mac1_rate: 40,
                tag_rate: 40,
                slow_rate: 40,
                handshake_rate: 2,
                queue: 4,
                slots: 256,
            }
        } else {
            Limits {
                mac1_rate: 20_000,
                tag_rate: 20_000,
                slow_rate: 20_000,
                handshake_rate: 100,
                queue: 4096,
                slots: 256,
            }
        };
        let slow_disk = ch.below(3) == 0;
        let mac1 = Mac1Key::incoming(&t, 0)?.into_iter().collect();
        let now = 10_000;
        let ingress = Ingress::new(limits, alloc::vec![chain], mac1, now)?;
        Ok(Self {
            ch,
            r,
            t,
            r_keys,
            r_mac1,
            r_st,
            ingress,
            r_rng: Det::new(b"wfss fuzz R")?,
            t_rng: Det::new(b"wfss fuzz T")?,
            admit: 0,
            now,
            wake: None,
            next_conn: 1,
            seen: BTreeMap::new(),
            sent: Vec::new(),
            r_n: start_max,
            writes: BTreeMap::new(),
            image_max: start_max,
            image_blocked: false,
            state_max: start_max,
            state_blocked: false,
            slow_disk,
            reached: Reached::default(),
        })
    }

    fn call(&mut self, ev: Option<&Event<'_>>, write_ok: bool) {
        let mut admit = Admit(self.admit);
        let mut cx = Ctx {
            dev: &self.t,
            rng: &mut self.t_rng,
            admission: &mut admit,
            raw: self.now,
            boot: self.now,
        };
        let out = match ev {
            Some(e) => self.ingress.handle(&mut cx, e),
            None => self.ingress.poll(&mut cx),
        };
        self.check(out, write_ok);
    }

    fn check(&mut self, out: Vec<Action>, write_ok: bool) {
        self.wake = None;
        for a in out {
            match a {
                Action::Challenge { conn, bytes } => {
                    let now = self.now;
                    let s = live(&mut self.seen, conn);
                    let at = s.hello_at.unwrap_or(u64::MAX);
                    assert!(now >= at.saturating_add(CHALLENGE_DELAY_MS), "P-2");
                    assert!(!s.changed, "P-7: a changed Hello got a Challenge");
                    s.challenge = Challenge::parse(&bytes).ok().map(|c| c.challenge);
                    self.reached.challenges = self.reached.challenges.saturating_add(1);
                }
                Action::Close { conn, .. } => live(&mut self.seen, conn).done = true,
                Action::Write {
                    write,
                    record,
                    advancing,
                    ..
                } => {
                    if advancing {
                        assert!(!self.writes.values().any(|w| w.0), "P-3");
                    }
                    self.writes.insert(write, (advancing, self.now));
                    self.image(&record);
                }
                Action::Dirty { record, .. } => self.image(&record),
                Action::Refuse { conn, bytes } => {
                    let s = live(&mut self.seen, conn);
                    assert!(!s.changed, "P-7: a changed Init got a Refuse");
                    if let (Some(init), Some(ch), Some(h)) = (s.init.take(), s.challenge, &s.hello)
                    {
                        let prol = prologue(&h.nonce_r(), &ch);
                        let ok = Refuse::parse(&bytes).ok().map(|r| {
                            refuse_ok(&self.r_keys, &self.r_st, &prol, init.init_bytes(), &r)
                        });
                        assert!(
                            matches!(ok, Some(Ok(true))),
                            "P-6: the Refuse verifies on R"
                        );
                    }
                    self.reached.refuses = self.reached.refuses.saturating_add(1);
                }
                Action::Resp {
                    conn,
                    bytes,
                    outcome,
                } => {
                    let s = live(&mut self.seen, conn);
                    assert!(!s.changed, "P-7: a changed Init got a Resp");
                    if outcome.to_byte() <= 4 {
                        assert!(write_ok, "P-4: a Resp before its write");
                    }
                    if let Some(init) = s.init.take() {
                        let done = Resp::parse(&bytes)
                            .map_err(Error::Format)
                            .and_then(|r| init.finish(&self.r, 0, &self.r_keys, &r));
                        assert!(done.is_ok(), "P-6: the Resp verifies on R");
                        if let Ok(d) = done {
                            assert!(d.payload.outcome == outcome, "P-6: the outcome");
                            s.fingerprint = Some(*d.keys.fingerprint());
                        }
                    }
                    if outcome == Outcome::ChainBusy {
                        self.reached.sixes = self.reached.sixes.saturating_add(1);
                    }
                }
                Action::Session { conn, keys, .. } => {
                    let s = live(&mut self.seen, conn);
                    assert!(
                        s.fingerprint.is_none_or(|f| f == *keys.fingerprint()),
                        "P-6: the session keys"
                    );
                    s.done = true;
                    self.reached.sessions = self.reached.sessions.saturating_add(1);
                }
                Action::Alarm { .. } => self.reached.alarms = self.reached.alarms.saturating_add(1),
                Action::Wake { at } => {
                    assert!(at > self.now, "P-8");
                    self.wake = Some(at);
                }
            }
        }
        if let Some(r) = self.ingress.record(0) {
            assert!(
                r.hello_counter >= self.state_max,
                "P-5: the maximum of the state"
            );
            assert!(r.blocked || !self.state_blocked, "P-5: the state unblocked");
            self.state_max = r.hello_counter;
            self.state_blocked |= r.blocked;
        }
    }

    fn image(&mut self, record: &ChainRecord) {
        assert!(
            record.hello_counter >= self.image_max,
            "P-5: the maximum of an image"
        );
        assert!(
            record.blocked || !self.image_blocked,
            "P-5: an image unblocked"
        );
        self.image_max = record.hello_counter;
        self.image_blocked |= record.blocked;
    }

    fn live_ids(&self) -> Vec<ConnId> {
        self.seen
            .iter()
            .filter(|(_, s)| !s.done)
            .map(|(&id, _)| id)
            .collect()
    }

    fn arrive(&mut self) {
        let ids = self.live_ids();
        let again = self.ch.below(8) == 0;
        let conn = if let (true, Some(id)) = (again, self.ch.pick(&ids)) {
            id
        } else {
            let id = self.next_conn;
            self.next_conn = self.next_conn.saturating_add(1);
            id
        };
        let peer = self.ch.pick(&PEERS).unwrap_or(R_IP);
        let local = if matches!(peer, Ip::V6(_)) {
            T_IP6
        } else {
            T_IP
        };
        let interface_ok = self.ch.below(16) != 0;
        self.seen.entry(conn).or_default();
        let ev = Event::Arrive {
            conn,
            peer,
            local,
            local_port: 14114,
            interface_ok,
            at: self.now,
        };
        self.call(Some(&ev), false);
    }

    fn counter(&mut self) -> u64 {
        match self.ch.below(6) {
            0 | 1 => {
                let step = 1 + self.ch.below64(3);
                self.r_n = self.r_n.saturating_add(step);
                self.r_n
            }
            2 => self.ch.pick(&self.sent.clone()).unwrap_or(1),
            3 => 1 + self.ch.below64(8),
            4 => self.r_n.saturating_add((1 << 24) + 1),
            _ => self.r_n.saturating_add(2 + self.ch.below64(40)),
        }
    }

    fn hello(&mut self, changed: bool) {
        let ids: Vec<ConnId> = self
            .seen
            .iter()
            .filter(|(_, s)| !s.done && s.hello_at.is_none())
            .map(|(&id, _)| id)
            .collect();
        let Some(conn) = self.ch.pick(&ids) else {
            return;
        };
        let n = self.counter();
        let mut random = [0u8; 8];
        if self.r_rng.fill(&mut random).is_err() {
            return;
        }
        let Ok(h) = build_hello(&self.r_keys, &self.r_mac1, &self.r_st, n, &random) else {
            return;
        };
        let mut bytes = h.to_bytes();
        if changed {
            let bit = self.ch.below(bytes.len().saturating_mul(8));
            if let Some(b) = bytes.get_mut(bit / 8) {
                *b ^= 1 << (bit % 8);
            }
        } else {
            self.sent.push(n);
        }
        if let Some(s) = self.seen.get_mut(&conn) {
            s.hello_at = Some(self.now);
            s.hello = Some(h);
            s.changed = changed;
        }
        let ev = Event::Hello {
            conn,
            bytes: &bytes,
            at: self.now,
        };
        self.call(Some(&ev), false);
    }

    fn init(&mut self, changed: bool) {
        let ids: Vec<ConnId> = self
            .seen
            .iter()
            .filter(|(_, s)| !s.done && s.challenge.is_some() && !s.init_sent)
            .map(|(&id, _)| id)
            .collect();
        let Some(conn) = self.ch.pick(&ids) else {
            return;
        };
        let Some((h, ch)) = self
            .seen
            .get(&conn)
            .and_then(|s| s.hello.as_ref().zip(s.challenge))
        else {
            return;
        };
        let prol = prologue(&h.nonce_r(), &ch);
        let mut psk = [0u8; 32];
        let rec = self.ingress.record(0);
        match self.ch.below(8) {
            0..=2 => psk = rec.map_or(psk, |r| r.cand),
            3..=5 => psk = rec.map_or(psk, |r| r.cur),
            _ => {
                if self.r_rng.fill(&mut psk).is_err() {
                    return;
                }
            }
        }
        let payload = InitPayload {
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
        };
        let input = InitInput {
            pair: 0,
            statics: self.r_st,
            prologue: &prol,
            psk: &psk,
            payload: &payload,
            keys: &self.r_keys,
            mac1: &self.r_mac1,
        };
        let Ok((msg, state)) = Initiator::start(&self.r, &input, &mut self.r_rng) else {
            return;
        };
        let mut bytes: [u8; INIT_LEN] = msg.to_bytes();
        if changed {
            let bit = self.ch.below(256).saturating_mul(43) % (INIT_LEN * 8);
            if let Some(b) = bytes.get_mut(bit / 8) {
                *b ^= 1 << (bit % 8);
            }
        }
        if let Some(s) = self.seen.get_mut(&conn) {
            s.init_sent = true;
            s.changed |= changed;
            s.init = (!changed).then_some(state);
        }
        self.admit = self.ch.byte();
        let ev = Event::Init {
            conn,
            bytes: &bytes,
            at: self.now,
        };
        self.call(Some(&ev), false);
    }

    fn some_conn(&mut self) -> ConnId {
        let ids = self.live_ids();
        if self.ch.below(8) == 0 {
            // A number the machine does not know.
            self.next_conn.saturating_add(1000)
        } else {
            self.ch.pick(&ids).unwrap_or(0)
        }
    }

    fn write_done(&mut self) {
        if self.slow_disk && self.ch.below(4) != 0 {
            return;
        }
        let ids: Vec<u64> = self.writes.keys().copied().collect();
        let Some(write) = self.ch.pick(&ids) else {
            return;
        };
        let Some((_, started)) = self.writes.remove(&write) else {
            return;
        };
        let ok = self.ch.below(4) != 0;
        if !ok {
            self.reached.failed_writes = self.reached.failed_writes.saturating_add(1);
        }
        let ev = Event::WriteDone {
            write,
            ok,
            started,
            ended: self.now,
        };
        self.call(Some(&ev), ok);
    }

    /// The clock moves to `target`; with `every`, the machine is called at
    /// every instant it asked for on the way.
    fn advance(&mut self, target: u64, every: bool) {
        if every {
            let mut guard = 0u32;
            while let Some(w) = self.wake {
                if w > target || guard > 10_000 {
                    break;
                }
                guard = guard.saturating_add(1);
                self.now = self.now.max(w);
                self.call(None, false);
            }
        }
        self.now = self.now.max(target);
        self.call(None, false);
    }

    fn step(&mut self) {
        match self.ch.below(16) {
            0 | 1 => self.arrive(),
            2 | 3 => self.hello(false),
            4 => self.hello(true),
            5 | 6 => self.init(false),
            7 => self.init(true),
            8 => {
                let conn = self.some_conn();
                self.call(Some(&Event::Extra { conn, at: self.now }), false);
            }
            9 => {
                let conn = self.some_conn();
                self.call(Some(&Event::PeerClosed { conn }), false);
            }
            10 | 11 => self.write_done(),
            12 => {
                let conn = self.some_conn();
                let bye6 = self.ch.below(2) == 0;
                self.call(Some(&Event::FirstRecord { conn, bye6 }), false);
            }
            13 | 14 => {
                let dt = 1 + self.ch.below64(40);
                self.advance(self.now.saturating_add(dt), true);
            }
            _ => {
                let dt = 100 * (1 + self.ch.below64(40));
                let every = self.ch.below(2) == 0;
                self.advance(self.now.saturating_add(dt), every);
            }
        }
    }
}

/// Run the stream and return what it reached.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
#[must_use]
pub fn run(data: &[u8]) -> Reached {
    let r = Run::new(data);
    assert!(r.is_ok(), "the two devices and the ingress are built");
    let Ok(mut r) = r else {
        return Reached::default();
    };
    let mut steps = 0;
    while r.ch.left() && steps < STEPS {
        r.step();
        steps += 1;
    }
    // The end: every write ends, then 70 s pass.
    let pending: Vec<u64> = r.writes.keys().copied().collect();
    for write in pending {
        if r.writes.remove(&write).is_some() {
            let ev = Event::WriteDone {
                write,
                ok: true,
                started: r.now,
                ended: r.now,
            };
            r.call(Some(&ev), true);
        }
    }
    let end = r.now.saturating_add(70_000);
    r.advance(end, true);
    r.reached
}

/// The fuzz target.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn ingress(data: &[u8]) {
    let _ = run(data);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    extern crate std;

    use alloc::vec::Vec;

    use super::{Reached, run};
    use wfas3_sys::tp;

    /// Stream `i`: SHA-256 blocks, from 64 to 1024 bytes.
    fn stream(i: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut d = [0u8; 32];
        tp::sha256(&i.to_be_bytes(), &mut d).unwrap();
        let len = 64 + usize::from(u16::from_be_bytes([d[0], d[1]]) % 961);
        let mut j = 0u32;
        while out.len() < len {
            let mut m = [0u8; 8];
            m[..4].copy_from_slice(&i.to_be_bytes());
            m[4..].copy_from_slice(&j.to_be_bytes());
            tp::sha256(&m, &mut d).unwrap();
            out.extend_from_slice(&d);
            j += 1;
        }
        out.truncate(len);
        out
    }

    /// The seeds of `tools/fuzz_seeds.py`: the setup (maximum 0, not blocked,
    /// not a guest, large caps, no slow disk), an arrival from R, a Hello
    /// with counter 1, 20 ms, an Init with cur (`psk0`) answered with
    /// outcome 0, its write ending well; then the same with a psk that is
    /// neither cur nor cand.
    const HAPPY: [u8; 22] = [
        0, 1, 1, 1, 1, 0, 1, 0, 1, 2, 0, 0, 0, 13, 19, 5, 0, 3, 0, 10, 0, 1,
    ];
    const WRONG_PSK: [u8; 22] = [
        0, 1, 1, 1, 1, 0, 1, 0, 1, 2, 0, 0, 0, 13, 19, 5, 0, 6, 0, 10, 0, 1,
    ];

    #[test]
    fn the_seeds_reach_their_paths() {
        let r = run(&HAPPY);
        assert_eq!((r.challenges, r.sessions, r.refuses), (1, 1, 0), "{r:?}");
        let r = run(&WRONG_PSK);
        assert_eq!((r.challenges, r.sessions, r.refuses), (1, 0, 1), "{r:?}");
    }

    #[test]
    fn deterministic_streams() {
        let mut all = Reached::default();
        for i in 0..240 {
            let r = run(&stream(i));
            all.challenges += r.challenges;
            all.sessions += r.sessions;
            all.sixes += r.sixes;
            all.refuses += r.refuses;
            all.alarms += r.alarms;
            all.failed_writes += r.failed_writes;
        }
        // The streams reach every part of the machine.
        assert!(all.challenges > 100, "{all:?}");
        assert!(all.sessions > 5, "{all:?}");
        assert!(all.sixes > 0, "{all:?}");
        assert!(all.refuses > 5, "{all:?}");
        assert!(all.alarms > 0, "{all:?}");
        assert!(all.failed_writes > 5, "{all:?}");
    }
}
