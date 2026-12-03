// The machine of R on one chain (crate::outbound) with two real devices: R
// is the machine; T is played by hand with the functions of the core
// (Responder, build_refuse), so that each test chooses what T answers. The
// whole attempt with the counter limit written first; the address of T
// (section 17.5: the 300 ms, the late answer before the Init, the first
// answer only, the 8 Hellos); the waits between attempts (section 17.4);
// the outcomes and the chain rules of R (rule 4 with cand then cur, two
// Refuse, two counted outcomes 6, an unseen attempt, outcome 5, an
// announcement not accepted, a maximum of T above 2^62, a payload that does
// not fit, a forged Resp, a failed write); the
// deadlines, the stop and the 120 s of a gesture.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::{Pair, TestRng, paired};
use wfss_core::addr::Ip;
use wfss_core::chain::{advanced, psk_of};
use wfss_core::handshake::{InitRead, Responder};
use wfss_core::keys::{PairInfo, PairKeys, SessionKeys, Statics, psk0};
use wfss_core::messages::build_refuse;
use wfss_core::outbound::{Action, AttemptId, Ctx, End, Event, Outbound};
use wfss_core::secret::Secret;
use wfss_wire::chain::ChainRecord;
use wfss_wire::hs::{
    Challenge, Flows, Hello, Init, InitPayload, Outcome, PROLOGUE_LEN, RespPayload, Session,
    T_MAX_LIMIT, prologue,
};

const A: Ip = Ip::V4([192, 168, 1, 2]);
const B: Ip = Ip::V4([192, 168, 1, 3]);
const X: Ip = Ip::V4([192, 168, 1, 66]);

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

struct W {
    p: Pair,
    r: Outbound,
    rng: TestRng,
    t_rng: TestRng,
    now: u64,
    boot: u64,
    wake: Option<u64>,
    log: Vec<(u64, Action)>,
    t_st: Statics,
    t_keys: PairKeys,
    t_rec: ChainRecord,
    psk0: Secret<32>,
    /// Writes given and not answered yet.
    writes: Vec<(u64, bool)>,
    /// The Challenge T sent on each attempt.
    challenges: Vec<(AttemptId, [u8; 32])>,
}

fn world() -> W {
    let p = paired();
    let t_st = PairInfo::read(&p.b, 0).unwrap().answers();
    let p0 = psk0(&p.b, 0, &t_st).unwrap();
    let r = Outbound::new(0, ChainRecord::new(p0.expose()).unwrap());
    let t_keys = PairKeys::derive(&p.b, 0).unwrap();
    let t_rec = ChainRecord::new(p0.expose()).unwrap();
    W {
        p,
        r,
        rng: TestRng::new(b"outbound R"),
        t_rng: TestRng::new(b"outbound T"),
        now: 100_000,
        boot: 100_000,
        wake: None,
        log: Vec::new(),
        t_st,
        t_keys,
        t_rec,
        psk0: p0,
        writes: Vec::new(),
        challenges: Vec::new(),
    }
}

impl W {
    fn feed(&mut self, out: Vec<Action>) -> usize {
        let start = self.log.len();
        self.wake = None;
        for a in out {
            match &a {
                Action::Write {
                    write, advancing, ..
                } => self.writes.push((*write, *advancing)),
                Action::Wake { at } => self.wake = Some(*at),
                _ => {}
            }
            self.log.push((self.now, a));
        }
        start
    }

    fn call(&mut self, ev: &Event<'_>) -> usize {
        let mut cx = Ctx {
            dev: &self.p.a,
            rng: &mut self.rng,
            raw: self.now,
            boot: self.boot,
        };
        let out = self.r.handle(&mut cx, ev);
        self.feed(out)
    }

    fn poll(&mut self) -> usize {
        let mut cx = Ctx {
            dev: &self.p.a,
            rng: &mut self.rng,
            raw: self.now,
            boot: self.boot,
        };
        let out = self.r.poll(&mut cx);
        self.feed(out)
    }

    /// The clocks move to `to`; the machine is called at every instant it
    /// asked for on the way.
    fn advance(&mut self, to: u64) {
        while let Some(w) = self.wake {
            if w > to {
                break;
            }
            self.boot += w - self.now;
            self.now = w;
            self.poll();
        }
        self.boot += to - self.now;
        self.now = to;
        self.poll();
    }

    fn gesture(&mut self) -> usize {
        self.call(&Event::Gesture { request: request() })
    }

    /// Answer every write given so far.
    fn writes_done(&mut self, ok: bool) -> usize {
        let start = self.log.len();
        while !self.writes.is_empty() {
            let (write, _) = self.writes.remove(0);
            self.call(&Event::WriteDone { write, ok });
        }
        start
    }

    fn since(&self, start: usize) -> &[(u64, Action)] {
        &self.log[start..]
    }

    fn attempt(&self) -> AttemptId {
        self.log
            .iter()
            .rev()
            .find_map(|(_, a)| match a {
                Action::Search { attempt } | Action::Connect { attempt, .. } => Some(*attempt),
                _ => None,
            })
            .unwrap()
    }

    fn connect_of(&self, start: usize) -> Option<Ip> {
        self.since(start).iter().find_map(|(_, a)| match a {
            Action::Connect { addr, .. } => Some(*addr),
            _ => None,
        })
    }

    fn sent(&self, attempt: AttemptId) -> Vec<Vec<u8>> {
        self.log
            .iter()
            .filter_map(|(_, a)| match a {
                Action::Send { attempt: x, bytes } if *x == attempt => Some(bytes.clone()),
                _ => None,
            })
            .collect()
    }

    /// The attempt goes as far as its Init: the search answers with `addr`
    /// (or, with `None`, R uses the remembered address after 300 ms), the
    /// connection opens, T sends its Challenge.
    fn up_to_init(&mut self, addr: Option<Ip>) -> AttemptId {
        self.writes_done(true);
        let id = self.attempt();
        if let Some(addr) = addr {
            self.call(&Event::Found { attempt: id, addr });
        } else {
            let t = self.now + 300;
            self.advance(t);
        }
        self.call(&Event::Connected { attempt: id });
        assert_eq!(self.sent(id).len(), 1, "the Hello");
        let mut ch = [0u8; 32];
        ch[..8].copy_from_slice(&id.to_be_bytes());
        ch[31] = 0x5A;
        self.challenges.push((id, ch));
        let bytes = Challenge { challenge: ch }.to_bytes();
        self.call(&Event::Bytes {
            attempt: id,
            data: &bytes,
        });
        assert_eq!(self.sent(id).len(), 2, "the Init");
        id
    }

    fn prologue_of(&self, id: AttemptId) -> ([u8; PROLOGUE_LEN], Init) {
        let sent = self.sent(id);
        let h = Hello::parse(&<[u8; 68]>::try_from(sent[0].as_slice()).unwrap()).unwrap();
        let ch = self.challenges.iter().find(|(a, _)| *a == id).unwrap().1;
        let prol = prologue(&h.nonce_r(), &ch);
        let init = Init::parse(&<[u8; 1364]>::try_from(sent[1].as_slice()).unwrap()).unwrap();
        (prol, init)
    }

    /// T answers the Init of `id` with the payload `make` builds from the
    /// payload of the Init; for outcomes 0 to 4 T advances its chain.
    fn t_resp(
        &mut self,
        id: AttemptId,
        make: impl FnOnce(&W, &InitPayload) -> RespPayload,
    ) -> SessionKeys {
        let (prol, init) = self.prologue_of(id);
        let cand = (self.t_rec.cand != [0; 32]).then_some(self.t_rec.cand);
        let read = Responder::read(
            &self.p.b,
            0,
            &self.t_st,
            &prol,
            &init,
            &self.t_rec.cur,
            cand.as_ref(),
        )
        .unwrap();
        let InitRead::Matched(resp) = read else {
            panic!("no psk of T matched")
        };
        let payload = make(self, &resp.payload);
        let used = *psk_of(&self.t_rec, resp.psk);
        let (msg, keys) = resp
            .respond(
                &self.t_keys,
                &self.t_st,
                &prol,
                &init.to_bytes(),
                &payload,
                &mut self.t_rng,
            )
            .unwrap();
        if payload.outcome.to_byte() <= 4 {
            self.t_rec = advanced(
                &self.t_rec,
                &used,
                keys.psk_next(),
                keys.fingerprint(),
                &[0; 16],
            )
            .unwrap();
        }
        let bytes = msg.to_bytes();
        self.call(&Event::Bytes {
            attempt: id,
            data: &bytes,
        });
        keys
    }

    fn t_refuse(&mut self, id: AttemptId) {
        let (prol, init) = self.prologue_of(id);
        let r = build_refuse(&self.t_keys, &self.t_st, &prol, &init.to_bytes()).unwrap();
        let bytes = r.to_bytes();
        self.call(&Event::Bytes {
            attempt: id,
            data: &bytes,
        });
    }

    fn has(&self, start: usize, f: impl Fn(&Action) -> bool) -> bool {
        self.since(start).iter().any(|(_, a)| f(a))
    }

    fn ended(&self, start: usize) -> Option<End> {
        self.since(start).iter().find_map(|(_, a)| match a {
            Action::Ended { why } => Some(*why),
            _ => None,
        })
    }

    fn retrying(&self, start: usize) -> Option<u64> {
        self.since(start).iter().find_map(|(_, a)| match a {
            Action::Retrying { at } => Some(*at),
            _ => None,
        })
    }
}

fn accepted(w: &W, addr: Ip) -> RespPayload {
    RespPayload {
        outcome: Outcome::Accepted,
        session: Some(Session {
            flows: Flows {
                video: true,
                audio: false,
                control: false,
            },
            codec: 1,
            multicast: false,
            video_datagram: 1200,
            media_index: 77,
            audio: None,
            local_addr: addr.to_resp(),
            local_port: 14114,
        }),
        confirmation: w.t_rec.confirmation,
        t_max: 0,
    }
}

fn busy_chain(w: &W) -> RespPayload {
    RespPayload {
        outcome: Outcome::ChainBusy,
        session: None,
        confirmation: w.t_rec.confirmation,
        t_max: 0,
    }
}

/// A whole session from a gesture; returns the attempt and the keys of T.
fn session(w: &mut W, addr: Option<Ip>, seen: Ip) -> (AttemptId, SessionKeys) {
    w.gesture();
    let id = w.up_to_init(addr);
    let keys = w.t_resp(id, |w, _| accepted(w, seen));
    let s = w.writes_done(true);
    assert!(w.has(s, |a| matches!(a, Action::Session { .. })));
    (id, keys)
}

#[test]
fn a_whole_attempt() {
    let mut w = world();
    let s = w.gesture();
    // Section 13.1: the limit 32 is written before the first Hello.
    let first = w.since(s).iter().find_map(|(_, a)| match a {
        Action::Write {
            record, advancing, ..
        } => Some((record.hello_counter, *advancing)),
        _ => None,
    });
    assert_eq!(first, Some((32, false)));
    assert!(
        !w.has(s, |a| matches!(a, Action::Search { .. })),
        "no search before the write"
    );
    let s = w.writes_done(true);
    assert!(w.has(s, |a| matches!(a, Action::Search { .. })));
    let id = w.attempt();
    let s = w.call(&Event::Found {
        attempt: id,
        addr: A,
    });
    assert_eq!(w.connect_of(s), Some(A));
    w.call(&Event::Connected { attempt: id });
    let ch = Challenge { challenge: [7; 32] };
    w.challenges.push((id, [7; 32]));
    w.call(&Event::Bytes {
        attempt: id,
        data: &ch.to_bytes()[..10],
    });
    assert_eq!(w.sent(id).len(), 1, "a Challenge in two pieces");
    w.call(&Event::Bytes {
        attempt: id,
        data: &ch.to_bytes()[10..],
    });
    assert_eq!(w.sent(id).len(), 2);
    let s = w.log.len();
    let t_keys = w.t_resp(id, |w, _| accepted(w, A));
    // Rule 3: the record advances on disk before anything is sent.
    assert!(!w.has(s, |a| matches!(a, Action::Session { .. })));
    let adv = w.since(s).iter().find_map(|(_, a)| match a {
        Action::Write {
            record,
            advancing: true,
            ..
        } => Some(record.duplicate()),
        _ => None,
    });
    let adv = adv.expect("the write of rule 2");
    assert_eq!(&adv.cur, w.psk0.expose());
    assert_eq!(&adv.cand, t_keys.psk_next());
    assert_eq!(&adv.history[15], t_keys.fingerprint());
    let s = w.writes_done(true);
    let keys = w.since(s).iter().find_map(|(_, a)| match a {
        Action::Session { keys, .. } => Some(*keys.fingerprint()),
        _ => None,
    });
    assert_eq!(keys.as_ref(), Some(t_keys.fingerprint()));
    assert_eq!(w.ended(s), Some(End::Session));
    assert_eq!(&w.r.record().cand, t_keys.psk_next());
    assert_eq!(w.r.remembered(), None, "only after the confirmation");
    // Rule 6, and the address of T is remembered (as T saw it).
    let s = w.call(&Event::Confirmed {
        fingerprint: *t_keys.fingerprint(),
    });
    assert!(w.has(s, |a| matches!(
        a,
        Action::Write {
            advancing: true,
            ..
        }
    )));
    assert_ne!(
        w.r.record().confirmation,
        *t_keys.fingerprint(),
        "after its write"
    );
    w.writes_done(true);
    assert_eq!(w.r.record().confirmation, *t_keys.fingerprint());
    assert_eq!(w.r.remembered(), Some(A));
}

#[test]
fn the_remembered_address_after_300_ms_and_the_probes_first() {
    // Section 17.5: without an answer of the probes R opens to the
    // remembered address after 300 ms; an answer within 300 ms decides,
    // and R never opens to the remembered one.
    let mut w = world();
    let (_, k) = session(&mut w, Some(A), A);
    w.call(&Event::Confirmed {
        fingerprint: *k.fingerprint(),
    });
    w.writes_done(true);
    let t = w.now + 3200;
    w.advance(t);
    let s = w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    let t = w.now + 299;
    w.advance(t);
    assert_eq!(w.connect_of(s), None, "not before 300 ms");
    let t = w.now + 1;
    w.advance(t);
    assert_eq!(w.connect_of(s), Some(A));
    w.call(&Event::Connected { attempt: id });
    w.call(&Event::Closed { attempt: id });
    w.call(&Event::Stop);
    // T moved to B: the probes answer within 300 ms.
    let t = w.now + 6000;
    w.advance(t);
    let s = w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    let t = w.now + 120;
    w.advance(t);
    w.call(&Event::Found {
        attempt: id,
        addr: B,
    });
    let t = w.now + 1000;
    w.advance(t);
    let connects: Vec<Ip> = w
        .since(s)
        .iter()
        .filter_map(|(_, a)| match a {
            Action::Connect { addr, .. } => Some(*addr),
            _ => None,
        })
        .collect();
    assert_eq!(connects, [B]);
}

#[test]
fn a_late_answer_moves_r_before_its_init_and_only_the_first_counts() {
    let mut w = world();
    let (_, k) = session(&mut w, Some(A), A);
    w.call(&Event::Confirmed {
        fingerprint: *k.fingerprint(),
    });
    w.writes_done(true);
    let t = w.now + 3200;
    w.advance(t);
    w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    let t = w.now + 300;
    w.advance(t);
    w.call(&Event::Connected { attempt: id });
    // The verified answer comes late with B: R closes the attempt to A,
    // forgets A, and goes to B with the usual wait.
    let s = w.call(&Event::Found {
        attempt: id,
        addr: B,
    });
    assert!(w.has(
        s,
        |a| matches!(a, Action::Close { attempt } if *attempt == id)
    ));
    let at = w.retrying(s).expect("by itself");
    assert_eq!(w.r.remembered(), None);
    w.advance(at);
    w.writes_done(true);
    let id2 = w.attempt();
    assert_ne!(id2, id);
    assert_eq!(w.connect_of(s + 1), Some(B), "straight to the answer");
    // A second answer, repeated from another address, does nothing.
    let s = w.call(&Event::Found {
        attempt: id2,
        addr: X,
    });
    assert!(!w.has(s, |a| matches!(
        a,
        Action::Connect { .. } | Action::Close { .. }
    )));
    // After the Init, a late answer does nothing either.
    w.call(&Event::Connected { attempt: id2 });
    let bytes = Challenge { challenge: [9; 32] }.to_bytes();
    w.challenges.push((id2, [9; 32]));
    w.call(&Event::Bytes {
        attempt: id2,
        data: &bytes,
    });
    let s = w.call(&Event::Found {
        attempt: id2,
        addr: X,
    });
    assert!(!w.has(s, |a| matches!(a, Action::Close { .. })));
}

#[test]
fn at_most_8_hellos_to_the_remembered_address() {
    // Under a flood that removes the probes: the old address of T
    // passed to another device gets at most 8 Hellos in a row.
    let mut w = world();
    let (_, k) = session(&mut w, Some(A), A);
    w.call(&Event::Confirmed {
        fingerprint: *k.fingerprint(),
    });
    w.writes_done(true);
    let mut to_a = 0;
    for _ in 0..12 {
        let t = w.now + 40_000;
        w.advance(t);
        let s = w.gesture();
        w.writes_done(true);
        let id = w.attempt();
        let t = w.now + 400;
        w.advance(t);
        if w.connect_of(s) == Some(A) {
            to_a += 1;
            w.call(&Event::Connected { attempt: id });
            w.call(&Event::Closed { attempt: id });
        }
        w.call(&Event::Stop);
    }
    assert_eq!(to_a, 8);
    assert_eq!(w.r.remembered(), None);
}

#[test]
fn three_silent_attempts_skip_64_counters() {
    // After 3 attempts on connections without a Challenge the next
    // counter is 64 further on.
    let mut w = world();
    let mut counters = Vec::new();
    for _ in 0..5 {
        let t = w.now + 40_000;
        w.advance(t);
        w.gesture();
        w.writes_done(true);
        let id = w.attempt();
        w.call(&Event::Found {
            attempt: id,
            addr: A,
        });
        w.call(&Event::Connected { attempt: id });
        let h = w.sent(id)[0].clone();
        let h = Hello::parse(&<[u8; 68]>::try_from(h.as_slice()).unwrap()).unwrap();
        let ctr = wfss_core::messages::hello_counter(&w.t_keys, &w.t_st, &h)
            .unwrap()
            .unwrap();
        counters.push(ctr);
        w.call(&Event::Closed { attempt: id });
        w.call(&Event::Stop);
    }
    assert_eq!(counters, [1, 2, 3, 68, 69]);
}

#[test]
fn t_reached_through_another_device() {
    let mut w = world();
    let (_, k) = session(&mut w, Some(A), A);
    w.call(&Event::Confirmed {
        fingerprint: *k.fingerprint(),
    });
    w.writes_done(true);
    assert_eq!(w.r.remembered(), Some(A));
    // A bridge at A carries the session to T at B: T writes B.
    let t = w.now + 3200;
    w.advance(t);
    w.gesture();
    let id = w.up_to_init(None);
    let s = w.log.len();
    let k = w.t_resp(id, |w, _| accepted(w, B));
    assert!(w.has(s, |a| matches!(a, Action::ThroughAnother)));
    w.writes_done(true);
    assert!(
        w.has(s, |a| matches!(a, Action::Session { .. })),
        "the session goes on"
    );
    w.call(&Event::Confirmed {
        fingerprint: *k.fingerprint(),
    });
    w.writes_done(true);
    assert_eq!(w.r.remembered(), None, "neither address is remembered");
}

#[test]
fn the_waits_between_attempts() {
    // Section 17.4: W = min(2100 x 2^k, 30000) + U, U < 1000, from
    // the end R saw; k counts the failed attempts in a row.
    let mut w = world();
    w.gesture();
    let mut ends = Vec::new();
    for k in 1..=5u32 {
        w.writes_done(true);
        let id = w.attempt();
        w.call(&Event::Found {
            attempt: id,
            addr: A,
        });
        let s = w.call(&Event::ConnectFailed { attempt: id });
        let end = w.now;
        let at = w.retrying(s).unwrap();
        let base = (2100u64 << k).min(30_000);
        assert!(
            at >= end + base && at < end + base + 1000,
            "k {k}: {} {at}",
            end + base
        );
        let s = w.log.len();
        w.advance(at - 1);
        assert!(!w.has(s, |a| matches!(
            a,
            Action::Search { .. } | Action::Write { .. }
        )));
        w.advance(at);
        assert!(
            w.has(s, |a| matches!(
                a,
                Action::Search { .. } | Action::Write { .. }
            )),
            "k {k}"
        );
        ends.push(end);
    }
    // A new gesture resets k, not the wait: 2.1 s at least from the end.
    w.call(&Event::Stop);
    let end = w.now;
    let s = w.gesture();
    assert!(!w.has(s, |a| matches!(
        a,
        Action::Search { .. } | Action::Write { .. }
    )));
    let t = end + 2099;
    w.advance(t);
    assert!(!w.has(s, |a| matches!(
        a,
        Action::Search { .. } | Action::Write { .. }
    )));
    let t = end + 3100;
    w.advance(t);
    assert!(w.has(s, |a| matches!(
        a,
        Action::Search { .. } | Action::Write { .. }
    )));
}

#[test]
fn after_an_unseen_attempt_5_s_from_the_challenge() {
    // Section 17.4: the Init left, the connection reset at
    // once; the next Hello not before 5 s from the Challenge received.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let challenge_at = w.now;
    let s = w.call(&Event::Closed { attempt: id });
    let at = w.retrying(s).unwrap();
    assert!(at >= challenge_at + 5000, "{at}");
    let s = w.log.len();
    w.advance(challenge_at + 4999);
    assert!(!w.has(s, |a| matches!(a, Action::Search { .. })));
    w.advance(at);
    assert!(w.has(s, |a| matches!(a, Action::Search { .. })));
}

fn write_records(w: &W, start: usize) -> Vec<(ChainRecord, bool)> {
    w.since(start)
        .iter()
        .filter_map(|(_, a)| match a {
            Action::Write {
                record, advancing, ..
            } => Some((record.duplicate(), *advancing)),
            _ => None,
        })
        .collect()
}

fn alarms(w: &W, start: usize) -> usize {
    w.since(start)
        .iter()
        .filter(|(_, a)| matches!(a, Action::Alarm))
        .count()
}

#[test]
fn a_refuse_of_cand_then_cur_written_first() {
    // Rule 4: R used cand, T (its archive gone back) has only cur: Refuse;
    // errors + 1 is written before the next Hello, which uses cur.
    let mut w = world();
    session(&mut w, Some(A), A);
    w.t_rec = ChainRecord::new(w.psk0.expose()).unwrap();
    let t = w.now + 3200;
    w.advance(t);
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_refuse(id);
    let recs = write_records(&w, s);
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].0.errors, 1);
    assert!(!recs[0].1);
    let at = w.retrying(s).expect("rule 4: once more with cur");
    // The next attempt waits for the write of errors + 1.
    let s2 = w.log.len();
    w.advance(at + 2000);
    assert!(
        !w.has(s2, |a| matches!(a, Action::Search { .. })),
        "not before the write"
    );
    let s3 = w.writes_done(true);
    assert!(w.has(s3, |a| matches!(a, Action::Search { .. })));
    let id = w.attempt();
    w.call(&Event::Found {
        attempt: id,
        addr: A,
    });
    w.call(&Event::Connected { attempt: id });
    w.challenges.push((id, [3; 32]));
    let bytes = Challenge { challenge: [3; 32] }.to_bytes();
    w.call(&Event::Bytes {
        attempt: id,
        data: &bytes,
    });
    let s = w.log.len();
    w.t_resp(id, |w, _| accepted(w, A));
    w.writes_done(true);
    assert!(w.has(s, |a| matches!(a, Action::Session { .. })));
    assert_eq!(w.r.record().errors, 0);
    assert_eq!(&w.r.record().cur, w.psk0.expose());
}

#[test]
fn two_refuses_are_the_alarm() {
    let mut w = world();
    w.t_rec = ChainRecord::new(&[0x42; 32]).unwrap();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_refuse(id);
    assert_eq!(w.ended(s), Some(End::Refused), "R used cur: no retry");
    assert_eq!(w.r.record().errors, 1);
    w.writes_done(true);
    let t = w.now + 3200;
    w.advance(t);
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_refuse(id);
    assert_eq!(alarms(&w, s), 1);
    assert_eq!(w.ended(s), Some(End::Alarm));
    assert!(w.r.record().blocked);
    assert!(
        write_records(&w, s)
            .iter()
            .any(|(r, _)| r.blocked && r.errors == 2)
    );
    w.writes_done(true);
    let s = w.gesture();
    assert_eq!(w.ended(s), Some(End::Blocked));
}

#[test]
fn the_second_counted_outcome_6_is_the_alarm_with_bye_6() {
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |w, _| busy_chain(w));
    assert!(
        write_records(&w, s).iter().all(|(_, adv)| !adv),
        "outcome 6 writes no advance"
    );
    let at = w.retrying(s).expect("R tries again by itself");
    assert_eq!(alarms(&w, s), 0);
    w.advance(at);
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |w, _| busy_chain(w));
    assert_eq!(alarms(&w, s), 1);
    assert!(w.has(
        s,
        |a| matches!(a, Action::Bye6 { attempt, .. } if *attempt == id)
    ));
    assert!(w.r.record().blocked);
    assert_eq!(w.ended(s), Some(End::Alarm));
}

#[test]
fn an_outcome_6_after_an_unseen_attempt_is_not_counted() {
    // The Init of an attempt whose answer R never saw may be the one
    // that T finished late; the outcome 6 after it does not count.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.call(&Event::Closed { attempt: id });
    let mut at = w.retrying(s).unwrap();
    let mut total = 0;
    for round in 0..3 {
        w.advance(at);
        let id = w.up_to_init(Some(A));
        let s = w.log.len();
        w.t_resp(id, |w, _| busy_chain(w));
        total += alarms(&w, s);
        assert_eq!(total, usize::from(round == 2), "round {round}");
        if round < 2 {
            at = w.retrying(s).unwrap();
        }
    }
}

#[test]
fn outcome_5_and_an_announcement_not_accepted() {
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |_, _| RespPayload {
        outcome: Outcome::Suspect,
        session: None,
        confirmation: [0; 16],
        t_max: 0,
    });
    assert_eq!(alarms(&w, s), 1);
    assert!(
        !w.has(s, |a| matches!(a, Action::Bye6 { .. })),
        "outcome 5: no record"
    );
    assert!(w.r.record().blocked);
    assert!(
        write_records(&w, s)
            .iter()
            .all(|(r, adv)| r.blocked && !adv)
    );
    // Rule 5 on R: T announces a fingerprint R never recorded.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |w, _| {
        let mut p = accepted(w, A);
        p.confirmation = [0x77; 16];
        p
    });
    assert_eq!(alarms(&w, s), 1);
    assert!(w.has(s, |a| matches!(a, Action::Bye6 { .. })));
    assert!(
        write_records(&w, s)
            .iter()
            .all(|(r, adv)| r.blocked && !adv),
        "the chain does not advance"
    );
    assert_eq!(w.r.record().cand, [0; 32]);
}

#[test]
fn a_maximum_above_2_62_closes_and_writes_nothing() {
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |w, _| {
        let mut p = accepted(w, A);
        p.t_max = T_MAX_LIMIT + 1;
        p
    });
    assert!(w.has(s, |a| matches!(a, Action::Unusable)));
    assert_eq!(w.ended(s), Some(End::Unusable));
    assert!(
        write_records(&w, s).is_empty(),
        "above 2^62: nothing written"
    );
    assert!(w.has(s, |a| matches!(a, Action::Close { .. })));
    let s = w.gesture();
    assert_eq!(w.ended(s), Some(End::Unusable));
}

#[test]
fn a_resp_that_does_not_fit_or_is_forged_closes_without_writing() {
    // Section 17.2: H.265 granted to an R that decodes only H.264.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |w, _| {
        let mut p = accepted(w, A);
        if let Some(x) = p.session.as_mut() {
            x.codec = 2;
        }
        p
    });
    assert!(write_records(&w, s).is_empty());
    assert!(w.has(s, |a| matches!(a, Action::Close { .. })));
    assert!(w.retrying(s).is_some());
    assert_eq!(w.r.record().cand, [0; 32]);
    // A Resp with the right header and nothing else right.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let mut forged = vec![0xA5, 0x11, 0, 0];
    forged.extend(std::iter::repeat_n(0x3C, 1232));
    let s = w.call(&Event::Bytes {
        attempt: id,
        data: &forged,
    });
    assert!(write_records(&w, s).is_empty());
    assert!(w.has(s, |a| matches!(a, Action::Close { .. })));
    // A Refuse whose MAC is wrong.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let mut bad = vec![0xA5, 0x12, 0, 0, 1];
    bad.extend(std::iter::repeat_n(0, 27));
    let s = w.call(&Event::Bytes {
        attempt: id,
        data: &bad,
    });
    assert!(write_records(&w, s).is_empty());
    assert_eq!(w.r.record().errors, 0);
}

#[test]
fn no_first_record_before_the_write_and_none_after_it_fails() {
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |w, _| accepted(w, A));
    // T sent its first records meanwhile: they wait for the session.
    w.call(&Event::Bytes {
        attempt: id,
        data: &[1, 2, 3],
    });
    let s2 = w.writes_done(false);
    assert!(!w.has(s, |a| matches!(a, Action::Session { .. })));
    assert_eq!(w.ended(s2), Some(End::WriteFailed));
    assert!(w.has(s2, |a| matches!(a, Action::Close { .. })));
    assert_eq!(w.r.record().cand, [0; 32], "the advance is dropped");
    // The same with the write that succeeds: the bytes go with the session.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    w.t_resp(id, |w, _| accepted(w, A));
    w.call(&Event::Bytes {
        attempt: id,
        data: &[1, 2, 3],
    });
    let s = w.writes_done(true);
    let left = w.since(s).iter().find_map(|(_, a)| match a {
        Action::Session { leftover, .. } => Some(leftover.clone()),
        _ => None,
    });
    assert_eq!(left, Some(vec![1, 2, 3]));
}

#[test]
fn deadlines_and_bytes_out_of_place() {
    // No Challenge within 5 s of the Hello.
    let mut w = world();
    w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    w.call(&Event::Found {
        attempt: id,
        addr: A,
    });
    w.call(&Event::Connected { attempt: id });
    let hello_at = w.now;
    let s = w.log.len();
    w.advance(hello_at + 4999);
    assert!(!w.has(s, |a| matches!(a, Action::Close { .. })));
    w.advance(hello_at + 5000);
    assert!(w.has(
        s,
        |a| matches!(a, Action::Close { attempt } if *attempt == id)
    ));
    // No answer within 30 s of the Init.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let init_at = w.now;
    let s = w.log.len();
    w.advance(init_at + 29_999);
    assert!(!w.has(s, |a| matches!(a, Action::Close { .. })));
    w.advance(init_at + 30_000);
    assert!(w.has(
        s,
        |a| matches!(a, Action::Close { attempt } if *attempt == id)
    ));
    // A byte after the Challenge, before the Init: closed.
    let mut w = world();
    w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    w.call(&Event::Found {
        attempt: id,
        addr: A,
    });
    w.call(&Event::Connected { attempt: id });
    let mut bytes = Challenge { challenge: [5; 32] }.to_bytes().to_vec();
    bytes.push(0);
    let s = w.call(&Event::Bytes {
        attempt: id,
        data: &bytes,
    });
    assert!(w.has(s, |a| matches!(a, Action::Close { .. })));
    assert_eq!(w.sent(id).len(), 1, "no Init");
    // A Challenge with a wrong header.
    let mut w = world();
    w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    w.call(&Event::Found {
        attempt: id,
        addr: A,
    });
    w.call(&Event::Connected { attempt: id });
    let mut bytes = Challenge { challenge: [5; 32] }.to_bytes();
    bytes[3] = 1;
    let s = w.call(&Event::Bytes {
        attempt: id,
        data: &bytes,
    });
    assert!(w.has(s, |a| matches!(a, Action::Close { .. })));
}

#[test]
fn stop_and_the_120_s_of_a_gesture() {
    let mut w = world();
    w.gesture();
    w.writes_done(true);
    let s = w.call(&Event::Stop);
    assert_eq!(w.ended(s), Some(End::Stopped));
    let t = w.now + 60_000;
    let s = w.log.len();
    w.advance(t);
    assert!(!w.has(s, |a| matches!(a, Action::Search { .. })));
    // Attempts by itself only within 120 s of the gesture (boot clock).
    let mut w = world();
    let g = w.boot;
    w.gesture();
    let mut attempts = 0;
    loop {
        w.writes_done(true);
        let Some(id) = w.log.iter().rev().find_map(|(_, a)| match a {
            Action::Search { attempt } => Some(*attempt),
            _ => None,
        }) else {
            break;
        };
        attempts += 1;
        let s = w.call(&Event::NotFound { attempt: id });
        if let Some(at) = w.retrying(s) {
            w.advance(at);
            if w.ended(s).is_some() {
                break;
            }
        } else {
            assert_eq!(w.ended(s), Some(End::TimeUp));
            break;
        }
        assert!(w.boot - g < 120_000 + 31_000, "{}", w.boot - g);
    }
    assert!(attempts >= 4, "{attempts}");
    assert!(
        w.log
            .iter()
            .any(|(_, a)| matches!(a, Action::Ended { why: End::TimeUp }))
    );
}

#[test]
fn the_counter_after_a_crash_and_after_the_maximum_of_t() {
    // Section 13.1: after a crash R starts again from the limit written.
    let mut w = world();
    let s = w.gesture();
    let image = write_records(&w, s)[0].0.duplicate();
    assert_eq!(image.hello_counter, 32);
    w.writes_done(true);
    let mut w2 = world();
    w2.r = Outbound::new(0, image);
    let s = w2.gesture();
    assert!(
        write_records(&w2, s)
            .iter()
            .any(|(r, _)| r.hello_counter == 64),
        "33 > 32: a new block"
    );
    // The maximum of T moves the counter of R past it, in the write of
    // rule 3.
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_resp(id, |w, _| {
        let mut p = accepted(w, A);
        p.t_max = 1000;
        p
    });
    let adv = write_records(&w, s)
        .into_iter()
        .find(|(_, adv)| *adv)
        .unwrap()
        .0;
    assert_eq!(adv.hello_counter, 1032);
    w.writes_done(true);
    let t = w.now + 3200;
    w.advance(t);
    w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    w.call(&Event::Found {
        attempt: id,
        addr: A,
    });
    w.call(&Event::Connected { attempt: id });
    let h = Hello::parse(&<[u8; 68]>::try_from(w.sent(id)[0].as_slice()).unwrap()).unwrap();
    let n = wfss_core::messages::hello_counter(&w.t_keys, &w.t_st, &h)
        .unwrap()
        .unwrap();
    assert_eq!(n, 1001);
}

#[test]
fn errors_plus_one_written_again_before_the_next_hello() {
    // Rule 4 with section 11.3: the write of errors + 1 fails; the next
    // attempt writes it again before its Hello, and a second failure ends
    // the gesture without a Hello.
    let mut w = world();
    session(&mut w, Some(A), A);
    w.t_rec = ChainRecord::new(w.psk0.expose()).unwrap();
    let t = w.now + 3200;
    w.advance(t);
    w.gesture();
    let id = w.up_to_init(Some(A));
    let s = w.log.len();
    w.t_refuse(id);
    let at = w.retrying(s).unwrap();
    w.writes_done(false);
    let s = w.log.len();
    w.advance(at);
    let recs = write_records(&w, s);
    assert_eq!(recs.len(), 1, "a write first");
    assert_eq!(recs[0].0.errors, 1);
    assert!(!w.has(s, |a| matches!(a, Action::Search { .. })));
    let s2 = w.writes_done(false);
    assert_eq!(w.ended(s2), Some(End::WriteFailed));
    assert!(!w.has(s, |a| matches!(
        a,
        Action::Search { .. } | Action::Send { .. }
    )));
}

#[test]
fn a_repeated_answer_from_another_address_does_not_move_r() {
    // The first verified answer gives A, the address R
    // remembers; the same answer repeated later from X does not count.
    let mut w = world();
    let (_, k) = session(&mut w, Some(A), A);
    w.call(&Event::Confirmed {
        fingerprint: *k.fingerprint(),
    });
    w.writes_done(true);
    let t = w.now + 3200;
    w.advance(t);
    w.gesture();
    w.writes_done(true);
    let id = w.attempt();
    let t = w.now + 300;
    w.advance(t);
    w.call(&Event::Connected { attempt: id });
    let s = w.call(&Event::Found {
        attempt: id,
        addr: A,
    });
    let s2 = w.call(&Event::Found {
        attempt: id,
        addr: X,
    });
    assert!(!w.has(s, |a| matches!(
        a,
        Action::Close { .. } | Action::Connect { .. }
    )));
    assert!(s2 >= s);
    assert_eq!(w.r.remembered(), Some(A));
}

#[test]
fn a_failed_advancing_write_gives_the_state_again_once() {
    // Section 6.6: the writer puts the chain back to its image on the disk,
    // and R gives it its state again, without the advance that failed,
    // once; a failure of that write is not given again (no loop on a
    // broken disk).
    let mut w = world();
    w.gesture();
    let id = w.up_to_init(Some(A));
    w.t_resp(id, |w, _| accepted(w, A));
    assert_eq!(w.writes.len(), 1, "the write of rule 3");
    let (write, advancing) = w.writes.remove(0);
    assert!(advancing);
    let s = w.call(&Event::WriteDone { write, ok: false });
    assert_eq!(w.ended(s), Some(End::WriteFailed));
    let recs = write_records(&w, s);
    assert_eq!(recs.len(), 1, "the state given again");
    assert!(!recs[0].1, "not an advancing write");
    assert_eq!(*recs[0].0.to_bytes(), *w.r.record().to_bytes());
    assert_eq!(recs[0].0.cand, [0; 32], "without the advance");
    assert_eq!(recs[0].0.cur, *w.psk0.expose());
    let (write, _) = w.writes.remove(0);
    let s = w.call(&Event::WriteDone { write, ok: false });
    assert!(write_records(&w, s).is_empty(), "given again only once");
    assert!(w.writes.is_empty());
    // The next attempt writes the state first.
    let t = w.now + 3_000;
    w.advance(t);
    let s = w.gesture();
    let recs = write_records(&w, s);
    assert!(!recs.is_empty() && !recs[0].1);
}

#[test]
fn a_restricting_change_during_a_failed_write_is_given_again() {
    // Section 6.6: the confirmation of an earlier session (rule 6) is
    // written while a new attempt runs and fails; R gives its state again,
    // and T refuses the attempt meanwhile (errors + 1, a restricting change
    // made while that write runs). That write fails too: R gives its state
    // again once more, now with errors + 1.
    let mut w = world();
    let (_, k) = session(&mut w, Some(A), A);
    let t = w.now + 3_200;
    w.advance(t);
    w.gesture();
    let id = w.up_to_init(Some(A));
    w.call(&Event::Confirmed {
        fingerprint: *k.fingerprint(),
    });
    let (write, advancing) = w.writes.remove(0);
    assert!(advancing, "the confirmation");
    w.call(&Event::WriteDone { write, ok: false });
    assert_eq!(w.writes.len(), 1, "the state given again, in flight");
    w.t_refuse(id);
    assert_eq!(w.r.record().errors, 1);
    assert_eq!(w.writes.len(), 1, "still the one in flight");
    let (write, advancing) = w.writes.remove(0);
    assert!(!advancing);
    let s = w.call(&Event::WriteDone { write, ok: false });
    let recs = write_records(&w, s);
    assert_eq!(recs.len(), 1, "the state given again");
    assert_eq!(recs[0].0.errors, 1);
}
